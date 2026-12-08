// Copy and paste in the timeline, the play range in the ruler and incremental beats in the
// browser version: Ctrl+C copies the selected clip, Ctrl+V puts it right after the copy and
// again after that, Ctrl+Shift+V asks how many times (one undo step); a right-click in the
// ruler sets start and stop of the play range, Stop goes back to its start; with
// "Incremental" on, a step in the Rhythm window also goes into the following bars.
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

/** Ctrl (+ Shift) + key as the app sees it – sent inside the page: the test browser's own
 *  copy and paste would reach for the system clipboard and stall. */
const ctrl = (key, shift = false) => app.eval((key, shift) => {
  const e = new KeyboardEvent("keydown", { key: shift ? key.toUpperCase() : key, code: `Key${key.toUpperCase()}`, ctrlKey: true, shiftKey: shift, bubbles: true, cancelable: true });
  document.body.dispatchEvent(e);
  return e.defaultPrevented;
}, key, shift);

async function mouse(type, x, y, { buttons = type === "mouseMoved" ? 0 : 1, button } = {}) {
  await app.send("Input.dispatchMouseEvent", { type, x, y, button: button ?? (type === "mouseMoved" && !buttons ? "none" : "left"), buttons, clickCount: 1 });
}
async function rightClick(x, y) {
  await mouse("mouseMoved", x, y);
  await mouse("mousePressed", x, y, { button: "right", buttons: 2 });
  await mouse("mouseReleased", x, y, { button: "right", buttons: 0 });
  await app.waitFor(() => T.$(".ctx-menu"), { what: "Menü" });
}

/** A new project with one bar of a beat in a new drum track, that clip selected. */
async function beatProject(bars = 1) {
  return app.eval(async (bars) => {
    await T.st.act(T.backend.projectNew());
    await T.backend.transport("stop");
    await T.backend.transport("rewind");
    T.st.viewport.value = { pxPerBeat: 30, scrollX: 0, scrollY: 0 };
    T.st.showPanel("spuren");
    const steps = 16 * bars;
    const every = (from, step) => Array.from({ length: steps / step }, (_, i) => from + i * step);
    const w = await T.backend.rhythmWrite({ steps, rows: { kick: every(0, 4), hho: every(2, 4) } }, 0, null, null, 0, "Techno", "Techno", null);
    T.st.snapshot.value = w.snapshot;
    T.st.selection.value = { trackId: w.trackId, clipId: w.clipId };
    document.activeElement?.blur?.();
    await T.sleep(300);
    return { trackId: w.trackId, clipId: w.clipId };
  }, bars);
}
const clips = (trackId) => app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips.map((c) => ({ start: c.startBeats, length: c.source.lengthBeats, kicks: c.source.notes.filter((n) => n.pitch === 36).length })), trackId);
const undoLabel = () => app.eval(() => T.st.snapshot.peek().undoLabel);

test("Ctrl+C copies the selected clip, Ctrl+V puts it right after – again and again", async () => {
  const { trackId } = await beatProject();
  assert.equal(await ctrl("c"), true, "the app took the key");
  await app.waitFor(() => /kopiert/.test(T.st.message.peek()?.text ?? ""), { what: "Hinweis: kopiert" });
  await ctrl("v");
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips.length === 2, { what: "eingefügt" }, trackId);
  await ctrl("v");
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips.length === 3, { what: "noch einmal" }, trackId);
  assert.deepEqual(await clips(trackId), [{ start: 0, length: 4, kicks: 4 }, { start: 4, length: 4, kicks: 4 }, { start: 8, length: 4, kicks: 4 }]);
  assert.match(await undoLabel(), /eingefügt/);
});

test("Ctrl+Shift+V asks how many times and pastes them one after the other in one undo step", async () => {
  const { trackId } = await beatProject();
  assert.equal(await ctrl("c"), true, "the app took the key");
  await ctrl("v", true);
  await app.waitFor(() => T.$(".modal .paste-times"), { what: "Dialog: wie oft" });
  await app.eval(() => {
    const i = T.$(".modal .paste-times");
    i.value = "4";
    i.dispatchEvent(new Event("input"));
  });
  assert.match(await app.eval(() => T.$(".modal .modal-hint").textContent), /4×/);
  await app.clickOn(".modal .modal-actions .btn.blue");
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips.length === 5, { what: "viermal eingefügt" }, trackId);
  assert.deepEqual((await clips(trackId)).map((c) => c.start), [0, 4, 8, 12, 16]);
  assert.match(await undoLabel(), /4×/);
  await app.eval(() => T.st.act(T.backend.undo()));
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips.length === 1, { what: "ein Schritt zurück" }, trackId);
});

test("play range: a right-click in the ruler sets start and stop, Stop goes back to the start of the range", async () => {
  await beatProject(4);
  const at = (beat) => app.eval((beat) => {
    const r = T.$("kw-timeline canvas").getBoundingClientRect();
    const v = T.st.viewport.peek();
    return { x: r.x + beat * v.pxPerBeat - v.scrollX + 1, y: r.y + T.st.RULER_H / 2 };
  }, beat);
  let p = await at(4);
  await rightClick(p.x, p.y);
  await app.clickOn('.ctx-menu [data-act="bereich-start"]');
  await app.waitFor(() => T.st.snapshot.peek().engine.loopRange?.[0] === 4, { what: "Start bei Takt 2" });
  p = await at(12);
  await rightClick(p.x, p.y);
  await app.clickOn('.ctx-menu [data-act="bereich-stopp"]');
  await app.waitFor(() => JSON.stringify(T.st.snapshot.peek().engine.loopRange) === "[4,12]", { what: "Bereich Takt 2–3" });
  // Stop (Home): back to the start of the range, not of the piece
  await app.eval(() => T.backend.transport("rewind"));
  await app.key("Home", { code: "Home", vk: 36 });
  const secs = await app.waitFor(() => {
    const s = T.st.status.peek().positionSecs;
    return Math.abs(s - (4 * 60) / T.st.snapshot.peek().project.tempoBpm) < 0.01 ? s : null;
  }, { what: "Abspielposition am Bereichsstart" });
  assert.ok(secs > 0);
  // cleared: the whole piece again
  p = await at(6);
  await rightClick(p.x, p.y);
  await app.clickOn('.ctx-menu [data-act="bereich-aufheben"]');
  await app.waitFor(() => T.st.snapshot.peek().engine.loopRange == null, { what: "Bereich aufgehoben" });
});

test("incremental beats: a step in bar 1 also goes into the following bars that were the same there", async () => {
  const { trackId, clipId } = await beatProject(4);
  await app.eval(() => T.st.showPanel("rhythmus"));
  await app.waitFor(() => T.$(".rh-badge")?.textContent === "Clip" && T.$$(".rh-step").length >= 16, { what: "Raster mit dem Clip" });
  if (!(await app.eval(() => T.$(".rh-incr-box").checked))) await app.clickOn(".rh-incr-box");
  await app.waitFor(() => T.$(".rh").classList.contains("rh-incremental"), { what: "inkrementell an" });
  const n0 = await app.eval((t, c) => T.st.snapshot.peek().project.tracks.find((x) => x.id === t).clips.find((x) => x.id === c).source.notes.length, trackId, clipId);
  await app.clickOn('.rh-step[data-row="rim"][data-step="3"]');
  const added = await app.waitFor((t, c, n0) => {
    const notes = T.st.snapshot.peek().project.tracks.find((x) => x.id === t).clips.find((x) => x.id === c).source.notes;
    return notes.length === n0 + 4 ? notes.filter((n) => n.pitch !== 36 && n.pitch !== 46 && n.pitch !== 42).map((n) => n.startBeats).sort((a, b) => a - b) : null;
  }, { what: "Rim in allen vier Takten" }, trackId, clipId, n0);
  assert.deepEqual(added, [0.75, 4.75, 8.75, 12.75]);
  // switched off again: a step stays in its bar
  await app.clickOn(".rh-incr-box");
  await app.waitFor(() => !T.$(".rh").classList.contains("rh-incremental"), { what: "inkrementell aus" });
  await app.clickOn('.rh-step[data-row="rim"][data-step="5"]');
  await app.waitFor((t, c, n0) => T.st.snapshot.peek().project.tracks.find((x) => x.id === t).clips.find((x) => x.id === c).source.notes.length === n0 + 5, { what: "nur ein Rim" }, trackId, clipId, n0);
  await sleep(100);
});

test("incremental beats go on into the copies pasted right after the clip – beyond four bars", async () => {
  const { trackId, clipId } = await beatProject(4);
  assert.equal(await ctrl("c"), true);
  await app.waitFor(() => /kopiert/.test(T.st.message.peek()?.text ?? ""), { what: "kopiert" });
  await ctrl("v");
  await ctrl("v");
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips.length === 3, { what: "zwei Kopien" }, trackId);
  await app.eval((t, c) => (T.st.selection.value = { trackId: t, clipId: c }), trackId, clipId);
  await app.eval(() => T.st.showPanel("rhythmus"));
  await app.waitFor(() => T.$(".rh-badge")?.textContent === "Clip" && T.$$(".rh-step").length >= 16, { what: "Raster mit dem Clip" });
  if (!(await app.eval(() => T.$(".rh-incr-box").checked))) await app.clickOn(".rh-incr-box");
  await app.clickOn('.rh-step[data-row="rim"][data-step="3"]');
  const rims = await app.waitFor((id) => {
    const per = [...T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips]
      .sort((a, b) => a.startBeats - b.startBeats)
      .map((c) => c.source.notes.filter((n) => n.pitch !== 36 && n.pitch !== 46 && n.pitch !== 42).map((n) => n.startBeats));
    return per.every((r) => r.length === 4) ? per : null;
  }, { what: "Rim in allen zwölf Takten" }, trackId);
  assert.deepEqual(rims, [[0.75, 4.75, 8.75, 12.75], [0.75, 4.75, 8.75, 12.75], [0.75, 4.75, 8.75, 12.75]]);
  assert.match(await undoLabel(), /11/);
  await app.eval(() => T.st.act(T.backend.undo()));
  await app.clickOn(".rh-incr-box");
});
