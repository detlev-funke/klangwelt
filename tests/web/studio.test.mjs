// The Harmony Studio in the browser version: a view of the whole window for melody and
// harmony. Hovering over the harmony line suggests chords, a click there opens the circle of
// fifths; the first click picks a chord, the second sets where it ends. Chords are moved,
// stretched, swapped by double-click and removed with Delete – each one undo step, the
// melody stays. Below them instruments play the chords together (chord layers): each its part,
// octave and coloratura, their notes following every change of the chords in the same step.
import { before, after } from "node:test";
import assert from "node:assert/strict";
import { startWeb, makeTest, sleep } from "./harness.mjs";

let app;
const test = makeTest(() => app);
before(async () => {
  app = await startWeb();
});
after(async () => {
  await app?.eval(() => T.$(".st-back")?.click()).catch(() => {});
  await app?.close();
});

async function mouse(type, x, y, { buttons = type === "mouseMoved" ? 0 : 1 } = {}) {
  await app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: 1 });
}
async function click(x, y) {
  await mouse("mouseMoved", x, y);
  await mouse("mousePressed", x, y);
  await mouse("mouseReleased", x, y, { buttons: 0 });
  await sleep(150);
}
async function drag(from, to) {
  await mouse("mouseMoved", from.x, from.y);
  await mouse("mousePressed", from.x, from.y);
  for (let i = 1; i <= 6; i++) await mouse("mouseMoved", from.x + ((to.x - from.x) * i) / 6, from.y, { buttons: 1 });
  await mouse("mouseReleased", to.x, to.y, { buttons: 0 });
  await sleep(200);
}
const key = (k) => app.eval((k) => document.body.dispatchEvent(new KeyboardEvent("keydown", { key: k, code: k, bubbles: true, cancelable: true })), k);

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

/** "Alle meine Entchen" in C major, one bar = four beats. */
const ENTCHEN = [
  [60, 0.5], [62, 0.5], [64, 0.5], [65, 0.5], [67, 1], [67, 1],
  [69, 0.5], [69, 0.5], [69, 0.5], [69, 0.5], [67, 2],
  [69, 0.5], [69, 0.5], [69, 0.5], [69, 0.5], [67, 2],
  [65, 0.5], [65, 0.5], [65, 0.5], [65, 0.5], [64, 1], [64, 1],
  [62, 0.5], [62, 0.5], [62, 0.5], [62, 0.5], [60, 2],
];

/** A new project with the melody, the studio open. */
async function melodyInStudio() {
  await app.eval(async (line) => {
    await T.st.act(T.backend.projectNew());
    await T.backend.transport("stop");
    await T.backend.transport("rewind");
    T.st.selection.value = null;
    let at = 0;
    const notes = line.map(([pitch, len]) => {
      const n = { pitch, startBeats: at, lengthBeats: len, velocity: 96 };
      at += len;
      return n;
    });
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Melodie", kind: "instrument", clips: [{ id: 0, name: "Entchen", startBeats: 0, source: { type: "notes", lengthBeats: 20, notes } }] } });
    if (!T.$("kw-studio") || T.$("kw-studio").hidden) T.$(".studio-btn").click();
    await T.sleep(400);
  }, ENTCHEN);
  await app.waitFor(() => T.$$("kw-studio .st-melody .st-note").length === 27, { what: "Melodie im Studio" });
}

/** Window point of `beat` in the harmony line (or another lane of the studio). */
const at = (beat, lane = ".st-chords") => app.eval((beat, lane) => {
  const marks = T.$$("kw-studio .st-mark");
  const x0 = marks[0].getBoundingClientRect().left;
  const ppb = (marks[1].getBoundingClientRect().left - x0) / 4;
  const r = T.$(`kw-studio ${lane}`).getBoundingClientRect();
  return { x: x0 + beat * ppb, y: r.top + r.height / 2 };
}, beat, lane);

const chordTrack = () => app.eval(() => T.st.snapshot.peek().project.tracks.find((x) => x.name === "Akkorde" || x.name === "Chords"));
/** The chords of the chord track: [start, end] in beats, by time (ends on the sixteenth). */
const chords = () => app.eval(() => {
  const t = T.st.snapshot.peek().project.tracks.find((x) => x.name === "Akkorde" || x.name === "Chords");
  if (!t) return [];
  const out = [];
  for (const c of t.clips) {
    const units = new Map();
    for (const n of c.source.notes) {
      const u = units.get(n.chord) ?? [Infinity, 0];
      units.set(n.chord, [Math.min(u[0], n.startBeats), Math.max(u[1], n.startBeats + n.lengthBeats)]);
    }
    for (const [s, e] of units.values()) out.push([c.startBeats + s, c.startBeats + Math.ceil(e * 4 - 0.2) / 4]);
  }
  return out.sort((a, b) => a[0] - b[0]);
});
const names = () => app.eval(() => T.$$("kw-studio .st-chord .st-chord-name").map((b) => b.textContent));
const undoLabel = () => app.eval(() => T.st.snapshot.peek().undoLabel);
const melody = () => app.eval(() => T.st.snapshot.peek().project.tracks.find((x) => x.name === "Melodie").clips[0].source.notes.map((n) => [n.pitch, n.startBeats]));
const undo = () => app.eval(async () => {
  await T.st.act(T.backend.undo());
  await T.sleep(250);
});

test("Harmony Studio: chords under the melody with two clicks, moved, stretched, swapped and removed", async () => {
  await melodyInStudio();
  assert.ok(await app.eval(() => document.body.classList.contains("studio-open") && getComputedStyle(T.$("#dock")).visibility === "hidden"), "the studio covers the windows");
  const tune = await melody();

  // hovering suggests chords for the spot; a click opens the whole circle of fifths
  const p0 = await at(0.5);
  await mouse("mouseMoved", p0.x - 20, p0.y);
  await mouse("mouseMoved", p0.x, p0.y);
  const sugg = await app.waitFor(() => {
    const pop = T.$("kw-studio .st-pop");
    return pop && !pop.hidden && T.$$("kw-studio .st-pop .st-sug").length >= 4 ? T.$$("kw-studio .st-pop .st-sug b").map((b) => b.textContent) : null;
  }, { what: "Vorschläge beim Überfahren" });
  assert.ok(sugg.includes("C"), `C carries the start of the melody: ${sugg}`);
  assert.equal(await app.eval(() => T.$("kw-studio .st-pop .st-circle")), null, "hovering: no circle yet");
  await click(p0.x, p0.y);
  await app.waitFor(() => T.$$("kw-studio .st-pop .st-circle .st-cell").length >= 24, { what: "Quintenzirkel" });

  // the first click picks C, the second click sets the end: one bar
  await app.eval(() => [...T.$$("kw-studio .st-pop .st-sug")].find((b) => b.querySelector("b").textContent === "C").click());
  await app.waitFor(() => T.$("kw-studio .st-ghost.sizing"), { what: "Akkord wartet auf sein Ende" });
  const e1 = await at(3.6);
  await click(e1.x, e1.y);
  await until(async () => (await chords()).length === 1, "erster Akkord");
  assert.deepEqual(await chords(), [[0, 4]]);
  assert.ok(await chordTrack(), "the chord track was made");

  // the next one joins right on: a click just after the first chord starts there
  const p1 = await at(4.4);
  await click(p1.x, p1.y);
  await app.waitFor(() => T.$$("kw-studio .st-pop .st-sug").length > 0, { what: "Vorschläge" });
  await app.eval(() => {
    const chips = [...T.$$("kw-studio .st-pop .st-sug")];
    (chips.find((b) => b.querySelector("b").textContent === "G") ?? chips[0]).click();
  });
  const e2 = await at(7.5);
  await click(e2.x, e2.y);
  await until(async () => (await chords()).length === 2, "zweiter Akkord");
  assert.deepEqual(await chords(), [[0, 4], [4, 8]]);
  await app.waitFor(() => T.$$("kw-studio .st-chord").length === 2 && !T.$$("kw-studio .st-chord-name").some((b) => b.textContent === "…"), { what: "Akkordnamen" });

  // dragging the second chord a bar later: its old place stays empty
  const mid = await at(5.5);
  const to = await at(9.5);
  await drag(mid, to);
  await until(async () => JSON.stringify(await chords()) === JSON.stringify([[0, 4], [8, 12]]), "verschoben");
  assert.match(await undoLabel(), /verschoben/);

  // the right edge of the first one: longer, up to beat 6
  const edge = await app.eval(() => {
    const r = T.$("kw-studio .st-chord").getBoundingClientRect();
    return { x: r.right - 3, y: r.top + r.height / 2 };
  });
  const six = await at(5.6);
  await drag(edge, six);
  await until(async () => JSON.stringify(await chords()) === JSON.stringify([[0, 6], [8, 12]]), "verlängert");

  // a double-click picks another chord for the place – same place and length
  const first = await at(2);
  await click(first.x, first.y);
  await click(first.x, first.y);
  await app.waitFor(() => !T.$("kw-studio .st-pop").hidden && T.$("kw-studio .st-pop .st-circle"), { what: "Anderer Akkord hier" });
  const before = (await names())[0];
  await app.eval((before) => [...T.$$("kw-studio .st-pop .st-sug")].find((b) => b.querySelector("b").textContent !== before).click(), before);
  await until(async () => (await names())[0] !== before, "getauschter Akkord");
  assert.deepEqual(await chords(), [[0, 6], [8, 12]]);

  // Delete takes the picked chord out; undo brings it back
  await click(first.x, first.y);
  await key("Delete");
  await until(async () => (await chords()).length === 1, "entfernt");
  assert.deepEqual(await chords(), [[8, 12]]);
  await undo();
  assert.deepEqual(await chords(), [[0, 6], [8, 12]]);
  assert.deepEqual(await melody(), tune, "the melody stays as it was");
});

/** The chord layers: role, octave, ornament and their notes' pitches by time. */
const layers = () => app.eval(() => T.st.snapshot.peek().project.tracks.filter((t) => t.layer).map((t) => ({
  id: t.id,
  name: t.name,
  layer: t.layer,
  mute: t.mute,
  kind: t.instrument?.kind,
  pitches: t.clips.flatMap((c) => c.source.notes.map((n) => [c.startBeats + n.startBeats, n.pitch])).sort((a, b) => a[0] - b[0] || a[1] - b[1]).map((x) => x[1]),
})));
/** The lowest note of every chord, by time. */
const basses = () => app.eval(() => {
  const t = T.st.snapshot.peek().project.tracks.find((x) => x.name === "Akkorde" || x.name === "Chords");
  const units = new Map();
  for (const c of t.clips) for (const n of c.source.notes) {
    const k = `${c.id}|${n.chord}`;
    const u = units.get(k) ?? { at: c.startBeats + n.startBeats, low: 127 };
    u.low = Math.min(u.low, n.pitch);
    units.set(k, u);
  }
  return [...units.values()].sort((a, b) => a.at - b.at).map((u) => u.low);
});

test("Instruments for the harmony: a bass and a harp play the chords, follow them and get coloraturas", async () => {
  await melodyInStudio();
  await app.clickOn("kw-studio .st-generate");
  await until(async () => (await chords()).length >= 4, "erzeugte Harmonie");
  await app.waitFor(() => T.$$("kw-studio .st-add").length === 6 && !T.$("kw-studio .st-add").disabled, { what: "Instrumente hinzufügen" });

  // + Bass: the lowest note of every chord, an octave down, in the bass sound – one undo step
  await app.eval(() => T.$$("kw-studio .st-add")[0].click());
  const [bass] = await until(async () => {
    const l = await layers();
    return l.length === 1 && l[0].pitches.length ? l : null;
  }, "Bass");
  assert.deepEqual([bass.layer.role, bass.layer.octave, bass.kind], ["bass", -1, "bass"]);
  assert.deepEqual(bass.pitches, (await basses()).map((p) => p - 12));
  assert.equal(await undoLabel(), "Akkord-Ebene hinzufügen");
  await app.waitFor(() => T.$$("kw-studio .st-layer").length === 1 && T.$$("kw-studio .st-layer .st-lnote").length > 0, { what: "Bass-Zeile" });

  // + Harp arpeggio: eighths up and down through every chord
  await app.eval(() => T.$$("kw-studio .st-add")[2].click());
  const harp = (await until(async () => ((await layers()).length === 2 ? await layers() : null), "Harfe"))[1];
  assert.equal(harp.layer.role, "arpeggio");
  assert.ok(harp.pitches.length >= (await chords()).length * 6, `eighths: ${harp.pitches.length} notes`);
  // the layers are no melody and no "other track"
  assert.match(await app.eval(() => T.$("kw-studio .st-melody-sel option[value=auto]").textContent), /Melodie/);

  // another chord in place of the second: the bass follows in the same step, undo takes both back
  const lows = await basses();
  const second = await app.eval(() => {
    const r = T.$$("kw-studio .st-chord")[1].getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  });
  await click(second.x, second.y);
  await click(second.x, second.y);
  await app.waitFor(() => !T.$("kw-studio .st-pop").hidden && T.$$("kw-studio .st-pop .st-sug").length > 0, { what: "Anderer Akkord hier" });
  const was = (await names())[1];
  await app.eval((was) => [...T.$$("kw-studio .st-pop .st-sug")].find((b) => b.querySelector("b").textContent !== was).click(), was);
  await until(async () => (await names())[1] !== was, "getauscht");
  const now = await basses();
  assert.deepEqual((await layers())[0].pitches, now.map((p) => p - 12), "the bass plays the new chord");
  await undo();
  assert.deepEqual(await basses(), lows);
  assert.deepEqual((await layers())[0].pitches, lows.map((p) => p - 12), "one step took chord and bass back");

  // the bass's settings: a run into every next chord, an octave up, muted, removed
  await app.eval(() => T.$("kw-studio .st-layer .st-label").click());
  await app.waitFor(() => !T.$("kw-studio .st-layer-ed").hidden, { what: "Einstellungen des Instruments" });
  const plain = (await layers())[0].pitches.length;
  await app.eval(() => [...T.$$("kw-studio .st-ed-orn .seg-btn")].find((b) => b.textContent === "Lauf").click());
  await until(async () => (await layers())[0].layer.ornament === "run", "Lauf");
  assert.ok((await layers())[0].pitches.length > plain, "runs add notes between the chords");
  assert.equal(await undoLabel(), "Akkord-Ebene ändern");
  await app.waitFor(() => /Lauf/.test(T.$("kw-studio .st-layer .st-label span").textContent), { what: "Zusammenfassung" });
  await app.eval(() => T.$("kw-studio .st-oct-up").click());
  await until(async () => (await layers())[0].layer.octave === 0, "Oktave");
  await app.eval(() => T.$("kw-studio .st-ed-mute").click());
  await until(async () => (await layers())[0].mute, "stumm");
  await key("Escape");
  await app.waitFor(() => T.$("kw-studio .st-layer-ed").hidden, { what: "Esc schließt" });
  await app.eval(() => T.$("kw-studio .st-layer .st-label").click());
  await app.waitFor(() => !T.$("kw-studio .st-layer-ed").hidden, { what: "wieder offen" });
  await app.eval(() => T.$("kw-studio .st-ed-remove").click());
  await until(async () => (await layers()).length === 1, "entfernt");
  assert.equal((await layers())[0].layer.role, "arpeggio");
  // the other tracks: neither the melody nor the instruments of the harmony
  await app.eval(() => T.$("kw-studio .st-others-box").click());
  await app.waitFor(() => !T.$("kw-studio .st-others").hidden, { what: "andere Spuren" });
  assert.equal(await app.eval(() => T.$$("kw-studio .st-others .st-other").length), 0);
  await app.eval(() => T.$("kw-studio .st-others-box").click());
});

/** Records the calls of a backend function in the page (and still makes them). */
const spy = (name) => app.eval((name) => {
  T.calls ??= {};
  T.calls[name] = [];
  const orig = T.backend[name].orig ?? T.backend[name];
  const f = (...a) => {
    T.calls[name].push(JSON.parse(JSON.stringify(a)));
    return orig.apply(T.backend, a);
  };
  f.orig = orig;
  T.backend[name] = f;
}, name);
const calls = (name) => app.eval((name) => T.calls?.[name] ?? [], name);
const unspy = (name) => app.eval((name) => {
  if (T.backend[name].orig) T.backend[name] = T.backend[name].orig;
}, name);
const rect = (sel, i = 0) => app.eval((sel, i) => {
  const r = T.$$(sel)[i].getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2, left: r.left, right: r.right, top: r.top, h: r.height };
}, sel, i);
async function dragTo(from, to) {
  await mouse("mouseMoved", from.x, from.y);
  await mouse("mousePressed", from.x, from.y);
  for (let i = 1; i <= 6; i++) await mouse("mouseMoved", from.x + ((to.x - from.x) * i) / 6, from.y + ((to.y - from.y) * i) / 6, { buttons: 1 });
  await mouse("mouseReleased", to.x, to.y, { buttons: 0 });
  await sleep(200);
}
const lengths = () => app.eval(() => T.st.snapshot.peek().project.tracks.find((x) => x.name === "Melodie").clips[0].source.notes.map((n) => n.lengthBeats));

test("Harmony Studio: chords heard before they are picked, melody and harmony together, speakers, any length, melody notes changed", async () => {
  await melodyInStudio();
  const mel = await app.eval(() => T.st.snapshot.peek().project.tracks.find((x) => x.name === "Melodie").id);
  try {
    // resting on a suggestion sounds it – nothing is set; in the circle of fifths too
    await spy("harmonyPreview");
    const p0 = await at(0.5);
    await mouse("mouseMoved", p0.x - 20, p0.y);
    await mouse("mouseMoved", p0.x, p0.y);
    await app.waitFor(() => !T.$("kw-studio .st-pop").hidden && T.$$("kw-studio .st-pop .st-sug").length >= 4, { what: "Vorschläge" });
    const chip = await rect("kw-studio .st-pop .st-sug", 1);
    await mouse("mouseMoved", chip.x, chip.y);
    await until(async () => (await calls("harmonyPreview")).length === 1, "Vorschlag angespielt");
    assert.deepEqual(await chords(), [], "hearing sets nothing");
    await click(p0.x, p0.y);
    await app.waitFor(() => T.$$("kw-studio .st-pop .st-circle .st-cell").length >= 24, { what: "Quintenzirkel" });
    const cell = await rect("kw-studio .st-pop .st-cell", 3);
    await mouse("mouseMoved", cell.x, cell.y);
    await until(async () => (await calls("harmonyPreview")).length === 2, "Zelle angespielt");
    await key("Escape");
    assert.deepEqual(await chords(), []);

    // a harmony, and another track: one click plays melody and harmony – only them
    await app.clickOn("kw-studio .st-generate");
    await until(async () => (await chords()).length >= 4, "erzeugte Harmonie");
    const ct = (await chordTrack()).id;
    await app.eval(() => T.st.run({ type: "addTrack", track: { id: 0, name: "Noch eine", kind: "instrument" } }));
    await spy("setListen");
    await app.clickOn("kw-studio .st-play");
    await app.waitFor(() => T.st.status.peek().playing, { what: "Wiedergabe" });
    const sent = (await calls("setListen")).at(-1);
    assert.deepEqual([sent[0], [...sent[1]].sort((a, b) => a - b)], [[], [mel, ct].sort((a, b) => a - b)], "only melody and harmony sound");
    assert.equal(await app.eval(() => T.$("kw-studio .st-play").textContent), "Stopp");
    await app.clickOn("kw-studio .st-play");
    await app.waitFor(() => !T.st.status.peek().playing, { what: "Halt" });
    await until(async () => JSON.stringify((await calls("setListen")).at(-1)) === "[[],null]", "alles wieder zu hören");
    assert.equal(await app.eval(() => T.$("kw-studio .st-play").textContent), "Melodie + Harmonie");

    // the melody's speaker: silent in the studio only – no undo step, the project's mute stays off
    const label = await undoLabel();
    await app.eval(() => T.$("kw-studio .st-melody .st-hear").click());
    await until(async () => JSON.stringify((await calls("setListen")).at(-1)) === JSON.stringify([[mel], null]), "Melodie still im Studio");
    assert.equal(await app.eval(() => T.$("kw-studio .st-melody").classList.contains("silent")), true);
    assert.equal(await app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).mute, mel), false);
    assert.equal(await undoLabel(), label);
    await app.eval(() => T.$("kw-studio .st-melody .st-hear").click());
    await until(async () => JSON.stringify((await calls("setListen")).at(-1)) === "[[],null]", "Melodie wieder zu hören");

    // the picked chord's length, typed: 1,5 beats, then 2/3 of a beat
    await app.eval(() => {
      const s = T.$("kw-studio .st-grid");
      s.value = "free";
      s.dispatchEvent(new Event("change"));
    });
    const first = await at(1);
    await click(first.x, first.y);
    await app.waitFor(() => !T.$("kw-studio .st-chord-len").hidden, { what: "Länge des gewählten Akkords" });
    const typeLen = (v) => app.eval((v) => {
      const i = T.$("kw-studio .st-len-in");
      i.focus();
      i.value = v;
      i.dispatchEvent(new Event("change"));
      i.blur();
    }, v);
    await typeLen("1,5");
    await until(async () => (await chords())[0][1] === 1.5, "1,5 Schläge");
    assert.match(await undoLabel(), /^Akkord .+: 1,5 Schläge$/);
    await typeLen("2/3");
    await app.waitFor(() => T.$("kw-studio .st-len-in").value === "0,667", { what: "2/3 eines Schlags" });
    await typeLen("abc");
    await app.waitFor(() => T.$("kw-studio .st-len-in").value === "0,667", { what: "unverändert" });
    assert.equal(await app.eval(() => localStorage.getItem("klangwelt.studio.raster")), "free");

    // the melody: the first note dragged two semitones up, back down with ↓↓, removed, put back by double-click
    const tune = await melody();
    const n0 = await rect("kw-studio .st-melody .st-note", 0);
    const rowH = await app.eval(() => {
      const ns = T.$$("kw-studio .st-melody .st-note");
      // C (60) and D (62) in the first bar: two rows apart
      return (ns[0].getBoundingClientRect().top - ns[1].getBoundingClientRect().top) / 2;
    });
    await dragTo({ x: n0.left + 3, y: n0.y }, { x: n0.left + 3, y: n0.y - 2 * rowH });
    await until(async () => (await melody())[0][0] === 62, "Note höher");
    assert.equal(await undoLabel(), "Melodie: Note verschoben");
    assert.deepEqual((await melody()).slice(1), tune.slice(1), "the other notes stay");
    await key("ArrowDown");
    await until(async () => (await melody())[0][0] === 61, "einen Halbton tiefer");
    await key("ArrowDown");
    await until(async () => (await melody())[0][0] === 60, "zurück auf C");
    await key("Delete");
    await until(async () => (await melody()).length === tune.length - 1, "Note entfernt");
    assert.equal(await undoLabel(), "Melodie: Note entfernt");
    assert.deepEqual(await chords().then((c) => c.length >= 4), true, "Delete took the note, not a chord");
    await app.eval((pt) => {
      const lane = T.$("kw-studio .st-melody");
      lane.dispatchEvent(new MouseEvent("dblclick", { clientX: pt.x, clientY: pt.y, bubbles: true }));
    }, { x: n0.left + 3, y: n0.y });
    await until(async () => (await melody()).length === tune.length, "Note per Doppelklick");
    assert.equal(await undoLabel(), "Melodie: Note hinzugefügt");
    assert.deepEqual((await melody())[0], [60, 0]);
    // its right edge: from one beat back to half a beat
    assert.equal((await lengths())[0], 1);
    const n1 = await rect("kw-studio .st-melody .st-note", 0);
    const ppb = await app.eval(() => {
      const m = T.$$("kw-studio .st-mark");
      return (m[1].getBoundingClientRect().left - m[0].getBoundingClientRect().left) / 4;
    });
    await dragTo({ x: n1.right - 2, y: n1.y }, { x: n1.right - 2 - ppb / 2, y: n1.y });
    await until(async () => (await lengths())[0] === 0.5, "halber Schlag");
    assert.equal(await undoLabel(), "Melodie: Note länger oder kürzer");
    assert.deepEqual(await melody(), tune, "the melody as it was");
  } finally {
    await unspy("harmonyPreview");
    await unspy("setListen");
  }
});

test("narrow window: the Studio button makes way, \"⋯\" offers the Harmony Studio instead", async () => {
  await app.eval(() => T.$(".st-back")?.click());
  await app.send("Emulation.setDeviceMetricsOverride", { width: 500, height: 800, deviceScaleFactor: 1, mobile: false });
  try {
    await app.waitFor(() => T.$("kw-transport .studio-btn").getClientRects().length === 0, { what: "Studio button hidden" });
    await app.clickOn("kw-transport .more-btn");
    await app.waitFor(() => !!T.$(".more-menu.open .mi-studio"), { what: "Studio in the menu" });
    assert.equal(await app.eval(() => T.$(".more-menu.open .mi-studio em").textContent), "Harmonie-Studio");
    await app.clickOn(".more-menu.open .mi-studio");
    await app.waitFor(() => !T.$("kw-studio").hidden, { what: "Studio open" });
    await app.clickOn("kw-transport .more-btn");
    await app.waitFor(() => T.$(".more-menu.open .mi-studio")?.classList.contains("on"), { what: "checked while open" });
    await app.clickOn(".more-menu.open .mi-studio");
    await app.waitFor(() => T.$("kw-studio").hidden, { what: "Studio closed" });
  } finally {
    await app.send("Emulation.clearDeviceMetricsOverride", {});
  }
  assert.deepEqual(app.errors, []);
});
