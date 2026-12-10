// Chord progression as a strip (Harmony window): the chord units of a note clip (Note.chord)
// laid out by time, moved to another place in the order, or made longer and shorter – the
// chords after it follow (ripple), only in this clip. Pure calculation, testable in Node.

/** A chord unit of a clip: its number, start and end (beats in the clip – see `unitEnd`). */
export interface ChordUnit {
  id: number;
  start: number;
  end: number;
}

interface StripNote {
  pitch: number;
  startBeats: number;
  lengthBeats: number;
  chord?: number;
}

const EPS = 1e-6;
/** Chords end slightly early (0.98 of their length): the end up to the next sixteenth. */
const toSixteenth = (b: number) => Math.ceil(b * 4 - 0.2) / 4;
const byTime = <N extends StripNote>(a: N, b: N) => a.startBeats - b.startBeats || a.pitch - b.pitch;

/**
 * Where a chord unit ends whose notes sound until `held`. The core and the studio hold a chord's
 * notes for 0.98 of its length: on a sixteenth that is the next sixteenth; a length set to any
 * value (typed, dragged freely) comes back exactly as long as it is a whole number of 960ths of a
 * beat – notes changed by hand don't give one, they end on the next sixteenth.
 */
function unitEnd(start: number, held: number): number {
  const six = Math.max(start + 0.25, toSixteenth(held));
  const len = (held - start) / 0.98;
  if (Math.abs(start + len - six) < 0.02) return six;
  const k = len * 960;
  return Math.abs(k - Math.round(k)) < 1e-4 && len >= 0.25 - EPS ? start + Math.round(k) / 960 : six;
}

/** The chord units of a clip's notes, by start. */
export function chordUnits(notes: readonly StripNote[]): ChordUnit[] {
  const m = new Map<number, ChordUnit>();
  for (const n of notes) {
    if (!n.chord) continue;
    const u = m.get(n.chord);
    const end = n.startBeats + n.lengthBeats;
    if (!u) m.set(n.chord, { id: n.chord, start: n.startBeats, end });
    else {
      u.start = Math.min(u.start, n.startBeats);
      u.end = Math.max(u.end, end);
    }
  }
  return [...m.values()].map((u) => ({ ...u, end: unitEnd(u.start, u.end) })).sort((a, b) => a.start - b.start || a.id - b.id);
}

/**
 * Moves chord `id` to place `to` in the order (0 = first). The chords are laid out again from
 * the first one's start, each with its own room – its length and the rest up to the next chord.
 */
export function moveChord<N extends StripNote>(notes: readonly N[], id: number, to: number): N[] {
  const units = chordUnits(notes);
  const from = units.findIndex((u) => u.id === id);
  if (from < 0) return [...notes];
  const room = units.map((u, i) => (units[i + 1]?.start ?? u.end) - u.start);
  const order = units.map((_, i) => i);
  order.splice(from, 1);
  order.splice(Math.max(0, Math.min(order.length, to)), 0, from);
  const shift = new Map<number, number>();
  let at = units[0]!.start;
  for (const i of order) {
    shift.set(units[i]!.id, at - units[i]!.start);
    at += room[i]!;
  }
  return notes.map((n) => {
    const d = n.chord ? shift.get(n.chord) ?? 0 : 0;
    return Math.abs(d) > EPS ? { ...n, startBeats: n.startBeats + d } : n;
  }).sort(byTime);
}

/**
 * Chord `id` gets the length `length` (beats, at least a sixteenth): its notes stretch with it,
 * everything after it in the clip moves by the difference. The clip's length (`clipLength`)
 * follows in whole bars (`bar` beats) – never shorter than its notes.
 */
export function resizeChord<N extends StripNote>(notes: readonly N[], id: number, length: number, clipLength: number, bar: number): { notes: N[]; length: number } {
  const u = chordUnits(notes).find((x) => x.id === id);
  if (!u) return { notes: [...notes], length: clipLength };
  const span = u.end - u.start;
  const want = Math.max(0.25, length);
  const delta = want - span;
  const k = want / span;
  const out = notes.map((n) => {
    if (n.chord === id) return { ...n, startBeats: u.start + (n.startBeats - u.start) * k, lengthBeats: n.lengthBeats * k };
    if (n.startBeats >= u.end - EPS) return { ...n, startBeats: n.startBeats + delta };
    return n;
  }).sort(byTime);
  const b = Math.max(EPS, bar);
  const ceilBar = (x: number) => Math.ceil(x / b - EPS) * b;
  const end = Math.max(0, ...out.map((n) => n.startBeats + n.lengthBeats));
  return { notes: out, length: Math.max(ceilBar(end), ceilBar(clipLength + delta), b) };
}

/** Chord `id` out of the clip: everything after it closes up, the clip shrinks in whole bars. */
export function removeChord<N extends StripNote>(notes: readonly N[], id: number, clipLength: number, bar: number): { notes: N[]; length: number } {
  const u = chordUnits(notes).find((x) => x.id === id);
  if (!u) return { notes: [...notes], length: clipLength };
  const span = u.end - u.start;
  const out = notes.filter((n) => n.chord !== id).map((n) => (n.startBeats >= u.end - EPS ? { ...n, startBeats: n.startBeats - span } : n));
  const b = Math.max(EPS, bar);
  const ceilBar = (x: number) => Math.ceil(x / b - EPS) * b;
  const end = Math.max(0, ...out.map((n) => n.startBeats + n.lengthBeats));
  return { notes: out, length: Math.max(ceilBar(end), ceilBar(clipLength - span), b) };
}
