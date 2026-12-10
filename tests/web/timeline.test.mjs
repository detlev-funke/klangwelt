// Timeline in the browser version: the horizontal scrollbar below the tracks (drag the thumb,
// click beside it to page, mouse wheel over it); notes dragged out of their track's visible
// lanes are deleted (one undo step) instead of landing where nobody sees them.
import { before, after } from "node:test";
import assert from "node:assert/strict";
import { startWeb, makeTest, sleep } from "./harness.mjs";

let app;
const test = makeTest(() => app);
before(async () => {
  app = await startWeb();
});
after(async () => {
  await app?.close();
});

let trackId;

/**
 * Empty project with track "Test" in the piano roll: one clip from `clipStart` (`bars` bars long)
 * with `notes`; `ppb` pixels per beat, visible pitches 55–75.
 */
async function setup({ clipStart = 4, bars = 1, notes = [{ pitch: 60, startBeats: 0, lengthBeats: 1, velocity: 100 }], ppb = 80 } = {}) {
  trackId = await app.eval(async (clipStart, bars, notes, ppb) => {
    await T.st.act(T.backend.projectNew());
    await T.backend.transport("stop");
    await T.backend.transport("rewind");
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Test", kind: "instrument" } });
    const t = T.st.snapshot.peek().project.tracks.at(-1);
    if (t.view !== "notes") await T.st.run({ type: "setTrack", trackId: t.id, patch: { view: "notes" } });
    await T.st.run({ type: "addClip", trackId: t.id, clip: { id: 0, name: "Noten", startBeats: clipStart, source: { type: "notes", lengthBeats: 4 * bars, notes } } });
    const pr = await import("./pianoroll.js");
    pr.pitchViews.update((m) => ({ ...m, [t.id]: { low: 55, span: 21 } }));
    pr.noteSel.value = null;
    T.st.viewport.value = { pxPerBeat: ppb, scrollX: 0, scrollY: 0 };
    T.st.selection.value = null;
    T.st.showPanel("spuren");
    await T.sleep(300);
    return t.id;
  }, clipStart, bars, notes, ppb);
}

async function mouse(type, x, y, { buttons = type === "mouseMoved" ? 0 : 1, mods = 0 } = {}) {
  await app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: 1, modifiers: mods });
}

async function drag([x0, y0], [x1, y1], steps = 10) {
  await mouse("mouseMoved", x0, y0);
  await mouse("mousePressed", x0, y0);
  for (let i = 1; i <= steps; i++) {
    await mouse("mouseMoved", x0 + ((x1 - x0) * i) / steps, y0 + ((y1 - y0) * i) / steps, { buttons: 1 });
    await sleep(16);
  }
  await mouse("mouseReleased", x1, y1, { buttons: 0 });
  await sleep(250);
}

/** Bar and thumb of the scrollbar (window pixels) and the view. */
const hbar = () =>
  app.eval(() => {
    const bar = document.querySelector("kw-timeline .tl-hscroll");
    const r = bar.getBoundingClientRect();
    const th = bar.querySelector(".thumb").getBoundingClientRect();
    const tl = document.querySelector("kw-timeline").getBoundingClientRect();
    const v = T.st.viewport.peek();
    return { hidden: bar.hidden, x: r.x, y: r.y, w: r.width, h: r.height, bottom: tl.bottom, thumb: { x: th.x, w: th.width }, scrollX: v.scrollX, ppb: v.pxPerBeat };
  });

// ---------------------------------------------------------------- scrollbar

test("scrollbar: below the tracks, the thumb shows the visible part of the piece", async () => {
  // 32 bars of notes at 80 px per beat: far longer than the view
  await setup({ clipStart: 0, bars: 32 });
  const b = await hbar();
  assert.equal(b.hidden, false);
  assert.ok(Math.abs(b.y + b.h - b.bottom) < 1.5, `bar at the bottom edge of the timeline (${b.y + b.h} vs ${b.bottom})`);
  assert.ok(b.h >= 10, "visible height");
  assert.ok(b.thumb.w < b.w / 3, `thumb smaller than the bar: ${b.thumb.w} of ${b.w}`);
  assert.ok(Math.abs(b.thumb.x - b.x) < 1, "thumb at the start");
  // the view moves: the thumb follows
  await app.eval(() => T.st.viewport.update((v) => ({ ...v, scrollX: 40 * v.pxPerBeat })));
  await sleep(150);
  const moved = await hbar();
  assert.ok(moved.thumb.x > b.thumb.x + 20, "thumb moved to the right");
  // empty project: no bar
  await app.eval(async () => {
    await T.st.act(T.backend.projectNew());
    await T.sleep(200);
  });
  assert.equal((await hbar()).hidden, true, "no bar without tracks");
});

test("scrollbar: dragging the thumb scrolls through the piece, a click beside it pages", async () => {
  await setup({ clipStart: 0, bars: 32 });
  const b = await hbar();
  const y = b.y + b.h / 2;
  // drag the thumb by 100 px: the view moves proportionally (piece 128 beats + room)
  await drag([b.thumb.x + b.thumb.w / 2, y], [b.thumb.x + b.thumb.w / 2 + 100, y]);
  const a = await hbar();
  assert.ok(Math.abs(a.thumb.x - (b.thumb.x + 100)) < 3, `thumb followed the mouse: ${a.thumb.x - b.thumb.x}`);
  const beats = a.scrollX / a.ppb;
  assert.ok(beats > 10 && beats < 60, `view moved into the piece: beat ${beats}`);
  // dragging far to the left stops at the start
  await drag([a.thumb.x + a.thumb.w / 2, y], [b.x - 200, y]);
  assert.equal((await hbar()).scrollX, 0);
  // click right of the thumb: one view further (90 % of the width)
  const c = await hbar();
  await app.click(c.thumb.x + c.thumb.w + 40, y);
  const paged = await hbar();
  assert.ok(Math.abs(paged.scrollX - 0.9 * c.w) < 2, `paged by most of a view: ${paged.scrollX} (width ${c.w})`);
  // and left of it back
  await app.click(paged.thumb.x - 10, y);
  assert.equal((await hbar()).scrollX, 0);
  // the mouse wheel over the bar scrolls through time (not through the tracks)
  await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: c.x + c.w / 2, y, deltaX: 0, deltaY: 240 });
  await sleep(150);
  const w = await hbar();
  assert.ok(w.scrollX > 100, `wheel scrolled horizontally: ${w.scrollX}`);
  assert.equal(await app.eval(() => T.st.viewport.peek().scrollY), 0, "tracks did not scroll");
});

// ---------------------------------------------------------------- notes dragged out

/** Screen geometry of the piano roll (window pixels). */
async function geo(id = trackId) {
  return app.eval(async (id) => {
    const pr = await import("./pianoroll.js");
    const p = T.st.snapshot.peek().project;
    const i = p.tracks.findIndex((t) => t.id === id);
    const g = pr.geoFor(p.tracks[i]);
    const v = T.st.viewport.peek();
    const c = document.querySelector("kw-timeline canvas").getBoundingClientRect();
    const lanes = {};
    for (let m = 0; m < 128; m++) if (pr.inView(g.view, m)) lanes[m] = pr.laneY(g, m);
    const rowY = c.y + T.st.RULER_H + pr.rowTops(p.tracks)[i] - v.scrollY;
    return { cx: c.x, cy: c.y, cw: c.width, rowY, lanesBottom: rowY + pr.NOTES_TOP + g.lanesH, laneH: g.laneH, lanes, ppb: v.pxPerBeat, scrollX: v.scrollX };
  }, id);
}
const X = (g, beat) => g.cx + beat * g.ppb - g.scrollX;
const Y = (g, pitch) => g.rowY + g.lanes[pitch] + g.laneH / 2;
const notes = () => app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips[0].source.notes.map((n) => `${n.pitch}@${n.startBeats}`).sort(), trackId);
const undoLabel = () => app.eval(() => T.st.snapshot.peek().undoLabel);

/** Press on a point, move to another (stays pressed), report the drag info, then release. */
async function dragOut([x0, y0], [x1, y1]) {
  await mouse("mouseMoved", x0, y0);
  await mouse("mousePressed", x0, y0);
  for (let i = 1; i <= 10; i++) {
    await mouse("mouseMoved", x0 + ((x1 - x0) * i) / 10, y0 + ((y1 - y0) * i) / 10, { buttons: 1 });
    await sleep(16);
  }
  await sleep(120);
  const info = await app.eval(() => document.querySelector("kw-timeline").dataset.dragInfo ?? "");
  await mouse("mouseReleased", x1, y1, { buttons: 0 });
  await sleep(300);
  return info;
}

const TWO = [{ pitch: 60, startBeats: 0, lengthBeats: 1, velocity: 100 }, { pitch: 64, startBeats: 1, lengthBeats: 1, velocity: 100 }];

test("notes dragged below their track are deleted – one undo step brings them back", async () => {
  await setup({ notes: TWO });
  const g = await geo();
  const info = await dragOut([X(g, 5.4), Y(g, 64)], [X(g, 5.4), g.lanesBottom + 30]);
  assert.equal(info, "Loslassen: Note löschen", "the tip says what releasing does");
  assert.deepEqual(await notes(), ["60@0"]);
  assert.equal(await undoLabel(), "Note aus der Spur gezogen – gelöscht");
  assert.equal(await app.eval(() => document.querySelector("kw-timeline").dataset.dragInfo ?? ""), "", "tip gone after release");
  await app.eval(() => T.backend.undo().then((s) => (T.st.snapshot.value = s)));
  await sleep(200);
  assert.deepEqual(await notes(), ["60@0", "64@1"]);
});

test("dragging out and back in moves the notes as usual; above the lanes or onto the track headers deletes", async () => {
  await setup({ notes: TWO });
  let g = await geo();
  // out below and back to a visible lane: moved, not deleted
  await mouse("mouseMoved", X(g, 5.4), Y(g, 64));
  await mouse("mousePressed", X(g, 5.4), Y(g, 64));
  for (const [x, y] of [[X(g, 5.4), g.lanesBottom + 40], [X(g, 5.4), Y(g, 66)]]) {
    await mouse("mouseMoved", x, y, { buttons: 1 });
    await sleep(60);
  }
  await mouse("mouseReleased", X(g, 5.4), Y(g, 66), { buttons: 0 });
  await sleep(300);
  assert.deepEqual(await notes(), ["60@0", "66@1"]);
  // both selected, dragged above the track (into the ruler): both deleted
  await app.eval(async (id) => {
    const pr = await import("./pianoroll.js");
    const c = T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips[0];
    pr.noteSel.value = { trackId: id, clipId: c.id, keys: c.source.notes.map(pr.noteKey) };
  }, trackId);
  g = await geo();
  assert.equal(await dragOut([X(g, 4.4), Y(g, 60)], [X(g, 4.4), g.cy + 10]), "Loslassen: 2 Noten löschen");
  assert.deepEqual(await notes(), []);
  assert.equal(await undoLabel(), "2 Noten aus der Spur gezogen – gelöscht");
  // to the left onto the track headers: deleted
  await setup({ notes: TWO });
  g = await geo();
  await dragOut([X(g, 4.4), Y(g, 60)], [g.cx - 60, Y(g, 60)]);
  assert.deepEqual(await notes(), ["64@1"]);
});

// ---------------------------------------------------------------- clip length

const clipOf = () => app.eval((id) => {
  const c = T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips[0];
  return { len: c.source.lengthBeats, notes: c.source.notes.map((n) => `${n.pitch}@${n.startBeats}+${n.lengthBeats}`) };
}, trackId);
const THREE = [...TWO, { pitch: 67, startBeats: 2.5, lengthBeats: 1, velocity: 100 }];

test("a clip's right edge: longer at once; shorter after a question when notes would go – undo brings them back", async () => {
  await setup({ notes: THREE });
  let g = await geo();
  // the band on top of the row, at the clip's end (beat 4 + 4)
  const band = g.rowY + (await app.eval(async () => (await import("./pianoroll.js")).NOTES_TOP)) / 2;
  await mouse("mouseMoved", X(g, 8) - 1, band);
  await sleep(80);
  assert.equal(await app.eval(() => document.querySelector("kw-timeline canvas").style.cursor), "ew-resize", "the edge shows it can be dragged");

  // longer: two beats, no question
  assert.match(await dragOut([X(g, 8) - 1, band], [X(g, 10), band]), /^Länge /);
  assert.deepEqual(await clipOf(), { len: 6, notes: ["60@0+1", "64@1+1", "67@2.5+1"] });
  assert.equal(await app.eval(() => T.$(".modal")), null);

  // shorter, to beat 2 of the clip: the tip warns, releasing asks
  g = await geo();
  assert.match(await dragOut([X(g, 10) - 1, band], [X(g, 6), band]), /eine Note geht verloren/);
  await app.waitFor(() => T.$(".modal-title")?.textContent === "Clip kürzen?", { what: "question" });
  assert.match(await app.eval(() => T.$(".modal").textContent), /Eine Note liegt hinter dem neuen Ende/);
  // cancel: nothing happens
  await app.clickOn(".modal-actions .btn", { text: "Abbrechen" });
  await sleep(200);
  assert.equal((await clipOf()).len, 6);
  // again, and shorten: the note after the end is gone, the one up to it stays
  await dragOut([X(g, 10) - 1, band], [X(g, 6), band]);
  await app.waitFor(() => T.$(".modal-title")?.textContent === "Clip kürzen?", { what: "question again" });
  await app.clickOn(".modal-actions .btn", { text: "Kürzen" });
  await app.waitFor(() => T.st.snapshot.peek().project.tracks.at(-1).clips[0].source.lengthBeats === 2, { what: "shorter clip" });
  assert.deepEqual(await clipOf(), { len: 2, notes: ["60@0+1", "64@1+1"] });
  assert.equal(await undoLabel(), "Länge von Clip „Noten“ geändert");
  await app.eval(() => T.backend.undo().then((s) => (T.st.snapshot.value = s)));
  await sleep(200);
  assert.deepEqual(await clipOf(), { len: 6, notes: ["60@0+1", "64@1+1", "67@2.5+1"] });
});

test("no errors in the page", () => {
  assert.deepEqual(app.errors, []);
});
