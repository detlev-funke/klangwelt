// Copy and paste in the timeline: Ctrl+C, Ctrl+V – Ctrl+Shift+V asks how many times.
//
// What gets copied follows Delete: selected notes (a chord as a whole), otherwise a time
// range marked last (the notes of all tracks in it), otherwise the selected clip.
// A paste goes right after the copy, and every further one right after the one before –
// so one bar of a beat becomes four with Ctrl+V Ctrl+V Ctrl+V. A click into the ruler or
// into a track puts the next paste there instead (and, for a copy from one track, into
// that track). The planning (where the notes go, which clips grow) is in pasteplan.ts.

import { h, modal } from "./dom.js";
import { plural, t } from "./i18n.js";
import { drumMode, noteKey, noteSel } from "./pianoroll.js";
import { clipLengthBeats, findClip, notify, project, rangeFocus, run, selection, snapshot, viewport } from "./store.js";
import { type CopiedTrack, copySpan, copyUnit, notesInRange, planPaste, planPasteClip } from "./pasteplan.js";
import { barBeat, rangeLabel } from "./editmath.js";
import type { Clip, Command, Project, Track } from "./types.js";

type Board =
  | { kind: "notes"; tracks: CopiedTrack[]; length: number; unit: number; what: string }
  | { kind: "clip"; trackId: number; clip: Clip; length: number; unit: number; what: string };

let board: Board | null = null;
/** Where the next paste goes (beats) – and into which track, after a click into one. */
let cursor = 0;
let cursorTrack: number | null = null;
/** "Paste several times" remembers its last count. */
let lastTimes = 3;

/** Something to paste? */
export const canPaste = (): boolean => board != null;

/** Copies the selection (see above). False: nothing selected – the key stays the browser's. */
export function copySelection(): boolean {
  const p = project();
  if (!p) return false;
  const bpb = Math.max(1, p.beatsPerBar);
  const sel = noteSel.peek();
  if (sel?.keys.length) {
    const found = findClip(p, { trackId: sel.trackId, clipId: sel.clipId });
    if (found?.clip.source.type === "notes") {
      const keys = new Set(sel.keys);
      const start = found.clip.startBeats;
      const chosen = found.clip.source.notes.filter((n) => keys.has(noteKey(n))).map((n) => ({ ...n, startBeats: start + n.startBeats }));
      if (chosen.length) {
        const unit = copyUnit(drumMode(found.track) != null, chosen, bpb);
        const [a, b] = copySpan(chosen, unit);
        const chords = new Set(chosen.map((n) => n.chord ?? 0));
        const what = chosen.every((n) => n.chord) ? plural(chords.size, "{n} chord", "{n} chords") : plural(chosen.length, "{n} note", "{n} notes");
        board = { kind: "notes", tracks: [{ trackId: found.track.id, notes: chosen.map((n) => ({ ...n, startBeats: n.startBeats - a })) }], length: b - a, unit, what };
        return copied(b, bpb);
      }
    }
  }
  const range = snapshot.peek()?.engine.loopRange ?? null;
  if (range && (rangeFocus.peek() || !selection.peek())) {
    const tracks = notesInRange(p, range[0], range[1]);
    if (!tracks.length) {
      notify(t("No notes in {range} – copying takes notes, not recordings", { range: rangeLabel(range[0], range[1], bpb) }));
      return true;
    }
    board = { kind: "notes", tracks, length: range[1] - range[0], unit: bpb, what: rangeLabel(range[0], range[1], bpb) };
    return copied(range[1], bpb);
  }
  const found = findClip(p, selection.peek());
  if (found) {
    const length = clipLengthBeats(found.clip, p.tempoBpm);
    board = { kind: "clip", trackId: found.track.id, clip: structuredClone(found.clip), length, unit: bpb, what: t("clip \"{name}\"", { name: found.clip.name }) };
    return copied(found.clip.startBeats + length, bpb);
  }
  return false;
}

function copied(end: number, bpb: number): boolean {
  cursor = end;
  cursorTrack = null;
  notify(t("Copied {what} – Ctrl+V pastes it at {at}, Ctrl+Shift+V several times", { what: board!.what, at: barBeat(end, bpb) }));
  return true;
}

/**
 * A click put the playhead or the entry point somewhere: the next paste goes there (onto the
 * copy's grid – the bar for a beat), into `trackId` if given.
 */
export function setPasteTarget(beat: number, trackId: number | null): void {
  if (!board) return;
  cursor = Math.max(0, Math.floor(beat / board.unit + 1e-6) * board.unit);
  cursorTrack = trackId;
}

/** Track a copy from `source` goes into: the one clicked last if it can take it, otherwise its own. */
function targetTrack(p: Project, source: number, audio: boolean): Track | undefined {
  const fits = (t: Track | undefined) => !!t && (audio ? t.kind === "audio" : t.kind === "instrument");
  const clicked = p.tracks.find((x) => x.id === cursorTrack);
  return fits(clicked) ? clicked : p.tracks.find((x) => x.id === source);
}

/** Pastes the copy `times` times in a row – one undo step. */
export async function paste(times = 1): Promise<boolean> {
  const p = project();
  const b = board;
  if (!p || !b) {
    notify(t("Nothing copied yet – select notes, a clip or a time range and press Ctrl+C"));
    return false;
  }
  const n = Math.max(1, Math.round(times));
  const at = cursor;
  const commands: Command[] = [];
  if (b.kind === "clip") {
    const track = targetTrack(p, b.trackId, b.clip.source.type === "audio");
    if (track) commands.push(...planPasteClip(track.id, b.clip, at, b.length, n));
  } else {
    for (const ct of b.tracks) {
      const track = b.tracks.length === 1 ? targetTrack(p, ct.trackId, false) : p.tracks.find((x) => x.id === ct.trackId);
      if (track) commands.push(...planPaste(track, ct.notes, at, b.length, n, t("Notes")));
    }
  }
  if (!commands.length) {
    notify(t("The track of the copy is gone – click into a track to paste there"));
    return false;
  }
  const label = n > 1 ? t("Paste {what} {n}×", { what: b.what, n }) : t("Paste {what}", { what: b.what });
  if (!(await run({ type: "batch", label, commands }))) return false;
  cursor = at + n * b.length;
  reveal(at, cursor);
  return true;
}

/** Ctrl+Shift+V: asks how many times, then pastes them one after the other. */
export async function pasteRepeated(): Promise<void> {
  const b = board;
  const p = project();
  if (!b || !p) {
    void paste();
    return;
  }
  const input = h("input", { type: "number", min: 1, max: 64, step: 1, value: String(lastTimes), class: "lib-input modal-input paste-times" }) as HTMLInputElement;
  setTimeout(() => input.select(), 0);
  const hint = h("div", { class: "modal-hint" });
  const update = () => {
    const n = Math.max(1, Math.min(64, Math.round(Number(input.value)) || 1));
    hint.textContent = t("{what}, {n}× one after the other – from {from} to {to}", { what: b.what, n, from: barBeat(cursor, p.beatsPerBar), to: barBeat(cursor + n * b.length, p.beatsPerBar) });
  };
  input.addEventListener("input", update);
  update();
  const choice = await modal(t("Paste several times"), [h("label", { class: "paste-times-row" }, t("How many times?"), input), hint], [
    { label: t("Paste"), value: "ok", kind: "blue" },
    { label: t("Cancel"), value: "cancel", kind: "ghost" },
  ], input);
  const n = Math.round(Number(input.value));
  if (choice !== "ok" || !(n >= 1)) return;
  lastTimes = Math.min(64, n);
  await paste(lastTimes);
}

/** Scrolls the timeline so the end of what was pasted is in view. */
function reveal(from: number, to: number): void {
  const width = document.querySelector("kw-timeline")?.clientWidth ?? 0;
  if (!width) return;
  viewport.update((v) => {
    const x0 = from * v.pxPerBeat - v.scrollX;
    const x1 = to * v.pxPerBeat - v.scrollX;
    if (x1 <= width - 24 && x0 >= 0) return v;
    return { ...v, scrollX: Math.max(0, to * v.pxPerBeat - width * 0.75) };
  });
}
