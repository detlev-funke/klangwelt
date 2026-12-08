// Chords as units and the live Harmony window in the browser version: chords added in the
// Harmony window go straight into the track (one undo step each) as note groups (Note.chord);
// the progression shows the selected clip's chords – pick, add after, swap, remove – and follows
// what is moved in the timeline. In the timeline a click selects the whole chord (a second click
// one note), dragging moves it, its edge changes every length, a note moved away in time leaves
// it; the menu groups notes as a chord and dissolves chords.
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

async function mouse(type, x, y, { buttons = type === "mouseMoved" ? 0 : 1, clickCount = 1, button } = {}) {
  await app.send("Input.dispatchMouseEvent", { type, x, y, button: button ?? (type === "mouseMoved" && !buttons ? "none" : "left"), buttons, clickCount });
}
async function click(x, y) {
  await mouse("mouseMoved", x, y);
  await mouse("mousePressed", x, y);
  await mouse("mouseReleased", x, y, { buttons: 0 });
  await sleep(200);
}
async function dblclick(x, y) {
  await mouse("mouseMoved", x, y);
  for (const clickCount of [1, 2]) {
    await mouse("mousePressed", x, y, { clickCount });
    await mouse("mouseReleased", x, y, { buttons: 0, clickCount });
  }
  await sleep(250);
}
async function drag([x0, y0], [x1, y1], steps = 10) {
  await mouse("mouseMoved", x0, y0);
  await mouse("mousePressed", x0, y0);
  for (let i = 1; i <= steps; i++) {
    await mouse("mouseMoved", x0 + ((x1 - x0) * i) / steps, y0 + ((y1 - y0) * i) / steps, { buttons: 1 });
    await sleep(16);
  }
  await mouse("mouseReleased", x1, y1, { buttons: 0 });
  await sleep(300);
}
async function rightClick(x, y) {
  await mouse("mouseMoved", x, y);
  await mouse("mousePressed", x, y, { button: "right", buttons: 2 });
  await mouse("mouseReleased", x, y, { button: "right", buttons: 0 });
  await app.waitFor(() => T.$(".ctx-menu"), { what: "Menü" });
}

/** Polls a condition on the Node side until it gives a truthy value. */
async function until(fn, what, timeout = 10000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    last = await fn();
    if (last) return last;
    await sleep(80);
  }
  throw new Error(`Zeitüberschreitung beim Warten auf ${what} (zuletzt: ${JSON.stringify(last)})`);
}

/** Center of an element (window pixels), scrolled into view. */
const center = (sel, text = null) => app.waitFor((sel, text) => {
  const el = [...document.querySelectorAll(sel)].find((e) => text == null || e.textContent.includes(text));
  if (!el) return null;
  el.scrollIntoView({ block: "center" });
  const r = el.getBoundingClientRect();
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
}, { what: `${sel} ${text ?? ""}` }, sel, text);

/** The chord track's clips: each clip as "pitch@start#chord" sorted by start, pitch. */
const chordTrack = () => app.eval(() => {
  const t = T.st.snapshot.peek().project.tracks.find((x) => x.name === "Akkorde" || x.name === "Chords");
  return t ? { id: t.id, clips: t.clips.map((c) => ({ id: c.id, notes: c.source.notes.map((n) => ({ pitch: n.pitch, start: n.startBeats, len: n.lengthBeats, chord: n.chord ?? 0 })) })) } : null;
});
const units = (clip) => [...new Set(clip.notes.map((n) => n.chord))].map((id) => ({ id, start: Math.min(...clip.notes.filter((n) => n.chord === id).map((n) => n.start)) })).sort((a, b) => a.start - b.start);
const chips = () => app.eval(() => T.$$(".hc-chips .hc-chip:not(.cand)").map((c) => ({ name: c.querySelector("b").textContent, cur: c.classList.contains("cur"), chord: Number(c.dataset.chord ?? 0) })));
const undoLabel = () => app.eval(() => T.st.snapshot.peek().undoLabel);

async function freshProject() {
  await app.eval(async () => {
    await T.st.act(T.backend.projectNew());
    await T.backend.transport("stop");
    await T.backend.transport("rewind");
    T.st.selection.value = null;
    T.st.viewport.value = { pxPerBeat: 50, scrollX: 0, scrollY: 0 };
    T.st.showPanel("harmonie");
    T.st.showPanel("spuren");
    await T.sleep(500);
  });
}

/** Double-clicks the first suggestion (or the one with that name) in the Harmony window. */
async function addSuggestion(name = null) {
  const p = await center(".hc-sugg .hc-pick", name);
  await dblclick(p.x, p.y);
}

/** Screen position of a note of the chord track (window pixels). */
async function notePoint(pitch, start) {
  return app.eval(async (pitch, start) => {
    const pr = await import("./pianoroll.js");
    const p = T.st.snapshot.peek().project;
    const i = p.tracks.findIndex((t) => t.name === "Akkorde" || t.name === "Chords");
    const t = p.tracks[i];
    const g = pr.geoFor(t);
    const c = t.clips[0];
    const r = document.querySelector("kw-timeline canvas").getBoundingClientRect();
    const v = T.st.viewport.peek();
    return { x: r.x + (c.startBeats + start + 0.5) * v.pxPerBeat - v.scrollX, y: r.y + T.st.RULER_H + pr.rowTops(p.tracks)[i] - v.scrollY + pr.laneY(g, pitch) + g.laneH / 2, edgeX: r.x + (c.startBeats + start) * v.pxPerBeat - v.scrollX, ppb: v.pxPerBeat };
  }, pitch, start);
}

// ---------------------------------------------------------------- Harmony window live

test("Harmony window: chords go straight into the track as units, the progression edits that clip live", async () => {
  await freshProject();
  await addSuggestion();
  // the tonic it starts with and the chord added: two units in a new chord track, the clip selected
  let tr = await until(async () => (await chordTrack()) ?? null, "Akkordspur");
  assert.equal(tr.clips.length, 1);
  assert.deepEqual(units(tr.clips[0]).map((u) => [u.id, u.start]), [[1, 0], [2, 4]]);
  assert.ok(tr.clips[0].notes.every((n) => n.chord > 0), "every note belongs to a chord");
  assert.match(await undoLabel(), /^2 Akkorde (einfügen|schreiben)$/);
  assert.deepEqual(await app.eval(() => T.st.selection.peek()), { trackId: tr.id, clipId: tr.clips[0].id });
  await app.waitFor(() => !!T.$(".hc-sketch .hc-strip"), { what: "live: the progression is the clip, as a strip" });
  // two more: appended in the same clip, the newest is the current chord
  await addSuggestion();
  await addSuggestion();
  await until(async () => units((await chordTrack()).clips[0]).length === 4 || null, "vier Akkorde");
  tr = await chordTrack();
  assert.equal(tr.clips.length, 1, "one clip – it grows");
  assert.deepEqual(units(tr.clips[0]).map((u) => u.start), [0, 4, 8, 12]);
  const c = await until(async () => {
    const c = await chips();
    return c.length === 4 && c.every((x) => x.chord > 0) ? c : null;
  }, "Folge = Clip");
  assert.deepEqual(c.map((x) => x.cur), [false, false, false, true]);
  assert.deepEqual(app.errors, []);
});

test("Harmony window: pick a chord, swap it in place, add after it, remove it", async () => {
  // a chord of the progression picked: selected in the timeline, the cursor on it
  let p = await center(".hc-chips .hc-chip[data-chord='2']");
  await click(p.x, p.y);
  assert.deepEqual((await chips()).map((x) => x.cur), [false, true, false, false]);
  const tr = await chordTrack();
  const second = tr.clips[0].notes.filter((n) => n.chord === 2).length;
  assert.equal(await app.eval(async () => (await import("./pianoroll.js")).noteSel.peek()?.keys.length), second, "chord selected in the timeline");
  assert.equal(await app.eval(() => Math.round((T.st.status.peek().positionSecs * T.st.snapshot.peek().project.tempoBpm) / 60)), 4, "cursor on the chord");
  // a suggestion tried (single click) → "↻ instead of …" swaps the picked chord: same place, same number
  const before = (await chips())[1].name;
  const sugg = await app.eval((before) => T.$$(".hc-sugg .hc-pick b").map((b) => b.textContent).find((n) => n !== before), before);
  p = await center(".hc-sugg .hc-pick", sugg);
  await click(p.x, p.y);
  p = await center(".hc-chip.cand .hc-swap");
  await click(p.x, p.y);
  await app.waitFor((sugg) => T.$$(".hc-chips .hc-chip:not(.cand)")[1]?.querySelector("b").textContent === sugg, { what: "getauscht" }, sugg);
  assert.equal(await undoLabel(), `Akkord durch ${sugg} ersetzt`);
  let u = units((await chordTrack()).clips[0]);
  assert.deepEqual(u.map((x) => [x.id, x.start]), [[1, 0], [2, 4], [3, 8], [4, 12]]);
  // "+" on a suggestion with chord 2 picked: in after it – the chords after it move back, in the chord track only
  p = await center(".hc-sugg .hc-plus");
  await click(p.x, p.y);
  await until(async () => units((await chordTrack()).clips[0]).some((x) => x.id === 5) || null, "neuer Akkord");
  u = units((await chordTrack()).clips[0]);
  assert.deepEqual(u.map((x) => [x.id, x.start]), [[1, 0], [2, 4], [5, 8], [3, 12], [4, 16]], "inserted, the rest moved back");
  await app.waitFor(() => T.$(".hc-chip.cur")?.dataset.chord === "5", { what: "neuer Akkord ist aktuell" });
  // remove the current chord: the ones after it close up again
  await app.clickOn(".hc-actions .hc-remove");
  await until(async () => !units((await chordTrack()).clips[0]).some((x) => x.id === 5) || null, "entfernt");
  assert.match(await undoLabel(), /^Akkord .+ entfernen$/);
  assert.deepEqual(units((await chordTrack()).clips[0]).map((x) => [x.id, x.start]), [[1, 0], [2, 4], [3, 8], [4, 12]], "closed up");
  await app.waitFor(() => T.$$(".hc-chips .hc-chip:not(.cand)").length === 4, { what: "Folge ohne ihn" });
  assert.deepEqual(app.errors, []);
});

// ---------------------------------------------------------------- timeline

test("timeline: a click selects the whole chord, a second click one note; dragging moves the chord, the progression follows", async () => {
  await freshProject();
  await addSuggestion();
  await addSuggestion();
  await until(async () => units((await chordTrack()).clips[0]).length === 3 || null, "drei Akkorde");
  await app.eval(() => { T.st.viewport.value = { pxPerBeat: 50, scrollX: 0, scrollY: 0 }; });
  await sleep(300);
  let tr = await chordTrack();
  const first = tr.clips[0].notes.filter((n) => n.chord === 1).sort((a, b) => a.pitch - b.pitch);
  const sel = () => app.eval(async () => (await import("./pianoroll.js")).noteSel.peek()?.keys.slice().sort() ?? []);
  const top = first.at(-1);
  let p = await notePoint(top.pitch, top.start);
  await click(p.x, p.y);
  assert.equal((await sel()).length, first.length, "whole chord selected");
  await click(p.x, p.y);
  assert.deepEqual(await sel(), [`${top.pitch}@${top.start}`], "second click: just this note");
  await app.eval(async () => { (await import("./pianoroll.js")).noteSel.value = null; });
  // drag the first chord behind the last one (+12 beats): it moves as a whole, the progression reorders
  const names = (await chips()).map((x) => x.name);
  p = await notePoint(top.pitch, top.start);
  await drag([p.x, p.y], [p.x + 12 * p.ppb, p.y]);
  tr = await chordTrack();
  assert.deepEqual(units(tr.clips[0]).map((u) => [u.id, u.start]), [[2, 4], [3, 8], [1, 12]]);
  assert.equal(tr.clips[0].notes.filter((n) => n.chord === 1).length, first.length, "the chord kept all its notes");
  await app.waitFor((want) => JSON.stringify(T.$$(".hc-chips .hc-chip:not(.cand) b").map((b) => b.textContent)) === want, { what: "Folge neu geordnet" }, JSON.stringify([names[1], names[2], names[0]]));
  // its right edge: every note of the chord longer by the same amount
  p = await notePoint(top.pitch, 12);
  await app.eval(async () => { (await import("./pianoroll.js")).noteSel.value = null; });
  await click(p.x, p.y); // the whole chord
  const lens = (await chordTrack()).clips[0].notes.filter((n) => n.chord === 1).map((n) => n.len);
  const edge = p.edgeX + lens[0] * p.ppb - 2;
  await drag([edge, p.y], [edge + p.ppb, p.y]);
  const longer = (await chordTrack()).clips[0].notes.filter((n) => n.chord === 1).map((n) => n.len);
  assert.ok(longer.every((l, i) => Math.abs(l - lens[i] - 1) < 0.3), `${lens} → ${longer}`);
  assert.deepEqual(app.errors, []);
});

test("timeline: a note moved away in time leaves its chord; the menu groups notes as a chord and dissolves it", async () => {
  let tr = await chordTrack();
  const unit2 = tr.clips[0].notes.filter((n) => n.chord === 2).sort((a, b) => a.pitch - b.pitch);
  const top = unit2.at(-1);
  let p = await notePoint(top.pitch, top.start);
  await click(p.x, p.y); // whole chord
  await click(p.x, p.y); // just the note
  await drag([p.x, p.y], [p.x + 2 * p.ppb, p.y]);
  tr = await chordTrack();
  const moved = tr.clips[0].notes.find((n) => n.pitch === top.pitch && Math.abs(n.start - (top.start + 2)) < 1e-6);
  assert.ok(moved && moved.chord === 0, `left the chord: ${JSON.stringify(moved)}`);
  assert.equal(tr.clips[0].notes.filter((n) => n.chord === 2).length, unit2.length - 1);
  // the moved note and the chord's lowest note selected → "Group as chord"
  const low = unit2[0];
  await app.eval(async (keys) => {
    const pr = await import("./pianoroll.js");
    const sel = T.st.selection.peek();
    pr.noteSel.value = { trackId: sel.trackId, clipId: sel.clipId, keys };
  }, [`${moved.pitch}@${moved.start}`, `${low.pitch}@${low.start}`]);
  p = await notePoint(moved.pitch, moved.start);
  await rightClick(p.x, p.y);
  assert.ok(await app.eval(() => !!T.$(".ctx-menu [data-act=akkord-gruppieren]")));
  await app.clickOn(".ctx-menu [data-act=akkord-gruppieren]");
  assert.equal(await undoLabel(), "Als Akkord gruppieren");
  tr = await chordTrack();
  const id = tr.clips[0].notes.find((n) => n.pitch === moved.pitch && n.start === moved.start).chord;
  assert.ok(id > 3);
  assert.equal(tr.clips[0].notes.find((n) => n.pitch === low.pitch && n.start === low.start).chord, id);
  // dissolve it again
  await rightClick(p.x, p.y);
  await app.clickOn(".ctx-menu [data-act=akkord-aufloesen]");
  assert.equal(await undoLabel(), "Akkord auflösen");
  assert.ok(!(await chordTrack()).clips[0].notes.some((n) => n.chord === id));
  assert.deepEqual(app.errors, []);
});

test("Harmony window: a clip without chord units – “Group chords” makes its simultaneous notes chords and binds it", async () => {
  await freshProject();
  const id = await app.eval(async () => {
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Klavier", kind: "instrument" } });
    const t = T.st.snapshot.peek().project.tracks.at(-1);
    const notes = [[0, [48, 52, 55]], [4, [53, 57, 60]], [8, [55, 59, 62]], [12, [72]]].flatMap(([s, ps]) => ps.map((pitch) => ({ pitch, startBeats: s, lengthBeats: 3.9, velocity: 90 })));
    await T.st.run({ type: "addClip", trackId: t.id, clip: { id: 0, name: "Begleitung", startBeats: 0, source: { type: "notes", lengthBeats: 16, notes } } });
    const c = T.st.snapshot.peek().project.tracks.at(-1).clips[0];
    T.st.selection.value = { trackId: t.id, clipId: c.id };
    await T.sleep(500);
    return t.id;
  });
  await app.clickOn(".hc-actions .hc-group-clip");
  assert.equal(await undoLabel(), "Akkorde gruppieren");
  const notes = await app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips[0].source.notes.map((n) => n.chord ?? 0), id);
  assert.deepEqual([...new Set(notes)].sort(), [0, 1, 2, 3], "three chords, the single note stays alone");
  await app.waitFor(() => JSON.stringify(T.$$(".hc-chips .hc-chip:not(.cand) b").map((b) => b.textContent)) === JSON.stringify(["C", "F", "G"]), { what: "Folge C F G live" });
  assert.deepEqual(app.errors, []);
});

test("Harmony window: Ctrl+Z right after adding a chord – the progression follows the undo", async () => {
  await freshProject();
  await addSuggestion();
  await addSuggestion();
  await until(async () => (await chips()).filter((x) => x.chord > 0).length === 3 || null, "drei Akkorde");
  await app.eval(async () => T.st.act(T.backend.undo()));
  await until(async () => {
    const c = await chips();
    return c.length === 2 && c.every((x) => x.chord > 0) && c.some((x) => x.cur) ? c : null;
  }, "Folge ohne den zurückgenommenen Akkord", 6000);
  assert.deepEqual(app.errors, []);
});

// ---------------------------------------------------------------- the progression as a strip

/** Rectangles of the strip's chords (window pixels), in order, with their chord numbers. */
const stripChips = () => app.eval(() => T.$$(".hc-strip .hc-unit").map((c) => {
  c.scrollIntoView({ block: "nearest" });
  const r = c.getBoundingClientRect();
  return { chord: Number(c.dataset.chord), x: r.x, y: r.y + r.height / 2, w: r.width, right: r.right };
}));

test("Harmony window: the progression is a strip – a chord's edge makes it longer, dragging moves it, Delete takes it out; the chords after it follow", async () => {
  await freshProject();
  await addSuggestion();
  await addSuggestion();
  await until(async () => units((await chordTrack()).clips[0]).length === 3 || null, "drei Akkorde");
  let s = await until(async () => {
    const s = await stripChips();
    return s.length === 3 ? s : null;
  }, "Streifen mit drei Akkorden");
  // as wide as long: three bars, three equal chords
  assert.ok(Math.abs(s[0].w - s[2].w) < 2, JSON.stringify(s));
  // the right edge of the first chord one bar further: two bars long, the others move back – only in this clip
  await drag([s[0].right - 3, s[0].y], [s[0].right - 3 + s[0].w + 4, s[0].y]);
  await until(async () => JSON.stringify(units((await chordTrack()).clips[0]).map((u) => [u.id, u.start])) === "[[1,0],[2,8],[3,12]]" || null, "länger, der Rest rückt nach");
  assert.match(await undoLabel(), /^Akkord .+: 2 Takte$/);
  s = await until(async () => {
    const s = await stripChips();
    return s.length === 3 && s[0].w > 1.6 * s[1].w ? s : null;
  }, "breiter im Streifen");
  // the last chord dragged in front of the first: the order changes, each keeps its length
  await drag([s[2].x + s[2].w / 3, s[2].y], [s[0].x + 4, s[0].y]);
  await until(async () => JSON.stringify(units((await chordTrack()).clips[0]).map((u) => [u.id, u.start])) === "[[3,0],[1,4],[2,12]]" || null, "umgeordnet");
  assert.match(await undoLabel(), /^Akkord .+ verschieben$/);
  await app.waitFor(() => T.$(".hc-strip .hc-chip.cur")?.dataset.chord === "3", { what: "der gezogene Akkord ist der aktuelle" });
  // the length buttons: chord 1 back to one bar
  let p = await center(".hc-strip .hc-chip[data-chord='1']");
  await click(p.x, p.y);
  await app.waitFor(() => T.$(".hc-strip .hc-chip.cur")?.dataset.chord === "1" && T.$(".hc-len .seg-btn.on")?.dataset.beats === "8", { what: "Länge 2 Takte angezeigt" });
  await app.clickOn(".hc-len .seg-btn[data-beats='4']");
  await until(async () => JSON.stringify(units((await chordTrack()).clips[0]).map((u) => [u.id, u.start])) === "[[3,0],[1,4],[2,8]]" || null, "wieder ein Takt");
  // Delete on a picked chord: out of the track, the ones after it close up
  p = await center(".hc-strip .hc-chip[data-chord='3']");
  await click(p.x, p.y);
  await app.key("Delete", { code: "Delete", vk: 46 });
  await until(async () => JSON.stringify(units((await chordTrack()).clips[0]).map((u) => [u.id, u.start])) === "[[1,0],[2,4]]" || null, "entfernt, aufgerückt");
  // one undo step each
  await app.eval(async () => T.st.act(T.backend.undo()));
  await until(async () => units((await chordTrack()).clips[0]).length === 3 || null, "zurück");
  assert.deepEqual(app.errors, []);
});
