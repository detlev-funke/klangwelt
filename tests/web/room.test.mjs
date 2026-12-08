// The Room window in the browser (ui/src/components/room.ts): switching room sound on seats
// the tracks like an orchestra and their pan comes from their places; dragging a player, the
// head and the knob that turns it – one undo step per drag; Shift+drag lifts a player; a click
// mutes a player and selects its track; the score on the desk (podium view) selects a track;
// a player dragged onto the bar leaves the room and a click brings it back; switching off
// gives the tracks their own pan again. How a place sounds: Rust (klang_core::stage,
// klang-app room_tests) – the same core runs here as WebAssembly.
import { before, after } from "node:test";
import assert from "node:assert/strict";
import { startWeb, makeTest, sleep } from "./harness.mjs";

let app;
const test = makeTest(() => app);
before(async () => {
  app = await startWeb();
  // room enough for the hall below the tracks
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
});
after(async () => {
  await app?.close();
});

const SHIFT = 8;
const project = () => app.eval(() => T.st.snapshot.peek().project);
const undoLabel = () => app.eval(() => T.st.snapshot.peek().undoLabel);
const trackId = (name) => app.eval((n) => T.st.snapshot.peek().project.tracks.find((t) => t.name === n).id, name);
const placeOf = (id) => app.eval((i) => T.st.snapshot.peek().project.tracks.find((t) => t.id === i).place ?? null, id);
const mixOf = (id) => app.eval((i) => (T.st.snapshot.peek().stageMix ?? []).find((s) => s.trackId === i) ?? null, id);
const undo = () => app.eval(() => T.st.act(T.backend.undo()));
/** Where the room drew an object, in window coordinates (after the next frame). */
async function target(key) {
  await app.eval(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const p = await app.eval(async (k) => (await import("./components/room.js")).roomTarget(k), key);
  assert.ok(p, `${key} drawn`);
  return p;
}
async function mouse(type, x, y, { mods = 0, buttons = type === "mousePressed" ? 1 : 0 } = {}) {
  await app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: 1, modifiers: mods });
}
async function click(p) {
  await mouse("mouseMoved", p.x, p.y);
  await mouse("mousePressed", p.x, p.y);
  await mouse("mouseReleased", p.x, p.y);
  await sleep(150);
}
/** Moves the pressed mouse in steps from `from` to `to`. */
async function moveTo(from, to, { mods = 0, steps = 10 } = {}) {
  for (let i = 1; i <= steps; i++) {
    await mouse("mouseMoved", from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps, { mods, buttons: 1 });
    await sleep(25);
  }
}
/** Presses at `from`, moves in steps to `to` and lets go. */
async function drag(from, to, { mods = 0, steps = 10 } = {}) {
  await mouse("mouseMoved", from.x, from.y, { mods });
  await mouse("mousePressed", from.x, from.y, { mods });
  await moveTo(from, to, { mods, steps });
  await mouse("mouseReleased", to.x, to.y, { mods });
  await sleep(250);
}
const center = (sel) =>
  app.eval((s) => {
    const el = document.querySelector(s);
    if (!el || el.hidden) return null;
    const b = el.getBoundingClientRect();
    return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
  }, sel);

test("the Room window: room sound on seats every track, their pan comes from the places – one undo step", async () => {
  await app.eval(async () => {
    for (const name of ["Geige", "Flöte", "Pauke"]) await T.st.run({ type: "addTrack", track: { id: 0, name, kind: "instrument" } });
    T.st.showPanel("raum");
  });
  await app.waitFor(() => T.st.visiblePanels.peek().has("raum") && T.$("kw-panel[tab=raum] canvas.room-canvas")?.clientWidth > 100, { what: "room window" });
  assert.ok(await center("kw-panel[tab=raum] .room-off"), "the invitation to switch on is shown");
  assert.equal((await project()).stage ?? null, null, "no room yet");

  await click(await center("kw-panel[tab=raum] .room-switch"));
  await app.waitFor(() => T.st.snapshot.peek().project.stage?.on && T.st.snapshot.peek().project.tracks.every((t) => t.place), { what: "seated" });
  assert.equal(await undoLabel(), "Raumklang an");
  assert.equal(await center("kw-panel[tab=raum] .room-off"), null, "invitation gone");
  const [geige, floete, pauke] = [await trackId("Geige"), await trackId("Flöte"), await trackId("Pauke")];
  const [a, b, c] = [await placeOf(geige), await placeOf(floete), await placeOf(pauke)];
  assert.ok(a.x < b.x && b.x < c.x, `left to right in track order: ${a.x}, ${b.x}, ${c.x}`);
  assert.ok(a.z > 0 && b.z > 0 && c.z > 0, "in front of the podium");
  const [ma, mc] = [await mixOf(geige), await mixOf(pauke)];
  assert.ok(ma.pan < 0 && mc.pan > 0, `pan from the places: ${ma.pan}, ${mc.pan}`);
  assert.ok(ma.itdSecs < 0 && mc.itdSecs > 0, "the far ear hears later");
  // the track headers show the room's pan and don't let it be set there
  const pans = await app.eval(() => T.$$(".track-row .knob.pan input").map((i) => i.disabled));
  assert.deepEqual(pans, [true, true, true]);

  // one undo step takes it all back
  await undo();
  await app.waitFor(() => !T.st.snapshot.peek().project.stage && T.st.snapshot.peek().project.tracks.every((t) => !t.place), { what: "undone" });
  await click(await center("kw-panel[tab=raum] .room-switch"));
  await app.waitFor(() => T.st.snapshot.peek().project.stage?.on && T.st.snapshot.peek().project.tracks.every((t) => t.place), { what: "seated again" });
});

test("dragging a player moves it, the mix follows – the whole drag is one undo step", async () => {
  await click(await center("kw-panel[tab=raum] [data-cam=hall]"));
  const id = await trackId("Geige");
  const before = await placeOf(id);
  const pan0 = (await mixOf(id)).pan;
  const from = await target(`t:${id}`);
  await drag(from, { x: from.x + 140, y: from.y });
  await app.waitFor((i, x) => T.st.snapshot.peek().project.tracks.find((t) => t.id === i).place.x > x + 1, { what: "moved right" }, id, before.x);
  assert.equal(await undoLabel(), "Im Raum verschieben");
  const after = await placeOf(id);
  assert.ok(Math.abs(after.y - before.y) < 1e-9, "same height");
  assert.ok((await mixOf(id)).pan > pan0 + 0.1, "further right in the stereo field");
  await undo();
  assert.deepEqual(await placeOf(id), before, "one step back: where it was");
});

test("Shift+drag lifts a player; a click mutes it and selects its track, another click unmutes", async () => {
  const id = await trackId("Flöte");
  const before = await placeOf(id);
  const from = await target(`t:${id}`);
  await drag(from, { x: from.x, y: from.y - 25 }, { mods: SHIFT });
  await app.waitFor((i, y) => T.st.snapshot.peek().project.tracks.find((t) => t.id === i).place.y > y + 0.2, { what: "higher" }, id, before.y);
  const lifted = await placeOf(id);
  assert.ok(Math.abs(lifted.x - before.x) < 1e-9 && Math.abs(lifted.z - before.z) < 1e-9, "only the height changed");

  await click(await target(`t:${id}`));
  await app.waitFor((i) => T.st.snapshot.peek().project.tracks.find((t) => t.id === i).mute && T.st.selection.peek()?.trackId === i, { what: "muted and selected" }, id);
  assert.match(await app.eval(() => T.$("kw-panel[tab=raum] .room-info").textContent), /Flöte/);
  assert.equal(await app.eval(() => T.$("kw-panel[tab=raum] .room-edit").disabled), false, "Edit is ready");
  await click(await target(`t:${id}`));
  await app.waitFor((i) => !T.st.snapshot.peek().project.tracks.find((t) => t.id === i).mute, { what: "unmuted" }, id);
});

test("the listener: dragging the head moves it, the knob in front turns it – one step each", async () => {
  const before = (await project()).stage;
  const head = await target("listener");
  await drag(head, { x: head.x - 90, y: head.y + 40 });
  await app.waitFor((x) => T.st.snapshot.peek().project.stage.listener.x < x - 0.5, { what: "head moved" }, before.listener.x);
  assert.equal(await undoLabel(), "Hörer verschieben");
  const moved = (await project()).stage;
  assert.equal(moved.on, true);
  assert.equal(moved.yaw, before.yaw);

  const knob = await target("yaw");
  await drag(knob, { x: knob.x + 160, y: knob.y + 30 });
  await app.waitFor(() => T.st.snapshot.peek().project.stage.yaw > 15, { what: "turned to the right" });
  assert.equal(await undoLabel(), "Hörer drehen");
  assert.deepEqual((await project()).stage.listener, moved.listener, "turning doesn't move it");
  // the mix follows the head: turned to the right, the violin (on the left) is further left still
  await undo();
  await undo();
  assert.deepEqual((await project()).stage, before, "two steps back: as before");
});

test("from the podium the score lies on the desk: a click on a row selects its track", async () => {
  await click(await center("kw-panel[tab=raum] [data-cam=conductor]"));
  assert.equal(await app.eval(() => T.$("kw-panel[tab=raum] [data-cam=conductor]").classList.contains("on")), true);
  const id = await trackId("Pauke");
  assert.equal(await app.eval(async () => (await import("./components/room.js")).roomTarget("listener")), null, "the head is where we look from");
  await click(await target(`row:${id}`));
  await app.waitFor((i) => T.st.selection.peek()?.trackId === i, { what: "Pauke selected" }, id);
  await click(await center("kw-panel[tab=raum] [data-cam=hall]"));
});

test("a player dragged onto the bar leaves the room; a click on its chip seats it again", async () => {
  const id = await trackId("Pauke");
  const from = await target(`t:${id}`);
  const tray = () => center("kw-panel[tab=raum] .room-tray");
  // the bar appears once the drag has begun – then onto it
  await mouse("mouseMoved", from.x, from.y);
  await mouse("mousePressed", from.x, from.y);
  const started = { x: from.x + 12, y: from.y + 12 };
  await moveTo(from, started, { steps: 3 });
  const bar = await tray();
  assert.ok(bar, "the bar is there while dragging");
  assert.match(await app.eval(() => T.$("kw-panel[tab=raum] .room-tray").textContent), /Hier ablegen/);
  await moveTo(started, bar);
  assert.equal(await app.eval(() => T.$("kw-panel[tab=raum] .room-tray").classList.contains("drop")), true, "marked as the target");
  await mouse("mouseReleased", bar.x, bar.y);
  await sleep(250);
  await app.waitFor((i) => !T.st.snapshot.peek().project.tracks.find((t) => t.id === i).place, { what: "out of the room" }, id);
  assert.equal(await mixOf(id), null, "no mix from a place");
  assert.equal(await app.eval((i) => T.$(`.track-row[data-track-id="${i}"] .knob.pan input`).disabled, id), false, "its own pan again");
  const chip = await center(`kw-panel[tab=raum] .room-chip[data-track-id="${id}"]`);
  assert.ok(chip, "waits in the bar");
  await click(chip);
  await app.waitFor((i) => !!T.st.snapshot.peek().project.tracks.find((t) => t.id === i).place, { what: "seated again" }, id);
  assert.equal(await undoLabel(), "In den Raum setzen");
  assert.equal(await center("kw-panel[tab=raum] .room-tray"), null, "the bar is gone again");
});

test("room sound off: the tracks' own pan again, the places stay", async () => {
  const places = (await project()).tracks.map((t) => t.place);
  await click(await center("kw-panel[tab=raum] .room-switch"));
  await app.waitFor(() => T.st.snapshot.peek().project.stage.on === false, { what: "off" });
  assert.equal(await undoLabel(), "Raumklang aus");
  assert.deepEqual((await project()).tracks.map((t) => t.place), places);
  assert.equal(await app.eval(() => (T.st.snapshot.peek().stageMix ?? []).length), 0);
  assert.deepEqual(await app.eval(() => T.$$(".track-row .knob.pan input").map((i) => i.disabled)), [false, false, false]);
  assert.ok(await center("kw-panel[tab=raum] .room-off"), "the hint is back");
  assert.equal(await app.eval(() => T.$("kw-panel[tab=raum] .room-switch").getAttribute("aria-checked")), "false");
});

test("the mouse wheel zooms the room while it is shown", async () => {
  await app.eval(() => T.st.showPanel("raum"));
  await app.waitFor(() => T.st.visiblePanels.peek().has("raum") && T.$("kw-panel[tab=raum] canvas.room-canvas")?.clientWidth > 100, { what: "room window" });
  const dist = () => app.eval(() => JSON.parse(localStorage.getItem("klangwelt.room.camera") ?? "null")?.cam?.dist ?? null);
  const before = await dist();
  const c = await center("kw-panel[tab=raum] canvas.room-canvas");
  for (let i = 0; i < 3; i++) {
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: c.x, y: c.y, deltaX: 0, deltaY: -200 });
    await sleep(50);
  }
  await app.waitFor((b) => {
    const d = JSON.parse(localStorage.getItem("klangwelt.room.camera") ?? "null")?.cam?.dist;
    return d != null && (b == null || d < b);
  }, { what: "closer after the wheel" }, before);
});
