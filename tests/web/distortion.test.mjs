// The distortion in the Sound window (ui/src/components/distortion.ts, core: klang-dsp
// distortion.rs): off at first; a preset sets kind and controls in the track's instrument
// (one undo step), a kind starts at its first preset, a dragged slider is one undo step –
// and the AudioWorklet plays it: the bitcrusher is brighter at about the same level.
import { before, after } from "node:test";
import assert from "node:assert/strict";
import { startWeb, makeTest, sleep } from "./harness.mjs";

let app;
const test = makeTest(() => app);
before(async () => {
  app = await startWeb();
  // the worklet's output, measured directly
  await app.eval(() => {
    const { ctx, node } = window.__klangweltAudio;
    const a = ctx.createAnalyser();
    a.fftSize = 4096;
    node.connect(a);
    window.__analyser = a;
  });
});
after(async () => {
  await app?.close();
});

const params = (id) => app.eval((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params, id);
const art = async (id) => (await params(id))["verzerrer.art"] ?? 0;

/** Empty project with a synth track holding a long chord; opens it in the Sound window. */
async function chordTrack() {
  const id = await app.eval(async () => {
    await T.st.act(T.backend.projectNew());
    await T.backend.transport("stop");
    await T.backend.transport("rewind");
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Akkorde", kind: "instrument" } });
    const t = T.st.snapshot.peek().project.tracks.at(-1);
    const notes = [48, 55, 60, 64, 67].map((pitch) => ({ pitch, startBeats: 0, lengthBeats: 16, velocity: 96 }));
    await T.st.run({ type: "addClip", trackId: t.id, clip: { id: 0, name: "Fläche", startBeats: 0, source: { type: "notes", lengthBeats: 16, notes } } });
    await T.st.run({ type: "setTrack", trackId: t.id, patch: { instrument: { kind: "synth", preset: "standard", params: {} } } });
    T.st.selection.value = { trackId: t.id, clipId: null };
    T.st.showPanel("klang");
    return t.id;
  });
  await app.waitFor(() => T.$$(".snd-dist .dist-preset").length === 12, { what: "Verzerrer-Vorlagen" });
  return id;
}

/** Plays the chord for `ms`: highest level and the share of the energy above 3 kHz. */
async function listen(ms = 1600) {
  await app.eval(async () => {
    await T.backend.seek(0);
    await T.backend.transport("play");
  });
  await app.waitFor(() => T.st.status.peek().playing, { what: "Wiedergabe" });
  await sleep(300); // past the attack
  let peak = 0;
  let high = 0;
  let all = 0;
  for (const end = Date.now() + ms; Date.now() < end; ) {
    await sleep(70);
    const m = await app.eval(() => {
      const a = window.__analyser;
      const buf = new Float32Array(a.fftSize);
      a.getFloatTimeDomainData(buf);
      const spec = new Float32Array(a.frequencyBinCount);
      a.getFloatFrequencyData(spec);
      const hz = a.context.sampleRate / a.fftSize;
      let high = 0;
      let all = 0;
      spec.forEach((db, i) => {
        const p = Number.isFinite(db) ? 10 ** (db / 10) : 0;
        all += p;
        if (i * hz > 3000) high += p;
      });
      return { out: buf.reduce((m, v) => Math.max(m, Math.abs(v)), 0), nan: buf.some((v) => !Number.isFinite(v)), high, all };
    });
    assert.equal(m.nan, false, "no NaN at the output");
    peak = Math.max(peak, m.out);
    high += m.high;
    all += m.all;
  }
  await app.eval(() => T.backend.transport("stop"));
  await app.waitFor(() => !T.st.status.peek().playing, { what: "Stopp" });
  return { peak, bright: high / Math.max(all, 1e-30) };
}

test("a preset sets kind and controls in the track – one undo step; a kind starts at its first preset", async () => {
  const id = await chordTrack();
  // off at first, open, the controls rest
  assert.equal(await app.eval(() => T.$(".snd-dist").open), true);
  assert.equal(await app.eval(() => T.$(".snd-dist-head .muted").textContent), "aus");
  assert.equal(await app.eval(() => T.$(".dist-kinds .seg-btn.on").dataset.art), "0");
  assert.equal(await app.eval(() => T.$(".dist-drive input").disabled), true);

  await app.clickOn('.dist-preset[data-preset="Fuzzwand"]');
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.art"] === 2, { what: "Fuzzwand gesetzt" }, id);
  const p = await params(id);
  assert.deepEqual([p["verzerrer.drive"], p["verzerrer.ton"], p["verzerrer.mix"], p["verzerrer.form"]].map((v) => Math.round(v * 100)), [80, 35, 80, 0]);
  await app.waitFor(() => T.$(".snd-dist-head .muted").textContent === "Fuzz · Fuzzwand", { what: "Kopfzeile" });
  assert.equal(await app.eval(() => T.$(".dist-kinds .seg-btn.on").dataset.art), "2");
  assert.equal(await app.eval(() => T.$('.dist-preset[data-preset="Fuzzwand"]').classList.contains("on")), true);
  // drive and shape are named for the kind
  assert.equal(await app.eval(() => T.$(".dist-form label span").textContent), "Oktave");
  assert.equal(await app.eval(() => T.$(".dist-drive input").disabled), false);

  // one undo step takes it all back, redo brings it again
  await app.eval(() => T.st.act(T.backend.undo()));
  await app.waitFor((id) => (T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.art"] ?? 0) === 0, { what: "rückgängig" }, id);
  await app.waitFor(() => T.$(".snd-dist-head .muted").textContent === "aus", { what: "Kopfzeile aus" });
  await app.eval(() => T.st.act(T.backend.redo()));
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.art"] === 2, { what: "wiederhergestellt" }, id);

  // a kind from elsewhere starts at its first preset (tube → Röhrenglut)
  await app.clickOn('.dist-kinds .seg-btn[data-art="1"]');
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.art"] === 1, { what: "Röhre" }, id);
  assert.equal(Math.round((await params(id))["verzerrer.drive"] * 100), 35);
  await app.waitFor(() => T.$(".snd-dist-head .muted").textContent === "Röhre · Röhrenglut", { what: "Kopfzeile Röhre" });
  assert.equal(await app.eval(() => T.$(".dist-form label span").textContent), "Asymmetrie");

  // dragging a slider is one undo step
  await app.eval(() => {
    const input = T.$(".dist-drive input");
    input.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    for (const v of [0.45, 0.55, 0.7]) {
      input.value = String(v);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    }
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
  await app.waitFor((id) => Math.round(T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.drive"] * 100) === 70, { what: "Zerrung gezogen" }, id);
  await app.waitFor(() => T.$(".snd-dist-head .muted").textContent === "Röhre", { what: "keine Vorlage mehr" });
  await app.eval(() => T.st.act(T.backend.undo()));
  await app.waitFor((id) => Math.round(T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.drive"] * 100) === 35, { what: "Ziehen rückgängig" }, id);
  assert.equal(await art(id), 1);

  // off
  await app.clickOn('.dist-kinds .seg-btn[data-art="0"]');
  await app.waitFor((id) => (T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.art"] ?? 0) === 0, { what: "aus" }, id);
  assert.deepEqual(app.errors, []);
});

test("the worklet plays the distortion: the bitcrusher is brighter, the level stays", async () => {
  const id = await chordTrack();
  const dry = await listen();
  await app.clickOn('.dist-preset[data-preset="8-Bit"]');
  await app.waitFor((id) => T.st.snapshot.peek().project.tracks.find((t) => t.id === id).instrument.params["verzerrer.art"] === 4, { what: "8-Bit" }, id);
  const crushed = await listen();
  assert.ok(dry.peak > 0.01, `the chord sounds: ${dry.peak}`);
  assert.ok(crushed.bright > dry.bright * 3, `brighter: ${dry.bright.toExponential(2)} → ${crushed.bright.toExponential(2)}`);
  const ratio = crushed.peak / dry.peak;
  assert.ok(ratio > 0.4 && ratio < 2.5, `about the same level: ${dry.peak.toFixed(3)} → ${crushed.peak.toFixed(3)}`);
  assert.deepEqual(app.errors, []);
});

test("the harmony window offers the soundscapes that bring a distortion along", async () => {
  await app.eval(() => T.st.showPanel("harmonie"));
  await app.waitFor(() => T.$(".hc-sound"), { what: "Harmonie-Fenster" });
  const values = await app.eval(() => [...T.$(".hc-sound").options].map((o) => o.value));
  for (const v of ["lichtkranz", "atem", "fuzzwand"]) assert.ok(values.includes(v), `${v} in ${values.join(", ")}`);
  assert.deepEqual(app.errors, []);
});
