// Copy and paste in the timeline, the pure part (ui/src/pasteplan.ts) – directly from the build (ui/dist).
import { test } from "node:test";
import assert from "node:assert/strict";
import { copySpan, copyUnit, notesInRange, planPaste, planPasteClip } from "../../ui/dist/pasteplan.js";

const n = (pitch, startBeats, lengthBeats = 0.25, chord) => ({ pitch, startBeats, lengthBeats, velocity: 100, ...(chord ? { chord } : {}) });
const clip = (id, startBeats, lengthBeats, notes) => ({ id, name: "Beat", startBeats, source: { type: "notes", lengthBeats, notes } });
const track = (id, clips, kind = "instrument") => ({ id, name: `T${id}`, kind, clips });

test("copyUnit: a bar for drums, a sixteenth for whole chords, a beat otherwise", () => {
  assert.equal(copyUnit(true, [n(36, 0)], 4), 4);
  assert.equal(copyUnit(false, [n(60, 0, 2, 1), n(64, 0, 2, 1)], 4), 0.25);
  assert.equal(copyUnit(false, [n(60, 0, 2, 1), n(72, 0.5)], 4), 1);
  assert.equal(copyUnit(false, [n(60, 0)], 3), 1);
});

test("copySpan: from the unit of the first onset to the end of the unit of the last note", () => {
  // a beat with its last hi-hat on 3.5: one whole bar
  assert.deepEqual(copySpan([n(36, 4), n(42, 7.5)], 4), [4, 8]);
  // a kick only on 1 and 3: still the whole bar
  assert.deepEqual(copySpan([n(36, 0), n(36, 2)], 4), [0, 4]);
  // a chord written 2 % short (1.5 beats → 1.47): its own length, not the next beat
  assert.deepEqual(copySpan([n(60, 2, 1.47, 3), n(64, 2, 1.47, 3)], 0.25), [2, 3.5]);
  // never empty
  assert.deepEqual(copySpan([n(60, 5, 0)], 1), [5, 6]);
});

test("notesInRange: notes of every instrument track that start in the range, cut off at its end", () => {
  const p = { tracks: [
    track(1, [clip(10, 4, 8, [n(36, 0), n(36, 4), n(42, 3.5, 1)])]),
    track(2, [clip(20, 0, 16, [n(60, 7, 4)])]),
    track(3, [{ id: 30, name: "Rec", startBeats: 0, source: { type: "audio", assetId: "a", sourceBpm: 120, warp: false, durationSecs: 8 } }], "audio"),
  ] };
  assert.deepEqual(notesInRange(p, 4, 8), [
    { trackId: 1, notes: [n(36, 0), n(42, 3.5, 0.5)] },
    { trackId: 2, notes: [n(60, 3, 1)] },
  ]);
});

test("planPaste: right after the clip it grows, the copy is a stamp over what was there", () => {
  const t = track(1, [clip(10, 0, 4, [n(36, 0), n(38, 1)]), clip(11, 8, 4, [n(42, 0.5)])]);
  const bar = [n(36, 0), n(42, 2)];
  // at 4: the clip that ends there takes it
  assert.deepEqual(planPaste(t, bar, 4, 4, 1, "Notes"), [
    { type: "setClipNotes", trackId: 1, clipId: 10, notes: [n(36, 0), n(38, 1), n(36, 4), n(42, 6)], lengthBeats: 8 },
  ]);
  // three times from 4: bars 2 and 3 into clip 10, bar 3 lies in clip 11 – what it had there makes room
  const cmds = planPaste(t, bar, 4, 4, 3, "Notes");
  assert.deepEqual(cmds.map((c) => [c.clipId, c.notes.map((x) => x.startBeats), c.lengthBeats]), [
    [10, [0, 1, 4, 6], 8],
    [11, [0, 2, 4, 6], 8],
  ]);
});

test("planPaste: into empty space one new clip, all copies in it", () => {
  const t = track(1, []);
  assert.deepEqual(planPaste(t, [n(36, 0)], 16, 4, 2, "Notes"), [
    { type: "addClip", trackId: 1, clip: { id: 0, name: "Notes", startBeats: 16, source: { type: "notes", lengthBeats: 8, notes: [n(36, 0), n(36, 4)] } } },
  ]);
});

test("planPaste: chords stay units – with numbers that are free in the clip", () => {
  const t = track(1, [clip(10, 0, 4, [n(48, 0, 1.96, 1), n(52, 0, 1.96, 1), n(55, 2, 1.96, 2)])]);
  const copy = [n(48, 0, 1.96, 1), n(52, 0, 1.96, 1), n(55, 2, 1.96, 2)];
  const [c] = planPaste(t, copy, 4, 4, 2, "Notes");
  assert.deepEqual(c.notes.map((x) => [x.startBeats, x.chord]), [[0, 1], [0, 1], [2, 2], [4, 3], [4, 3], [6, 4], [8, 5], [8, 5], [10, 6]]);
});

test("planPasteClip: copies of a clip one after the other, fresh ids from the core", () => {
  const c = clip(10, 2, 4, [n(60, 0)]);
  const cmds = planPasteClip(3, c, 6, 4, 2);
  assert.deepEqual(cmds.map((x) => [x.type, x.trackId, x.clip.id, x.clip.startBeats]), [["addClip", 3, 0, 6], ["addClip", 3, 0, 10]]);
  // the copies don't share the notes with the original
  assert.notEqual(cmds[0].clip.source.notes, c.source.notes);
});
