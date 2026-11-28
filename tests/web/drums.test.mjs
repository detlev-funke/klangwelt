// Drums with pitch in the browser: notes off the drum keys play tuned drums
// (drum kit), the switch "Keys: drum kit | pitch" in the Sound window plays
// every key by pitch – heard through the real AudioWorklet and at the right
// pitch in the exported WAV; the track shows what its keys play, the rhythm
// window only offers drum tracks in the drum kit. In the drum kit ↑ / ↓ tune the
// selected hits (the drum stays), the track header carries the same keys switch.
import { before, after } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { startWeb, makeTest, sleep } from "./harness.mjs";

let app;
const test = makeTest(() => app);
before(async () => {
  app = await startWeb();
  // Second measurement of the level directly at the output of the worklet
  await app.eval(() => {
    const { ctx, node } = window.__klangweltAudio;
    const a = ctx.createAnalyser();
    a.fftSize = 2048;
    node.connect(a);
    window.__analyser = a;
  });
});
after(async () => {
  await app?.close();
});

const track = (id) => app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id), id);

/** Empty project with one drums track holding a melody (C4 E4 G4 C5, twice); returns its id. */
async function melodyOnDrums(pitches = [60, 64, 67, 72]) {
  return app.eval(async (pitches) => {
    await T.st.act(T.backend.projectNew());
    await T.backend.transport("stop");
    await T.backend.transport("rewind");
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Trommelmelodie", kind: "instrument" } });
    const t = T.st.snapshot.peek().project.tracks.at(-1);
    const notes = [...pitches, ...pitches].map((pitch, i) => ({ pitch, startBeats: i * 0.5, lengthBeats: 0.45, velocity: 110 }));
    await T.st.run({ type: "addClip", trackId: t.id, clip: { id: 0, name: "Melodie", startBeats: 0, source: { type: "notes", lengthBeats: 4, notes } } });
    await T.st.run({ type: "setTrack", trackId: t.id, patch: { instrument: { kind: "drums", preset: "standard", params: {} } } });
    return t.id;
  }, pitches);
}

const setKeys = (id, v) => app.eval(async (id, v) => {
  const t = T.st.snapshot.peek().project.tracks.find((x) => x.id === id);
  await T.st.run({ type: "setTrack", trackId: id, patch: { instrument: { ...t.instrument, params: { ...t.instrument.params, tasten: v } } } });
}, id, v);

/** Plays from the start for `ms` and returns the highest level (status and worklet output). */
async function playLevel(ms = 1500) {
  await app.eval(async () => {
    await T.backend.seek(0);
    await T.backend.transport("play");
  });
  await app.waitFor(() => T.st.status.peek().playing, { what: "Wiedergabe" });
  let peak = 0;
  let out = 0;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    await sleep(60);
    const m = await app.eval(() => {
      const buf = new Float32Array(window.__analyser.fftSize);
      window.__analyser.getFloatTimeDomainData(buf);
      return { peak: T.st.status.peek().peakOut, out: buf.reduce((m, v) => Math.max(m, Math.abs(v)), 0) };
    });
    peak = Math.max(peak, m.peak);
    out = Math.max(out, m.out);
  }
  await app.eval(() => T.backend.transport("stop"));
  await app.waitFor(() => !T.st.status.peek().playing, { what: "Stopp" });
  return { peak, out };
}

/** Waits for a downloaded file; returns its path. */
async function downloaded(name, timeout = 20000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (readdirSync(app.downloads).includes(name)) return join(app.downloads, name);
    await sleep(150);
  }
  throw new Error(`Download fehlt: ${name}`);
}

/** Exports the project as WAV through the dialog; returns the left channel as numbers. */
async function exportWav(name) {
  await app.clickOn("kw-transport .file-btn");
  await app.clickOn(".file-menu.open .mi-export");
  await app.waitFor(() => T.$(".export-modal"), { what: "Export-Dialog" });
  await app.clickOn(".ex-format [data-format=wav]");
  await app.eval((name) => {
    const el = T.$(".ex-name");
    el.value = name;
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }, name);
  await app.clickOn(".ex-go");
  await app.waitFor(() => T.$(".ex-reveal"), { timeout: 60000, what: "Export fertig" });
  const file = await downloaded(await app.eval(() => T.$(".ex-done span").textContent.trim()));
  await app.key("Escape", { code: "Escape", vk: 27 });
  const b = readFileSync(file);
  const bits = b.readUInt16LE(34);
  const step = 2 * (bits / 8);
  const out = [];
  for (let i = 44; i + step <= b.length; i += step) out.push(bits === 24 ? b.readIntLE(i, 3) / 8388608 : b.readInt16LE(i) / 32768);
  return out;
}

/** Energy at frequency `f` in samples [from, from + 0.25 s) at 48 kHz (Goertzel). */
function energyAt(x, f, from) {
  let re = 0;
  let im = 0;
  for (let i = 0; i < 12000; i++) {
    const w = (2 * Math.PI * f * i) / 48000;
    re += (x[from + i] ?? 0) * Math.cos(w);
    im += (x[from + i] ?? 0) * Math.sin(w);
  }
  return Math.hypot(re, im);
}

test("a melody on a drums track is heard – in the drum kit and by pitch", async () => {
  const id = await melodyOnDrums();
  assert.equal((await track(id)).instrument.kind, "drums");
  // drum kit (default): the notes C4 … C5 have no drum and play tuned drums
  const kit = await playLevel();
  assert.ok(kit.peak > 0.02 && kit.out > 0.02, `Schlagzeug: Status ${kit.peak}, Ausgang ${kit.out}`);
  // by pitch: the switch travels to the worklet with the instrument
  await setKeys(id, 1);
  const pitched = await playLevel();
  assert.ok(pitched.peak > 0.02 && pitched.out > 0.02, `Tonhöhe: Status ${pitched.peak}, Ausgang ${pitched.out}`);
  assert.deepEqual(app.errors, []);
});

test("export: tuned drums sound at the pitch of their notes", async () => {
  // first bar C4, second bar G4 – toms by pitch (tempo 120: one bar = 2 s)
  const id = await app.eval(async () => {
    await T.st.act(T.backend.projectNew());
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Toms", kind: "instrument" } });
    const t = T.st.snapshot.peek().project.tracks.at(-1);
    const notes = [0, 1, 2, 3].flatMap((b) => [{ pitch: 60, startBeats: b, lengthBeats: 0.5, velocity: 110 }, { pitch: 67, startBeats: 4 + b, lengthBeats: 0.5, velocity: 110 }]);
    await T.st.run({ type: "addClip", trackId: t.id, clip: { id: 0, name: "Toms", startBeats: 0, source: { type: "notes", lengthBeats: 8, notes } } });
    await T.st.run({ type: "setProject", patch: { tempoBpm: 120 } });
    await T.st.run({ type: "setTrack", trackId: t.id, patch: { instrument: { kind: "drums", preset: "standard", params: { tasten: 1 } } } });
    return t.id;
  });
  assert.equal((await track(id)).instrument.params.tasten, 1);
  const x = await exportWav("e2e-toms");
  const [c4, g4] = [261.63, 392.0];
  const first = 0.5 * 48000; // second hit of bar 1 (C4)
  const second = 2.5 * 48000; // second hit of bar 2 (G4)
  assert.ok(energyAt(x, c4, first) > 2 * energyAt(x, g4, first), `C4: ${energyAt(x, c4, first)} vs ${energyAt(x, g4, first)}`);
  assert.ok(energyAt(x, g4, second) > 2 * energyAt(x, c4, second), `G4: ${energyAt(x, g4, second)} vs ${energyAt(x, c4, second)}`);
});

test("Sound window: “Keys” switches drum kit ↔ pitch – one undo step, the track follows", async () => {
  const id = await melodyOnDrums();
  await app.eval((id) => {
    T.st.selection.value = { trackId: id, clipId: null };
    T.st.showPanel("klang");
  }, id);
  await app.waitFor(() => T.$(".snd-keys .seg-btn"), { what: "Tasten-Schalter" });
  // no auditioning after changes – the tests stay quiet
  await app.eval(() => T.$(".snd-play .seg-btn[data-mode=aus]").click());
  const ui = () => app.eval(async (id) => {
    const pr = await import("./pianoroll.js");
    const tracks = await import("./components/tracks.js");
    const t = T.st.snapshot.peek().project.tracks.find((x) => x.id === id);
    return {
      buttons: T.$$(".snd-keys .seg-btn").map((b) => b.textContent),
      on: T.$(".snd-keys .seg-btn.on")?.textContent,
      hint: T.$(".snd-keys-hint").textContent,
      clapIdle: T.$('.snd-fine .pgroup[data-group="Clap"]').classList.contains("idle"),
      mode: pr.drumMode(t),
      view: pr.viewFor(t),
      drumKeys: tracks.drumKeyNames(t)?.size ?? 0,
    };
  }, id);
  let s = await ui();
  assert.deepEqual(s.buttons, ["Schlagzeug", "Tonhöhe"]);
  assert.equal(s.on, "Schlagzeug");
  assert.match(s.hint, /gestimmte Trommel/);
  assert.equal(s.mode, "kit");
  assert.equal(s.clapIdle, false);
  // drum kit: the keyboard names the drums, the view shows them (kick drum at 36) together with the notes
  assert.ok(s.drumKeys >= 13, `Trommelnamen: ${s.drumKeys}`);
  assert.ok(s.view.low <= 36 && s.view.low + s.view.span > 72, `Ansicht Schlagzeug: ${JSON.stringify(s.view)}`);

  await app.clickOn(".snd-keys .seg-btn", { text: "Tonhöhe" });
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params.tasten === 1, { what: "tasten = 1" }, id);
  s = await ui();
  assert.equal(s.on, "Tonhöhe");
  assert.equal(s.mode, "pitch");
  assert.equal(s.clapIdle, true, "Clap ruht nach Tonhöhe");
  assert.match(s.hint, /C3/);
  // by pitch: a piano roll around the notes, no drum names
  assert.equal(s.drumKeys, 0);
  assert.ok(s.view.low > 40 && s.view.low <= 60 && s.view.low + s.view.span > 72, `Ansicht Tonhöhe: ${JSON.stringify(s.view)}`);
  // the rest of the sound stays (one parameter changed)
  assert.equal((await track(id)).instrument.kind, "drums");

  // one undo step back to the drum kit – the view follows again
  await app.eval(() => T.st.act(T.backend.undo()));
  await app.waitFor((id) => (T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params.tasten ?? 0) === 0, { what: "Undo" }, id);
  await app.waitFor(() => T.$(".snd-keys .seg-btn.on")?.textContent === "Schlagzeug", { what: "Schalter nach Undo" });
  s = await ui();
  assert.equal(s.mode, "kit");
  assert.ok(s.view.low <= 36, `Ansicht nach Undo: ${JSON.stringify(s.view)}`);
  assert.deepEqual(app.errors, []);
});

test("drum kit: ↑ / ↓ tune the selected hits – the drum stays, the export sounds higher", async () => {
  // a kick per beat: bar 1 as in the kit, bar 2 tuned up an octave with the arrow keys
  const id = await app.eval(async () => {
    await T.st.act(T.backend.projectNew());
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Kick", kind: "instrument", instrument: { kind: "drums", preset: "standard", params: {} } } });
    const t = T.st.snapshot.peek().project.tracks.at(-1);
    if (t.view !== "notes") await T.st.run({ type: "setTrack", trackId: t.id, patch: { view: "notes" } });
    const notes = [0, 1, 2, 3, 4, 5, 6, 7].map((b) => ({ pitch: 36, startBeats: b, lengthBeats: 0.5, velocity: 110 }));
    await T.st.run({ type: "addClip", trackId: t.id, clip: { id: 0, name: "Kick", startBeats: 0, source: { type: "notes", lengthBeats: 8, notes } } });
    await T.st.run({ type: "setProject", patch: { tempoBpm: 120 } });
    T.st.showPanel("spuren");
    const pr = await import("./pianoroll.js");
    const c = T.st.snapshot.peek().project.tracks.at(-1).clips[0];
    pr.noteSel.value = { trackId: t.id, clipId: c.id, keys: c.source.notes.filter((n) => n.startBeats >= 4).map(pr.noteKey) };
    await T.sleep(200);
    return t.id;
  });
  const hits = () => app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips[0].source.notes.map((n) => `${n.pitch}${n.tune ? (n.tune > 0 ? "+" : "") + n.tune : ""}`), id);
  await app.key("ArrowUp", { code: "ArrowUp", vk: 38 });
  assert.deepEqual(await hits(), ["36", "36", "36", "36", "36+1", "36+1", "36+1", "36+1"], "the key stays the kick, the hit is tuned");
  assert.equal(await app.eval(() => T.st.snapshot.peek().undoLabel), "Trommelschläge stimmen (+1 Halbtöne)");
  await app.key("ArrowDown", { code: "ArrowDown", vk: 40 });
  await app.key("ArrowUp", { code: "ArrowUp", vk: 38, mods: 8 });
  assert.deepEqual((await hits()).slice(4), ["36+12", "36+12", "36+12", "36+12"]);
  assert.equal(await app.eval(() => T.st.snapshot.peek().undoLabel), "Trommelschläge eine Oktave höher");
  // the selection stays on the tuned hits (their keys don't change)
  assert.equal(await app.eval(async () => (await import("./pianoroll.js")).noteSel.peek()?.keys.length), 4);
  const x = await exportWav("e2e-kick-tuned");
  const f0 = 440 * 2 ** ((33 - 69) / 12); // the kit's kick (A1)
  const plain = 1.0 * 48000; // a kick of bar 1
  const tuned = 3.0 * 48000; // a kick of bar 2, an octave higher
  assert.ok(energyAt(x, f0, plain) > 2 * energyAt(x, 2 * f0, plain), `plain: ${energyAt(x, f0, plain)} vs ${energyAt(x, 2 * f0, plain)}`);
  assert.ok(energyAt(x, 2 * f0, tuned) > 2 * energyAt(x, f0, tuned), `tuned: ${energyAt(x, 2 * f0, tuned)} vs ${energyAt(x, f0, tuned)}`);
  assert.deepEqual(app.errors, []);
});

test("track header and menu: the keys switch; by pitch ↑ transposes again, the menu offers “Tune” only in the drum kit", async () => {
  const id = await melodyOnDrums([36, 38, 42, 46]);
  await app.eval(async (id) => {
    const t = T.st.snapshot.peek().project.tracks.find((x) => x.id === id);
    if (t.view !== "notes") await T.st.run({ type: "setTrack", trackId: id, patch: { view: "notes" } });
    T.st.showPanel("spuren");
    await T.sleep(250);
  }, id);
  const row = `.track-row[data-track-id="${id}"]`;
  const head = () => app.eval((row) => {
    const box = document.querySelector(`${row} .keys-mode`);
    return { hidden: box.hidden || box.offsetParent === null, on: box.querySelector(".on")?.textContent, stepper: document.querySelector(`${row} .stepper.pitch`).title };
  }, row);
  assert.deepEqual(await head(), { hidden: false, on: "Schlagzeug", stepper: "Stimmung aller Trommeln (Halbtöne) – die Trommeln bleiben" });
  // the menu of the first hit (selected first): "Tune" instead of "Transpose", and the keys switch
  const menu = async () => {
    const p = await app.eval(async (id) => {
      const pr = await import("./pianoroll.js");
      const p = T.st.snapshot.peek().project;
      const i = p.tracks.findIndex((t) => t.id === id);
      const t = p.tracks[i];
      const c = t.clips[0];
      pr.noteSel.value = { trackId: id, clipId: c.id, keys: [pr.noteKey(c.source.notes[0])] };
      const g = pr.geoFor(t);
      const r = document.querySelector("kw-timeline canvas").getBoundingClientRect();
      const v = T.st.viewport.peek();
      const n = c.source.notes[0];
      return { x: r.x + (n.startBeats + 0.2) * v.pxPerBeat - v.scrollX, y: r.y + T.st.RULER_H + pr.rowTops(p.tracks)[i] - v.scrollY + pr.laneY(g, n.pitch) + g.laneH / 2 };
    }, id);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y });
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: p.x, y: p.y, button: "right", buttons: 2, clickCount: 1 });
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: p.x, y: p.y, button: "right", buttons: 0, clickCount: 1 });
    await app.waitFor(() => T.$(".ctx-menu"), { what: "Menü" });
    return app.eval(() => T.$$(".ctx-menu [data-act]").map((e) => e.dataset.act));
  };
  let acts = await menu();
  assert.ok(acts.includes("stimmen") && !acts.includes("transponieren") && acts.includes("tasten"), JSON.stringify(acts));
  await app.key("Escape", { code: "Escape", vk: 27 });
  await app.key("ArrowUp", { code: "ArrowUp", vk: 38 });
  const first = () => app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).clips[0].source.notes[0], id);
  assert.equal((await first()).tune, 1);
  // ±0 in the menu resets the tuning
  await menu();
  await app.clickOn(".ctx-menu [data-act=stimmen-0]");
  assert.equal((await first()).tune ?? 0, 0);
  // the header switch: by pitch – one undo step, ↑ transposes the key again
  await app.clickOn(`${row} .keys-mode [data-keys="1"]`);
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params.tasten === 1, { what: "nach Tonhöhe" }, id);
  assert.equal(await app.eval(() => T.st.snapshot.peek().undoLabel), "Schlagzeug-Tasten: nach Tonhöhe");
  assert.equal((await head()).on, "Tonhöhe");
  acts = await menu();
  assert.ok(acts.includes("transponieren") && !acts.includes("stimmen"), JSON.stringify(acts));
  await app.key("Escape", { code: "Escape", vk: 27 });
  await app.key("ArrowUp", { code: "ArrowUp", vk: 38 });
  assert.equal((await first()).pitch, 37);
  assert.deepEqual(app.errors, []);
});

test("Rhythm window offers only drum tracks in the drum kit", async () => {
  const id = await melodyOnDrums();
  const options = async () => {
    await app.eval(() => T.st.showPanel("rhythmus"));
    await app.waitFor(() => T.$(".rh-target option"), { what: "Rhythmus-Ziel" });
    return app.eval(() => T.$$(".rh-target option").map((o) => o.value));
  };
  assert.ok((await options()).includes(String(id)), "Schlagzeug: Ziel im Rhythmus-Fenster");
  await setKeys(id, 1);
  await app.waitFor((id) => !T.$$(".rh-target option").some((o) => o.value === String(id)), { what: "nach Tonhöhe kein Ziel" }, id);
  assert.deepEqual(await options(), ["neu"]);
});
