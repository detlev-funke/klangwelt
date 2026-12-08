// Pure calculation helpers of the timeline (ui/src/editmath.ts) – directly from the build (ui/dist).
import { test } from "node:test";
import assert from "node:assert/strict";
import { carryAcrossClips, carryToFollowingBars, clipSpan, clipsAfter, fmtShift, hScroll, rangeGrid, rangeWithStart, rangeWithStop, snapTo } from "../../ui/dist/editmath.js";
import { setLanguage } from "../../ui/dist/i18n.js";
import { loadDict } from "../../ui/scripts/i18n-keys.mjs";

// The expectations are the German texts (written for the German UI): with the
// German dictionary, the English keys in editmath.ts must give exactly these.
setLanguage("de", await loadDict("de"));

const n = (startBeats, lengthBeats = 1) => ({ startBeats, lengthBeats });

test("snapTo rounds to the grid, 0 = free", () => {
  assert.equal(snapTo(1.13, 0.25), 1.25);
  assert.equal(snapTo(1.12, 0.25), 1);
  assert.equal(snapTo(1.13, 0), 1.13);
});

test("fmtShift: bars and beats readable", () => {
  assert.equal(fmtShift(0, 4), "±0");
  assert.equal(fmtShift(1, 4), "+1 Schlag");
  assert.equal(fmtShift(-2, 4), "−2 Schläge");
  assert.equal(fmtShift(4, 4), "+1 Takt");
  assert.equal(fmtShift(9.5, 4), "+2 Takte 1,5 Schläge");
  assert.equal(fmtShift(-0.25, 3), "−0,25 Schläge");
});

test("rangeGrid: beats, bars when zoomed out, free with Alt", () => {
  assert.equal(rangeGrid(60, 4, false), 1);
  assert.equal(rangeGrid(12, 4, false), 4);
  assert.equal(rangeGrid(12, 3, true), 0);
});

test("clipSpan: notes inside the clip change nothing", () => {
  assert.deepEqual(clipSpan([n(0), n(3)], 4, 4, 8), { lo: 0, hi: 4 });
});

test("clipSpan: a note past the end extends to whole bars", () => {
  assert.deepEqual(clipSpan([n(0), n(4.5)], 4, 4, 0), { lo: 0, hi: 8 });
  assert.deepEqual(clipSpan([n(7.5, 1)], 4, 4, 0), { lo: 0, hi: 12 }, "Ende 8,5 → drei Takte");
  assert.deepEqual(clipSpan([n(0), n(4)], 3, 3, 0), { lo: 0, hi: 6 }, "Dreiertakt");
});

test("clipSpan: a note before the start extends by whole bars to the left", () => {
  assert.deepEqual(clipSpan([n(-1), n(2)], 4, 4, 8), { lo: -4, hi: 4 });
  assert.deepEqual(clipSpan([n(-5)], 4, 4, 8), { lo: -8, hi: 4 });
});

test("clipSpan: to the left at most up to the project start", () => {
  assert.deepEqual(clipSpan([n(-1.5)], 4, 4, 2), { lo: -2, hi: 4 });
});

test("clipSpan: both at once", () => {
  assert.deepEqual(clipSpan([n(-1), n(5)], 4, 4, 4), { lo: -4, hi: 8 });
});

test("barBeat and rangeLabel: bars readable", async () => {
  const { barBeat, rangeLabel } = await import("../../ui/dist/editmath.js");
  assert.equal(barBeat(0, 4), "1.1");
  assert.equal(barBeat(6.5, 4), "2.3,5");
  assert.equal(rangeLabel(4, 8, 4), "Takt 2");
  assert.equal(rangeLabel(4, 12, 4), "Takt 2–3");
  assert.equal(rangeLabel(2, 5, 4), "Takt 1.3 – 2.2");
});

test("gridLabel/gridOf: grid as note value", async () => {
  const { gridLabel, gridOf } = await import("../../ui/dist/editmath.js");
  assert.equal(gridLabel(0.5, 4), "1/8");
  assert.equal(gridLabel(1, 4), "1/4");
  assert.equal(gridLabel(0.25, 4), "1/16");
  assert.equal(gridLabel(1, 8), "1/8");
  assert.equal(gridOf(16, 4), 0.25);
  assert.equal(gridOf(8, 8), 1);
});

test("files: audio, scores, folders", async () => {
  const { isAudioPath, isScorePath, baseName } = await import("../../ui/dist/files.js");
  assert.ok(isAudioPath("C:\\Musik\\Lied.WAV"));
  assert.ok(isAudioPath("/a/b.flac") && isAudioPath("x.mp3") && isAudioPath("x.opus"));
  assert.ok(!isAudioPath("x.mxl") && !isAudioPath("ordner"));
  assert.ok(isScorePath("x.musicxml") && isScorePath("C:\\Noten") && !isScorePath("x.wav"));
  assert.equal(baseName("C:\\Musik\\Lied.wav"), "Lied.wav");
});

test("hScroll: the bar spans the piece plus room, the thumb is the visible part", () => {
  // piece ends at beat 30 → 32 (8 bars) + 8 beats of room = 40 beats; view 10 beats on 400 px
  const g = hScroll(30, 4, 0, 10, 400);
  assert.equal(g.totalBeats, 40);
  assert.equal(g.maxBeats, 30);
  assert.equal(g.thumbX, 0);
  assert.equal(g.thumbW, 100);
  assert.equal(g.beatsPerPx, 30 / 300);
  // scrolled to the end: the thumb touches the right edge
  const e = hScroll(30, 4, 30, 10, 400);
  assert.equal(e.thumbX + e.thumbW, 400);
  // scrolled past the piece: the bar grows with the view, the thumb stays at the right edge
  const far = hScroll(30, 4, 100, 10, 400);
  assert.equal(far.totalBeats, 110);
  assert.equal(Math.round(far.thumbX + far.thumbW), 400);
  // everything fits: the thumb fills the bar, nothing to drag
  const fit = hScroll(4, 4, 0, 200, 400);
  assert.equal(fit.thumbW, 400);
  assert.equal(fit.beatsPerPx, 0);
  // a long piece: the thumb keeps a grabbable width
  assert.equal(hScroll(4000, 4, 0, 10, 400).thumbW, 24);
});

test("play range from the ruler: Start here and Stop here keep the other edge where it can", () => {
  // no range yet: from here to the end of the piece (whole bars), or one bar past it
  assert.deepEqual(rangeWithStart(null, 4, 13, 4), [4, 16]);
  assert.deepEqual(rangeWithStart(null, 20, 13, 4), [20, 24]);
  // a stop after it stays, one before it gives way
  assert.deepEqual(rangeWithStart([2, 10], 6, 13, 4), [6, 10]);
  assert.deepEqual(rangeWithStart([2, 10], 12, 13, 4), [12, 16]);
  assert.deepEqual(rangeWithStop(null, 8, 4), [0, 8]);
  assert.deepEqual(rangeWithStop([4, 12], 10, 4), [4, 10]);
  assert.deepEqual(rangeWithStop([4, 12], 2, 4), [0, 2]);
  assert.deepEqual(rangeWithStop(null, 0, 3), [0, 3]);
});

test("incremental beats: an edit goes on through the bars of the clip and the copies pasted right after it", () => {
  const kick = (b) => ({ pitch: 36, startBeats: b, lengthBeats: 0.25, velocity: 100 });
  const clap = (b) => ({ pitch: 39, startBeats: b, lengthBeats: 0.25, velocity: 100 });
  const bar = (n) => Array.from({ length: n }, (_, i) => kick(i * 4));
  // within one clip of four bars: a clap on 2 in bar 1 goes into bars 2–4
  const one = bar(4);
  assert.deepEqual(carryToFollowingBars(one, [...one, clap(1)], 16, 4).filter((n) => n.pitch === 39).map((n) => n.startBeats), [1, 5, 9, 13]);
  // the clips right after it, a whole number of bars on; one after a gap is not reached
  const src = (n) => ({ type: "notes", lengthBeats: n * 4, notes: bar(n) });
  const clips = [
    { id: 1, startBeats: 0, source: src(4) },
    { id: 3, startBeats: 32, source: src(4) },
    { id: 2, startBeats: 16, source: src(4) },
    { id: 4, startBeats: 52, source: src(2) },
  ];
  const after = clipsAfter(clips, clips[0], 4);
  assert.deepEqual(after.map((a) => [a.clip.id, a.offset]), [[2, 16], [3, 32]]);
  const parts = after.map((a) => ({ id: a.clip.id, offset: a.offset, length: a.clip.source.lengthBeats, notes: a.clip.source.notes }));
  const r = carryAcrossClips(one, [...one, clap(1)], 16, parts, 4);
  assert.deepEqual(r.notes.filter((n) => n.pitch === 39).map((n) => n.startBeats), [1, 5, 9, 13]);
  assert.deepEqual(r.more.map((m) => [m.id, m.notes.filter((n) => n.pitch === 39).map((n) => n.startBeats)]), [[2, [1, 5, 9, 13]], [3, [1, 5, 9, 13]]]);
  // a variation in bar 2 of the second copy (a clap of its own) stops it there; removing works the same way
  parts[1] = { ...parts[1], notes: [...parts[1].notes, clap(5)] };
  const v = carryAcrossClips(one, [...one, clap(1)], 16, parts, 4);
  assert.deepEqual(v.more.map((m) => [m.id, m.notes.filter((n) => n.pitch === 39).map((n) => n.startBeats)]), [[2, [1, 5, 9, 13]], [3, [1, 5]]]);
  const gone = carryAcrossClips(bar(4), bar(4).filter((n) => n.startBeats !== 4), 16, parts, 4);
  assert.deepEqual(gone.notes.map((n) => n.startBeats), [0]);
  assert.deepEqual(gone.more.map((m) => [m.id, m.notes.map((n) => n.startBeats)]), [[2, []], [3, [5]]]);
  // nothing carried anywhere: the notes as they came, no other clip touched
  const same = [...one];
  const n = carryAcrossClips(one, same, 16, parts, 4);
  assert.equal(n.more.length, 0);
  assert.deepEqual(n.notes, same);
});
