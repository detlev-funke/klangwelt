// Harmony Studio: chords on a time line under the melody – pure calculation, testable in Node.
//
// A chord is a unit of a note clip in the chord track (notes with the same Note.chord). In the
// studio it lies at its place in time under the melody: putting one there, moving it or making
// it longer makes whatever lay there give way – shortened, split or removed – and nothing else
// moves, so every chord stays under the part of the melody it was chosen for.

import { chordUnits } from "./chordstrip.js";

export interface LaneNote {
  pitch: number;
  startBeats: number;
  lengthBeats: number;
  velocity: number;
  chord?: number;
}

/** A note clip of the chord track: where it starts and how long it is (beats). */
export interface LaneClip<N extends LaneNote = LaneNote> {
  id: number;
  startBeats: number;
  lengthBeats: number;
  notes: readonly N[];
}

/** A chord on the time line: its clip and number, start and end in project beats. */
export interface LaneChord {
  clipId: number;
  chordId: number;
  start: number;
  end: number;
}

const EPS = 1e-6;
/** Shortest piece that stays when a chord gives way (a sixteenth). */
const MIN = 0.25 - EPS;
/** Chords end slightly before the next one (as the core writes them). */
export const HOLD = 0.98;

const byTime = (a: LaneNote, b: LaneNote) => a.startBeats - b.startBeats || a.pitch - b.pitch;

/** Every chord of the track's clips, by time. */
export function laneChords(clips: readonly LaneClip[]): LaneChord[] {
  return clips
    .flatMap((c) => chordUnits(c.notes).map((u) => ({ clipId: c.id, chordId: u.id, start: c.startBeats + u.start, end: c.startBeats + Math.min(u.end, c.lengthBeats + 0.25) })))
    .sort((a, b) => a.start - b.start || a.clipId - b.clipId);
}

/** The chord sounding at `beat` (or null). */
export function chordAt(lane: readonly LaneChord[], beat: number): LaneChord | null {
  return lane.find((u) => u.start <= beat + EPS && beat < u.end - EPS) ?? null;
}

/** The chords before `beat` (those that begin before it), in order – what a new chord there follows. */
export function chordsBefore(lane: readonly LaneChord[], beat: number): LaneChord[] {
  return lane.filter((u) => u.start < beat - EPS);
}

/** The finest step (beats): a "free" grid is this fine. */
export const FINEST = 1 / 96;

/**
 * Where a chord put at `beat` begins: on the grid (`grid` beats – a bar, the beat, a sixteenth
 * … or free), or right at the end of the chord before it when that lies less than one grid
 * step (at least `magnet` beats) back – so a progression grows without gaps.
 */
export function snapStart(lane: readonly LaneChord[], beat: number, grid: number, magnet = 0): number {
  const g = Math.max(FINEST, grid);
  const b = Math.max(0, Math.floor(beat / g + EPS) * g);
  const prev = lane.filter((u) => u.end <= beat + EPS).reduce((m, u) => Math.max(m, u.end), -Infinity);
  return beat - prev >= -EPS && beat - prev < Math.max(g, magnet) - EPS ? prev : b;
}

/** Where a chord that begins at `start` ends when the second click is at `beat`: on the grid, at least one step long. */
export function snapEnd(start: number, beat: number, grid: number): number {
  const g = Math.max(FINEST, grid);
  return Math.max(start + g, Math.ceil(beat / g - EPS) * g);
}

/** A length typed in beats: "2", "1.5", "1,5" or a fraction "2/3"; null if it isn't one. */
export function parseBeats(text: string): number | null {
  const s = text.trim().replace(",", ".");
  const frac = /^(\d+(?:\.\d+)?)\s*\/\s*(\d+(?:\.\d+)?)$/.exec(s);
  const v = frac ? Number(frac[1]) / Number(frac[2]) : /^\d*\.?\d+$/.test(s) ? Number(s) : NaN;
  return Number.isFinite(v) && v > 0 ? v : null;
}

/**
 * Takes the range [a, b) (beats in the clip) out of notes: notes inside it go, notes across an
 * edge are shortened, a note across the whole range is split – its tail a chord of its own
 * (a fresh number per chord, from `next`). Pieces shorter than a sixteenth go too.
 */
export function clearRange<N extends LaneNote>(notes: readonly N[], a: number, b: number, next: () => number): { notes: N[]; changed: boolean } {
  const tails = new Map<number, number>();
  const out: N[] = [];
  let changed = false;
  for (const n of notes) {
    const s = n.startBeats;
    const e = n.startBeats + n.lengthBeats;
    if (e <= a + EPS || s >= b - EPS) {
      out.push(n);
      continue;
    }
    changed = true;
    if (s < a - EPS && a - s >= MIN) out.push({ ...n, lengthBeats: a - s });
    if (e > b + EPS && e - b >= MIN) {
      let chord = n.chord;
      if (chord && s < a - EPS) {
        // split in two: the part after the range is a chord of its own
        if (!tails.has(chord)) tails.set(chord, next());
        chord = tails.get(chord)!;
      }
      out.push({ ...n, startBeats: b, lengthBeats: e - b, ...(chord ? { chord } : {}) });
    }
  }
  return { notes: changed ? out.sort(byTime) : [...notes], changed };
}

/** Next free chord number for notes. */
const nextChordId = (notes: readonly LaneNote[]) => notes.reduce((m, n) => Math.max(m, n.chord ?? 0), 0) + 1;

/** The new state of a clip after an edit: its notes and, if it changed, its length. */
export interface ClipEdit<N extends LaneNote = LaneNote> {
  id: number;
  notes: N[];
  lengthBeats?: number;
}

export interface PlaceResult<N extends LaneNote = LaneNote> {
  /** Clips whose notes (or length) changed. */
  changed: ClipEdit<N>[];
  /** A new clip for the chord – no clip held its place. */
  added: { startBeats: number; lengthBeats: number; notes: N[] } | null;
  /** Where the chord went: its clip (null = the new one) and number. */
  at: { clipId: number | null; chordId: number };
}

/**
 * Puts a chord at [start, start + length) (project beats) into the chord track's clips: what
 * lay there gives way in every clip (`clearRange`); the chord goes into the clip that holds
 * the place – or ends right there, which grows – otherwise into a new clip. `voices`: its notes
 * (pitch as written and velocity, bass first), each held for the chord's length. `remove`: a
 * chord taken out first – moving or stretching one.
 */
export function placeChord(
  clips: readonly LaneClip[],
  chord: { start: number; length: number; voices: ReadonlyArray<{ pitch: number; velocity: number }> },
  remove: { clipId: number; chordId: number } | null = null,
): PlaceResult {
  const start = Math.max(0, chord.start);
  const end = start + Math.max(0.25, chord.length);
  const work = new Map<number, { notes: LaneNote[]; lengthBeats: number; changed: boolean; grown: boolean }>();
  for (const c of clips) {
    let notes = [...c.notes];
    let changed = false;
    if (remove && remove.clipId === c.id) {
      const before = notes.length;
      notes = notes.filter((n) => n.chord !== remove.chordId);
      changed = notes.length !== before;
    }
    work.set(c.id, { notes, lengthBeats: c.lengthBeats, changed, grown: false });
  }
  // what lies in the range gives way, in every clip
  for (const c of clips) {
    const w = work.get(c.id)!;
    let free = nextChordId(w.notes);
    const r = clearRange(w.notes, start - c.startBeats, end - c.startBeats, () => free++);
    if (r.changed) {
      w.notes = r.notes;
      w.changed = true;
    }
  }
  const host =
    clips.find((c) => c.startBeats <= start + EPS && start < c.startBeats + c.lengthBeats - EPS) ??
    clips.find((c) => Math.abs(c.startBeats + c.lengthBeats - start) < EPS);
  const make = (offset: number, id: number) =>
    chord.voices.map((v) => ({ pitch: v.pitch, velocity: v.velocity, startBeats: offset, lengthBeats: (end - start) * HOLD, chord: id }));
  let added: PlaceResult["added"] = null;
  let at: PlaceResult["at"];
  if (host) {
    const w = work.get(host.id)!;
    const id = nextChordId(w.notes);
    w.notes = [...w.notes, ...make(start - host.startBeats, id)].sort(byTime);
    w.changed = true;
    if (end - host.startBeats > w.lengthBeats + EPS) {
      w.lengthBeats = end - host.startBeats;
      w.grown = true;
    }
    at = { clipId: host.id, chordId: id };
  } else {
    added = { startBeats: start, lengthBeats: end - start, notes: make(0, 1) };
    at = { clipId: null, chordId: 1 };
  }
  const changed: ClipEdit[] = [];
  for (const c of clips) {
    const w = work.get(c.id)!;
    if (w.changed) changed.push({ id: c.id, notes: w.notes, ...(w.grown ? { lengthBeats: w.lengthBeats } : {}) });
  }
  return { changed, added, at };
}

/** A chord's notes as voices (pitch and velocity, bass first) – to put it somewhere else. */
export function voicesOf(clip: LaneClip, chordId: number): Array<{ pitch: number; velocity: number }> {
  return clip.notes.filter((n) => n.chord === chordId).sort((a, b) => a.pitch - b.pitch).map((n) => ({ pitch: n.pitch, velocity: n.velocity }));
}

/** Voices for a chord voiced by the core (sounding MIDI, bass first) on a track transposed by `shift` semitones. */
export function voicesFor(midi: readonly number[], shift = 0): Array<{ pitch: number; velocity: number }> {
  return midi.map((m, j) => ({ pitch: Math.max(0, Math.min(127, m - shift)), velocity: j === 0 ? 88 : 76 }));
}

/** Takes a chord out: its notes go, the place stays empty. */
export function removeChordAt(clip: LaneClip, chordId: number): ClipEdit {
  return { id: clip.id, notes: clip.notes.filter((n) => n.chord !== chordId) };
}

/**
 * Hover suggestions: chords that fit the melody there (`fits`, 1 = every weighty note a chord
 * tone) and chords that follow well on the one before (`next`, functional harmony and the
 * library), merged – what both say first. `key` names a chord the same way in both lists.
 */
export function rankSuggestions<A extends { fit: number }, B extends { score: number }>(
  fits: readonly A[],
  next: readonly B[],
  key: (x: A | B) => string,
  count = 8,
): Array<{ item: A | B; fit: number | null; follow: number | null; score: number }> {
  const top = next.reduce((m, s) => Math.max(m, s.score), 0) || 1;
  const all = new Map<string, { item: A | B; fit: number | null; follow: number | null; score: number }>();
  for (const f of fits) all.set(key(f), { item: f, fit: f.fit, follow: null, score: 0 });
  for (const s of next) {
    const k = key(s);
    const e = all.get(k);
    if (e) e.follow = Math.max(e.follow ?? 0, s.score / top);
    else all.set(k, { item: s, fit: null, follow: s.score / top, score: 0 });
  }
  const melody = fits.length > 0;
  for (const e of all.values()) {
    // without a melody there: the continuation alone; with one, a chord that clashes sinks
    // (twice as far as it clashes) below one the melody says nothing about
    const fit = e.fit == null ? -0.2 : e.fit < 0 ? 2 * e.fit : e.fit;
    e.score = melody ? fit + 0.6 * (e.follow ?? 0) : e.follow ?? 0;
  }
  return [...all.values()].sort((a, b) => b.score - a.score).slice(0, count);
}
