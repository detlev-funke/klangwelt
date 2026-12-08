// Chords for a melody in the browser version's Harmony window: the section "Accompany a melody"
// shows the key of a melody track (chips with the fit, notes outside the key), "Chords for the
// melody" writes chords that carry it into the chord track as units (one undo step) and binds the
// progression to them; for the picked chord "Fits the melody here" offers the chords that carry
// the melody there – a double-click swaps it in place. The melody itself stays as it was.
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

async function mouse(type, x, y, { buttons = type === "mouseMoved" ? 0 : 1, clickCount = 1 } = {}) {
  await app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount });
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

/** "Alle meine Entchen" in C major, one bar = four beats. */
const ENTCHEN = [
  [60, 0.5], [62, 0.5], [64, 0.5], [65, 0.5], [67, 1], [67, 1],
  [69, 0.5], [69, 0.5], [69, 0.5], [69, 0.5], [67, 2],
  [69, 0.5], [69, 0.5], [69, 0.5], [69, 0.5], [67, 2],
  [65, 0.5], [65, 0.5], [65, 0.5], [65, 0.5], [64, 1], [64, 1],
  [62, 0.5], [62, 0.5], [62, 0.5], [62, 0.5], [60, 2],
];

const chordTrack = () => app.eval(() => {
  const t = T.st.snapshot.peek().project.tracks.find((x) => x.name === "Akkorde" || x.name === "Chords");
  return t ? { id: t.id, clips: t.clips.map((c) => ({ id: c.id, start: c.startBeats, notes: c.source.notes.map((n) => ({ pitch: n.pitch, start: n.startBeats, chord: n.chord ?? 0 })) })) } : null;
});
const melodyNotes = () => app.eval(() => T.st.snapshot.peek().project.tracks.find((x) => x.name === "Melodie").clips[0].source.notes.map((n) => [n.pitch, n.startBeats, n.lengthBeats]));
const progression = () => app.eval(() => T.$$(".hc-sketch .hc-chips .hc-chip:not(.cand)").map((c) => ({ name: c.querySelector("b").textContent, roman: c.querySelector("span").textContent, cur: c.classList.contains("cur"), chord: Number(c.dataset.chord ?? 0) })));

test("Harmony window: the key of a melody, chords for it in the chord track, swapped where they fit", async () => {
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
    T.st.showPanel("harmonie");
    await T.sleep(500);
  }, ENTCHEN);
  // the melody's key first, with its fit; nothing outside the key
  const key = await app.waitFor(() => {
    const c = T.$(".hc-melody .hc-mel-keys .hc-mkey");
    return c ? c.textContent : null;
  }, { what: "Tonart der Melodie" });
  assert.match(key, /^C-Dur\d+ %$/);
  assert.equal(await app.eval(() => T.$(".hc-melody .hc-mel-info")), null);
  assert.match(await app.eval(() => T.$(".hc-mel-track option[value=auto]").textContent), /Melodie/);
  const melody = await melodyNotes();

  // chords for the melody: one per bar, tonic first and last, units in a new chord track – in a
  // sound of their own: a new chord track starts as a pad unless another sound is chosen
  assert.equal(await app.eval(() => T.$(".hc-sound").value), "pad");
  await app.eval(() => {
    const s = T.$(".hc-sound");
    s.value = "chor";
    s.dispatchEvent(new Event("change"));
  });
  await app.clickOn(".hc-accompany");
  const tr = await until(async () => {
    const t = await chordTrack();
    return t && new Set(t.clips[0]?.notes.map((n) => n.chord)).size === 5 ? t : null;
  }, "fünf Akkorde");
  assert.equal(tr.clips.length, 1);
  assert.equal(tr.clips[0].start, 0);
  assert.equal(await app.eval(() => T.st.snapshot.peek().undoLabel), "5 Akkorde schreiben");
  assert.deepEqual(await app.eval(() => {
    const i = T.st.snapshot.peek().project.tracks.find((x) => x.name === "Akkorde").instrument;
    return [i.kind, i.preset];
  }), ["synth", "Chor"]);
  // afterwards the window keeps the track's sound for the next harmony
  await app.waitFor(() => T.$(".hc-sound").value === "" && /Chor/.test(T.$(".hc-sound option[value='']")?.textContent ?? ""), { what: "Klang der Spur (Chor)" });
  const prog = await until(async () => {
    const p = await progression();
    return p.length === 5 && p.every((x) => x.chord > 0) ? p : null;
  }, "Folge = Begleitung");
  assert.equal(prog[0].roman, "I");
  assert.equal(prog[4].roman, "I");
  assert.ok(prog[0].cur, "the first chord is the current one");
  assert.deepEqual(await melodyNotes(), melody, "the melody stays as it was");

  // what fits the melody under the picked chord: the tonic is there and marked
  const fits = await app.waitFor(() => {
    const f = T.$$(".hc-mel-fit .hc-fit");
    return f.length ? f.map((x) => ({ name: x.querySelector("b").textContent, on: x.classList.contains("on") })) : null;
  }, { what: "Passt hier zur Melodie" });
  assert.ok(fits.some((f) => f.on && f.name === "C"), JSON.stringify(fits));

  // bar 2 (the four A's and the long G) picked: its fits follow, a double-click swaps it in place
  let p = await center(".hc-sketch .hc-chips .hc-chip[data-chord='2']");
  await click(p.x, p.y);
  await until(async () => (await progression())[1]?.cur || null, "Akkord 2 gewählt");
  const other = await app.waitFor((now) => {
    const f = T.$$(".hc-mel-fit .hc-fit").find((x) => !x.classList.contains("on") && x.querySelector("b").textContent !== now);
    return f ? f.querySelector("b").textContent : null;
  }, { what: "anderer passender Akkord" }, prog[1].name);
  p = await center(".hc-mel-fit .hc-fit", other);
  await dblclick(p.x, p.y);
  await until(async () => (await progression())[1]?.name === other || null, "getauscht");
  assert.equal(await app.eval(() => T.st.snapshot.peek().undoLabel), `Akkord durch ${other} ersetzt`);
  assert.equal(new Set((await chordTrack()).clips[0].notes.map((n) => n.chord)).size, 5, "still five chords");

  // a short note outside the key in the melody (F sharp for an A): the section says so
  await app.eval(async () => {
    const t = T.st.snapshot.peek().project.tracks.find((x) => x.name === "Melodie");
    const c = t.clips[0];
    const notes = c.source.notes.map((n) => (n.startBeats === 9.5 ? { ...n, pitch: 66 } : n));
    await T.st.run({ type: "setClipNotes", trackId: t.id, clipId: c.id, notes });
  });
  await app.waitFor(() => T.$(".hc-melody .hc-mel-info")?.textContent.includes("außerhalb der Tonart"), { what: "Ton außerhalb der Tonart", timeout: 5000 });
  assert.match(await app.eval(() => T.$(".hc-melody .hc-mel-info").textContent), /Fis/);
  assert.deepEqual(app.errors, []);
});

test("Harmony window: styles change the chords, the melody's own track never gets them", async () => {
  // jazz: seventh chords – and with the melody's own track as target the chords still go to "Akkorde"
  await app.clickOn(".hc-style .seg-btn[data-style=jazz]");
  await app.eval(() => {
    // the target: key and target are the head's two selects
    const sel = T.$$(".harmony .hc-head select")[1];
    const mel = T.st.snapshot.peek().project.tracks.find((x) => x.name === "Melodie");
    sel.value = String(mel.id);
    sel.dispatchEvent(new Event("change", { bubbles: true }));
  });
  const melody = await melodyNotes();
  await app.clickOn(".hc-accompany");
  await until(async () => (await app.eval(() => T.st.snapshot.peek().undoLabel)) === "5 Akkorde schreiben" && (await progression()).some((x) => x.roman.includes("⁷")) || null, "Jazz-Akkorde");
  assert.deepEqual(await melodyNotes(), melody, "nothing written onto the melody");
  assert.equal(await app.eval(() => T.st.snapshot.peek().project.tracks.length), 2);
  assert.deepEqual(app.errors, []);
});
