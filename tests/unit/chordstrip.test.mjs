// The chord strip of the Harmony window, the pure part (ui/src/chordstrip.ts) – from the build (ui/dist).
import { test } from "node:test";
import assert from "node:assert/strict";
import { chordUnits, moveChord, removeChord, resizeChord } from "../../ui/dist/chordstrip.js";

/** A chord unit as written by the core: three voices, 0.98 of its length. */
const chord = (id, start, len, root = 60) => [root, root + 4, root + 7].map((pitch) => ({ pitch, startBeats: start, lengthBeats: len * 0.98, velocity: 80, chord: id }));
const layout = (notes) => chordUnits(notes).map((u) => [u.id, u.start, u.end]);

test("chordUnits: start and end of each chord, the end up to the next sixteenth; loose notes don't count", () => {
  const notes = [...chord(2, 4, 4), ...chord(1, 0, 4), { pitch: 84, startBeats: 1, lengthBeats: 1, velocity: 90 }];
  assert.deepEqual(layout(notes), [[1, 0, 4], [2, 4, 8]]);
});

test("moveChord: the order changes, each chord keeps its length and the rest after it", () => {
  // C (1 bar), F (half a bar) and a rest of half a bar, G (2 bars)
  const notes = [...chord(1, 0, 4), ...chord(2, 4, 2, 65), ...chord(3, 8, 8, 67)];
  // G to the front: G 0–8, C 8–12, F 12–14 (its rest stays with it)
  assert.deepEqual(layout(moveChord(notes, 3, 0)), [[3, 0, 8], [1, 8, 12], [2, 12, 14]]);
  // C to the end: F 0–2 (rest up to 4), G 4–12, C 12–16
  assert.deepEqual(layout(moveChord(notes, 1, 2)), [[2, 0, 2], [3, 4, 12], [1, 12, 16]]);
  // the voices move along, a chord's notes stay together
  const moved = moveChord(notes, 3, 0).filter((n) => n.chord === 3);
  assert.deepEqual(moved.map((n) => [n.pitch, n.startBeats]), [[67, 0], [71, 0], [74, 0]]);
  // same place: nothing changes
  assert.deepEqual(layout(moveChord(notes, 2, 1)), layout(notes));
});

test("moveChord keeps the progression where it starts in the clip", () => {
  const notes = [...chord(1, 4, 4), ...chord(2, 8, 4)];
  assert.deepEqual(layout(moveChord(notes, 2, 0)), [[2, 4, 8], [1, 8, 12]]);
});

test("resizeChord: longer – the chords after it move back, the clip grows in whole bars", () => {
  const notes = [...chord(1, 0, 4), ...chord(2, 4, 4), { pitch: 84, startBeats: 6, lengthBeats: 1, velocity: 90 }];
  const r = resizeChord(notes, 1, 6, 8, 4);
  assert.deepEqual(layout(r.notes), [[1, 0, 6], [2, 6, 10]]);
  assert.equal(r.notes.find((n) => n.pitch === 84).startBeats, 8, "a loose note after it moves too");
  assert.equal(r.length, 12);
  // the voices stretch with the chord
  assert.ok(r.notes.filter((n) => n.chord === 1).every((n) => Math.abs(n.lengthBeats - 4 * 0.98 * 1.5) < 1e-9));
});

test("resizeChord: shorter – the chords after it close up, the clip shrinks to whole bars", () => {
  const notes = [...chord(1, 0, 8), ...chord(2, 8, 4)];
  const r = resizeChord(notes, 1, 4, 12, 4);
  assert.deepEqual(layout(r.notes), [[1, 0, 4], [2, 4, 8]]);
  assert.equal(r.length, 8);
  // never shorter than a sixteenth; an unknown chord changes nothing
  assert.deepEqual(layout(resizeChord(notes, 2, 0, 12, 4).notes).at(-1), [2, 8, 8.25]);
  assert.deepEqual(resizeChord(notes, 9, 4, 12, 4), { notes, length: 12 });
});

test("removeChord: the chords after it close up, the clip shrinks to whole bars", () => {
  const notes = [...chord(1, 0, 4), ...chord(2, 4, 4), ...chord(3, 8, 4)];
  const r = removeChord(notes, 2, 12, 4);
  assert.deepEqual(layout(r.notes), [[1, 0, 4], [3, 4, 8]]);
  assert.equal(r.length, 8);
  assert.equal(r.notes.length, 6);
  assert.deepEqual(removeChord(notes, 9, 12, 4), { notes, length: 12 });
});
