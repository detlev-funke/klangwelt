// Brass and woodwinds in the browser version: chosen in the Sound window like every instrument,
// their instruments (trumpet … tuba, flute … bassoon) are the starting points of the Character
// field, the mute exists only for brass, and a track with them is heard through the AudioWorklet.
import { before, after } from "node:test";
import assert from "node:assert/strict";
import { startWeb, makeTest, sleep } from "./harness.mjs";

let app;
const test = makeTest(() => app);
before(async () => {
  app = await startWeb();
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

const inst = () => app.eval(() => T.st.snapshot.peek().project.tracks[0].instrument);

test("Sound window: brass and woodwinds with their instruments as starting points", async () => {
  await app.eval(async () => {
    await T.st.act(T.backend.projectNew());
    const notes = [60, 62, 64, 65, 67, 65, 64, 62].map((pitch, i) => ({ pitch, startBeats: i * 0.5, lengthBeats: 0.45, velocity: 100 }));
    await T.st.run({ type: "addTrack", track: { id: 0, name: "Bläser", kind: "instrument", clips: [{ id: 0, name: "Linie", startBeats: 0, source: { type: "notes", lengthBeats: 4, notes } }] } });
    T.st.selection.value = { trackId: T.st.snapshot.peek().project.tracks[0].id, clipId: null };
    T.st.showPanel("klang");
  });
  await app.waitFor(() => T.$$(".snd-kinds .seg-btn").length > 6, { what: "Instrumente" });
  assert.deepEqual(await app.eval(() => T.$$(".snd-kinds .seg-btn").map((b) => b.textContent)), ["Zupfer", "Orgel", "Cembalo", "Bass", "Synth", "Blechbläser", "Holzbläser", "Schlagzeug"]);
  await app.clickOn(".snd-kinds .seg-btn", { text: "Blechbläser" });
  await app.waitFor(() => T.st.snapshot.peek().project.tracks[0].instrument?.kind === "brass", { what: "Blechbläser" });
  const marks = () => app.waitFor(() => {
    const m = T.$$(".snd-field:first-of-type .snd-mark").map((e) => e.textContent || e.title);
    return m.length ? m : null;
  }, { what: "Startpunkte" });
  const brass = await marks();
  for (const n of ["Trompete", "Flügelhorn", "Posaune", "Horn", "Tuba"]) assert.ok(brass.some((m) => m.includes(n)), `${n} in ${brass}`);
  assert.ok(await app.eval(() => T.$$(".slider label span").some((s) => s.textContent === "Dämpfer")), "brass has a mute");
  // the tuba: a large, dark instrument
  await app.eval(() => [...document.querySelectorAll(".snd-mark")].find((e) => (e.textContent || e.title).includes("Tuba")).click());
  await app.waitFor(() => T.st.snapshot.peek().project.tracks[0].instrument.preset === "Tuba", { what: "Tuba" });
  assert.ok((await inst()).params.koerper > 0.9);
  // woodwinds: flute … bassoon, no mute
  await app.clickOn(".snd-kinds .seg-btn", { text: "Holzbläser" });
  await app.waitFor(() => T.st.snapshot.peek().project.tracks[0].instrument?.kind === "woodwind", { what: "Holzbläser" });
  await app.waitFor(() => T.$$(".snd-mark").some((e) => (e.textContent || e.title).includes("Klarinette")), { what: "Holz-Startpunkte" });
  const wood = await marks();
  for (const n of ["Flöte", "Klarinette", "Oboe", "Saxofon", "Fagott"]) assert.ok(wood.some((m) => m.includes(n)), `${n} in ${wood}`);
  assert.ok(!(await app.eval(() => T.$$(".slider label span").some((s) => s.textContent === "Dämpfer"))), "no mute for woodwinds");
  await app.eval(() => [...document.querySelectorAll(".snd-mark")].find((e) => (e.textContent || e.title).includes("Klarinette")).click());
  await app.waitFor(() => T.st.snapshot.peek().project.tracks[0].instrument.preset === "Klarinette", { what: "Klarinette" });
  assert.ok((await inst()).params.hohl > 0.9, "the clarinet is hollow");
  assert.deepEqual(app.errors, []);
});

test("a brass track is heard through the AudioWorklet", async () => {
  await app.eval(async () => {
    const t = T.st.snapshot.peek().project.tracks[0];
    await T.st.run({ type: "setTrack", trackId: t.id, patch: { instrument: { kind: "brass", preset: "standard", params: {} } } });
    await T.backend.seek(0);
    await T.backend.transport("play");
  });
  await app.waitFor(() => T.st.status.peek().playing, { what: "Wiedergabe" });
  let peak = 0;
  let out = 0;
  for (const end = Date.now() + 1500; Date.now() < end; ) {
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
  assert.ok(peak > 0.02 && out > 0.02, `Status ${peak}, Ausgang ${out}`);
  assert.deepEqual(app.errors, []);
});
