// Harmony Studio: chords placed, moved and stretched on the time line – what lies there gives
// way, nothing else moves.
import { test } from "node:test";
import assert from "node:assert/strict";
import { chordAt, chordsBefore, clearRange, laneChords, placeChord, rankSuggestions, snapEnd, snapStart, voicesFor, voicesOf } from "../../ui/dist/studiomath.js";

/** A chord of three notes at `start` (beats in the clip), `len` long, number `id`. */
const chord = (id, start, len, root = 48) =>
  [0, 4, 7].map((d, j) => ({ pitch: root + d, startBeats: start, lengthBeats: len * 0.98, velocity: j ? 76 : 88, chord: id }));
const clip = (id, startBeats, lengthBeats, notes) => ({ id, startBeats, lengthBeats, notes });
const units = (notes) => [...new Set(notes.map((n) => n.chord))].map((id) => {
  const g = notes.filter((n) => n.chord === id);
  return [id, Math.min(...g.map((n) => n.startBeats)), Math.ceil(Math.max(...g.map((n) => n.startBeats + n.lengthBeats)) * 4 - 0.2) / 4];
}).sort((x, y) => x[1] - y[1]);

test("the lane: every chord of the chord track by time, what sounds where, what comes before", () => {
  const clips = [clip(7, 8, 8, [...chord(1, 0, 4), ...chord(2, 4, 4)]), clip(3, 0, 8, [...chord(1, 0, 8)])];
  const lane = laneChords(clips);
  assert.deepEqual(lane.map((u) => [u.clipId, u.chordId, u.start, u.end]), [[3, 1, 0, 8], [7, 1, 8, 12], [7, 2, 12, 16]]);
  assert.deepEqual(chordAt(lane, 9.5), lane[1]);
  assert.equal(chordAt(lane, 16), null);
  assert.deepEqual(chordsBefore(lane, 12).map((u) => u.start), [0, 8]);
});

test("snapping: a new chord starts on the beat, or right after the one before; the second click sets the end", () => {
  const lane = [{ clipId: 1, chordId: 1, start: 0, end: 6.5 }];
  assert.equal(snapStart(lane, 9.7, 1), 9);
  // less than a step after the chord before: it joins on
  assert.equal(snapStart(lane, 6.9, 1), 6.5);
  assert.equal(snapStart(lane, 6.9, 0.25), 6.75);
  assert.equal(snapEnd(4, 9.2, 1), 10);
  assert.equal(snapEnd(4, 3, 1), 5);
  assert.equal(snapEnd(4, 4.3, 0.25), 4.5);
});

test("clearing a range: notes inside go, across an edge they are shortened, across the whole range split", () => {
  let next = 10;
  const notes = [...chord(1, 0, 8), ...chord(2, 8, 4)];
  const r = clearRange(notes, 2, 4, () => next++);
  assert.ok(r.changed);
  assert.deepEqual(units(r.notes), [[1, 0, 2], [10, 4, 8], [2, 8, 12]]);
  // a range over nothing changes nothing
  const same = clearRange(notes, 12, 14, () => next++);
  assert.equal(same.changed, false);
  assert.deepEqual(same.notes, notes);
});

test("placing a chord: into the clip that holds the place, what lay there gives way, nothing else moves", () => {
  const clips = [clip(1, 0, 16, [...chord(1, 0, 4), ...chord(2, 4, 4), ...chord(3, 8, 8)])];
  const voices = voicesFor([45, 52, 57, 60]);
  assert.deepEqual(voices.map((v) => v.velocity), [88, 76, 76, 76]);
  // a chord over beats 6–10: chord 2 ends at 6, chord 3 starts at 10
  const r = placeChord(clips, { start: 6, length: 4, voices });
  assert.equal(r.added, null);
  assert.equal(r.at.clipId, 1);
  const [c] = r.changed;
  assert.deepEqual(units(c.notes), [[1, 0, 4], [2, 4, 6], [4, 6, 10], [3, 10, 16]]);
  assert.equal(c.lengthBeats, undefined);
  // after the end of the clip: it grows
  const g = placeChord(clips, { start: 16, length: 3, voices });
  assert.equal(g.changed[0].lengthBeats, 19);
  // with no clip there: a clip of its own
  const n = placeChord(clips, { start: 24, length: 2, voices });
  assert.equal(n.changed.length, 0);
  assert.deepEqual([n.added.startBeats, n.added.lengthBeats, n.added.notes.length], [24, 2, 4]);
});

test("moving and stretching a chord: it is taken out and put in again, its own voices along", () => {
  const clips = [clip(1, 0, 16, [...chord(1, 0, 4), ...chord(2, 4, 4), ...chord(3, 8, 4)])];
  const v = voicesOf(clips[0], 2);
  assert.deepEqual(v.map((x) => x.pitch), [48, 52, 55]);
  // chord 2 longer, up to beat 10: chord 3 gives way up to there
  const s = placeChord(clips, { start: 4, length: 6, voices: v }, { clipId: 1, chordId: 2 });
  assert.deepEqual(units(s.changed[0].notes), [[1, 0, 4], [4, 4, 10], [3, 10, 12]]);
  // chord 1 moved behind chord 3: its old place stays empty
  const m = placeChord(clips, { start: 12, length: 4, voices: voicesOf(clips[0], 1) }, { clipId: 1, chordId: 1 });
  assert.deepEqual(units(m.changed[0].notes), [[2, 4, 8], [3, 8, 12], [4, 12, 16]]);
});

test("hover suggestions: what fits the melody there and follows the chord before comes first", () => {
  const key = (x) => x.name;
  const fits = [{ name: "C", fit: 0.9 }, { name: "a", fit: 0.85 }, { name: "G", fit: -0.4 }];
  const next = [{ name: "G", score: 10 }, { name: "a", score: 8 }, { name: "F", score: 6 }];
  const r = rankSuggestions(fits, next, key);
  assert.deepEqual(r.map((x) => x.item.name), ["a", "C", "F", "G"]);
  // no melody there: the continuation decides
  assert.deepEqual(rankSuggestions([], next, key).map((x) => x.item.name), ["G", "a", "F"]);
});
