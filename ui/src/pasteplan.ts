// Copy and paste in the timeline, the pure part (without DOM): which span a copy
// covers and which commands put it in again – also directly testable in Node.
//
// A copy is a span of time: the notes in it (relative to its start) and its length.
// Pasting puts the span at a position: into the note clip that lies there or ends right
// there (it grows), otherwise into a new clip. What the clip had in that span is replaced
// (a stamp, not a layer: a beat pasted over a beat stays one beat). Chord units keep
// together and get numbers of their own in the clip they land in.

import type { Clip, Command, Note, Project, Track } from "./types.js";

const EPS = 1e-6;

/** Notes of one track in a copy, relative to the start of the copied span. */
export interface CopiedTrack {
  trackId: number;
  notes: Note[];
}

/** Grid a copy of these notes snaps to: a bar for drums (a beat repeats bar by bar),
 *  a sixteenth for chords (their own rhythm), otherwise a beat. */
export function copyUnit(drums: boolean, notes: ReadonlyArray<{ chord?: number }>, beatsPerBar: number): number {
  if (drums) return Math.max(1, beatsPerBar);
  return notes.length && notes.every((n) => (n.chord ?? 0) > 0) ? 0.25 : 1;
}

/** Span of notes (positions in the project) on the grid `unit`: from the unit of the first
 *  onset to the end of the unit the last note ends in – never empty. */
export function copySpan(notes: ReadonlyArray<{ startBeats: number; lengthBeats: number }>, unit: number): [number, number] {
  if (!notes.length) return [0, unit];
  const first = Math.min(...notes.map((n) => n.startBeats));
  // a note may end a hair before the grid (chords are written 2 % short): that is still the unit
  const last = Math.max(...notes.map((n) => n.startBeats + n.lengthBeats));
  const start = Math.floor(first / unit + EPS) * unit;
  const end = Math.ceil(last / unit - 0.03) * unit;
  return [start, Math.max(end, start + unit)];
}

/** Notes of all instrument tracks that start in [start, end) – relative to `start`, cut off at `end`. */
export function notesInRange(p: Project, start: number, end: number): CopiedTrack[] {
  const out: CopiedTrack[] = [];
  for (const t of p.tracks) {
    if (t.kind !== "instrument") continue;
    const notes: Note[] = [];
    for (const c of t.clips) {
      if (c.source.type !== "notes") continue;
      for (const n of c.source.notes) {
        const at = c.startBeats + n.startBeats;
        if (at < start - EPS || at >= end - EPS) continue;
        notes.push({ ...n, startBeats: at - start, lengthBeats: Math.min(n.lengthBeats, end - at) });
      }
    }
    if (notes.length) out.push({ trackId: t.id, notes });
  }
  return out;
}

/** Working copy of a note clip while pasting (id null: a clip that pasting creates). */
interface Work {
  id: number | null;
  start: number;
  length: number;
  notes: Note[];
  changed: boolean;
}

const byTime = (a: Note, b: Note) => a.startBeats - b.startBeats || a.pitch - b.pitch;

/**
 * Commands that paste `notes` (relative to the copied span of `length` beats) `times`
 * times in a row into the track, the first at `at` – one batch for one undo step.
 */
export function planPaste(track: Track, notes: readonly Note[], at: number, length: number, times: number, clipName: string): Command[] {
  const work: Work[] = track.clips.flatMap((c) =>
    c.source.type === "notes" ? [{ id: c.id, start: c.startBeats, length: c.source.lengthBeats, notes: c.source.notes, changed: false }] : []);
  for (let k = 0; k < Math.max(1, times); k++) {
    const pos = Math.max(0, at + k * length);
    // the clip that lies there (the latest one, if several do), otherwise one that ends right there
    const inside = work.filter((w) => w.start <= pos + EPS && pos < w.start + w.length - EPS).sort((a, b) => b.start - a.start)[0];
    let host = inside ?? work.find((w) => Math.abs(w.start + w.length - pos) < EPS);
    if (!host) {
      host = { id: null, start: pos, length: 0, notes: [], changed: true };
      work.push(host);
    }
    const rel = pos - host.start;
    const kept = host.notes.filter((n) => n.startBeats < rel - EPS || n.startBeats >= rel + length - EPS);
    // chord units: numbers that are free in this clip
    let next = Math.max(0, ...host.notes.map((n) => n.chord ?? 0)) + 1;
    const ids = new Map<number, number>();
    const pasted = notes.map((n) => {
      const out: Note = { ...n, startBeats: rel + n.startBeats };
      if (n.chord) {
        if (!ids.has(n.chord)) ids.set(n.chord, next++);
        out.chord = ids.get(n.chord)!;
      }
      return out;
    });
    host.notes = [...kept, ...pasted].sort(byTime);
    host.length = Math.max(host.length, rel + length);
    host.changed = true;
  }
  return work.filter((w) => w.changed).map((w): Command => w.id == null
    ? { type: "addClip", trackId: track.id, clip: { id: 0, name: clipName, startBeats: w.start, source: { type: "notes", lengthBeats: w.length, notes: w.notes } } }
    : { type: "setClipNotes", trackId: track.id, clipId: w.id, notes: w.notes, lengthBeats: w.length });
}

/** Commands that paste a whole clip `times` times in a row, the first copy at `at`. */
export function planPasteClip(trackId: number, clip: Clip, at: number, length: number, times: number): Command[] {
  return Array.from({ length: Math.max(1, times) }, (_, k): Command => ({
    type: "addClip",
    trackId,
    clip: { ...clip, id: 0, startBeats: Math.max(0, at + k * length), source: structuredClone(clip.source) },
  }));
}
