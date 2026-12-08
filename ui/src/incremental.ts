// Incremental beats (Rhythm window, menu of drum notes): an edit in one bar of a drum clip
// also goes into the following bars that were the same at that spot – every bar is the one
// before plus its differences, so a variation is added or taken away just where it begins.
// A setting of this device (like the spacing), not of the project. The rhythm grid passes it
// to the core (rhythm_toggle `following`), edits in the timeline carry it over here.

import { carryAcrossClips, clipsAfter } from "./editmath.js";
import { signal } from "./signals.js";
import { project } from "./store.js";
import type { Command, Note } from "./types.js";

const KEY = "klangwelt.inkrementell";

function stored(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

export const incremental = signal(stored());

export function setIncremental(on: boolean): void {
  incremental.value = on;
  try {
    if (on) localStorage.setItem(KEY, "1");
    else localStorage.removeItem(KEY);
  } catch {
    // storage blocked: until the page is closed
  }
}

/**
 * The new notes of a clip – on a drum track with incremental beats on, the edit carried into
 * the following bars: of the clip itself and of the drum clips that follow it without a gap
 * (copies pasted after it). `more` sets the notes of those clips – into the same undo step.
 */
export function carried(trackId: number, clipId: number, orig: readonly Note[], next: Note[]): { notes: Note[]; more: Command[] } {
  const plain = { notes: next, more: [] as Command[] };
  if (!incremental.peek()) return plain;
  const p = project();
  const track = p?.tracks.find((x) => x.id === trackId);
  const clip = track?.clips.find((c) => c.id === clipId);
  if (!p || !track || track.instrument?.kind !== "drums" || !clip || clip.source.type !== "notes") return plain;
  const bar = Math.max(1, p.beatsPerBar);
  const after = clipsAfter(track.clips, clip, bar).flatMap(({ clip: c, offset }) =>
    c.source.type === "notes" ? [{ id: c.id, offset, length: c.source.lengthBeats, notes: c.source.notes }] : [],
  );
  const r = carryAcrossClips(orig, next, clip.source.lengthBeats, after, bar);
  return { notes: r.notes, more: r.more.map((m) => ({ type: "setClipNotes" as const, trackId, clipId: m.id, notes: m.notes })) };
}
