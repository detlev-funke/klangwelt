// "Harmony" window, from top to bottom:
// "Harmony for the melody": the key of a melody track (candidates, notes outside the key,
// modulations); "Generate harmony" writes chords that carry it (style: simple … jazz, one
// per chord length) as chord units into the chord track, in a sound of its own (a pad or
// another soundscape) – one undo step.
// "Progression": the chord clip itself – the selected one, otherwise the one in the chord
// track at the playhead. A strip as long as the chords are: a click picks a chord (also in
// the timeline), dragging a chord moves it in the order, dragging its right edge makes it
// longer or shorter – the chords after it follow (only in that clip). Every change is one
// undo step and shows up in the timeline at once, and the other way round. For the picked
// chord it shows which chords fit the melody there. Without a chord clip the progression
// follows the playhead (the chords of the piece up to that point) and the first chord added
// starts a clip in the target track.
// "Continuations": a click on a chord previews the transition from the picked chord,
// double-click or "+" puts it in after it (the chord track makes room, nothing else moves).
// Suggestions come from functional harmony (Rust core) and, if a library with chord
// statistics is loaded, carry their frequency there along with example passages.
// "More" (folded, remembered on this device): the circle of fifths with arrows colored by
// mood (resolving, tense, surprising, bright, dark – legend below it), multi-step "Paths to
// a cadence" from the picked chord (hover draws them into the circle, a click pins them)
// and cadence templates.

import { backend } from "../bridge.js";
import { chordUnits, moveChord, removeChord, resizeChord } from "../chordstrip.js";
import { fmtShift } from "../editmath.js";
import { chordName, keyText } from "../spelling.js";
import { h, icon } from "../dom.js";
import { act, errorText, findClip, notify, project, run, selection, snapshot, status } from "../store.js";
import { noteKey, noteSel } from "../pianoroll.js";
import { chordIndexAt, harmonyFocus, harmonyKey, harmonyLine, watchHarmonyLine } from "../harmonyline.js";
import { effect } from "../signals.js";
import { language, plural, t } from "../i18n.js";
import { openInLibrary } from "./library.js";
import { setStudioOpen } from "./studio.js";
import type { AccompanyStyle, CadencePath, Chord, ChordInfo, ChordSuggestion, FitChord, HarmonyExample, HarmonyView, KeySpec, MelodyView, Mood, Note, Snapshot, SuggestCategory, SuggestResult, Track } from "../types.js";

interface SketchItem extends ChordInfo {
  /** already in the track (read from the clip or written) */
  fixed?: boolean;
  /** only the beginning (tonic), not a chord of its own - drops out when the progression follows the playhead */
  seed?: boolean;
  startBeats?: number;
  lengthBeats?: number;
  /** chord unit in the bound clip (Note.chord) */
  chordId?: number;
}

const MAJOR = ["C", "Des", "D", "Es", "E", "F", "Fis", "G", "As", "A", "B", "H"];
const MINOR = ["c", "cis", "d", "es", "e", "f", "fis", "g", "gis", "a", "b", "h"];
/** Key name in the language's spelling (the tables are German, like the core's names). */
const keyName = (k: KeySpec) => keyText(k.minor ? `${MINOR[k.tonic] ?? ""}-Moll` : `${MAJOR[k.tonic] ?? ""}-Dur`);
/** The chord track (core: harmony.rs, is_chord_track): new ones are called "Chords" in the
 *  chosen language, older projects have "Akkorde". */
const isChordTrack = (name: string) => ["Akkorde", "Chords", t("Chords")].includes(name);

const CATEGORIES: Array<[SuggestCategory, string, string]> = [
  ["schluss", t("Close"), t("Authentic cadence, plagal cadence, deceptive cadence")],
  ["spannung", t("Tension"), t("leads to the dominant")],
  ["weiter", t("Continue"), t("stays open without closing")],
  ["farbe", t("Color"), t("Secondary dominants, borrowed chords, Neapolitan")],
  ["ausweichen", t("Modulate"), t("opens a neighboring key")],
  ["haeufig", t("Common in the library"), t("not a rule, but often written this way")],
];

/** Moods of the transitions: color (CSS class m-…), name, explanation. */
const MOODS: Array<[Mood, string, string]> = [
  ["loesend", t("resolving"), t("Tension resolves: dominant → tonic (or the target of the secondary dominant), leading tone upward, plagal cadence")],
  ["spannend", t("tense"), t("builds tension: to the dominant, double or secondary dominant, cadential 6-4")],
  ["ueberraschend", t("surprising"), t("unexpected: deceptive cadence, chromatic mediant (e.g. C → A♭)")],
  ["hell", t("bright"), t("to a major chord of the key")],
  ["dunkel", t("dark"), t("to minor or diminished, or borrowed from the minor key")],
];
const moodLabel = (m: Mood) => MOODS.find((x) => x[0] === m)?.[1] ?? m;

/** What is additionally drawn in the circle: a path to a cadence or a cadence template. */
interface Overlay {
  kind: "path" | "cadence";
  id: string;
}
const pathId = (p: CadencePath) => `${p.goal}${p.longer ? "+" : ""}`;

/** State is preserved when the window is rebuilt. */
const st = {
  keyChoice: null as KeySpec | null,
  view: null as HarmonyView | null,
  sketch: [] as SketchItem[],
  candidate: null as ChordInfo | null,
  result: null as SuggestResult | null,
  barsPerChord: 1,
  target: "akkorde" as "akkorde" | number,
  expanded: null as string | null,
  /** pinned path or pinned cadence (click / play) */
  pinned: null as Overlay | null,
  /** Statistics group: 0 = all pieces, 1 = Baroque, 2 = Bach */
  group: 0,
  /** Progression picks up the harmony at the playhead */
  follow: true,
  /** "New progression": no chord clip bound until the first chord of the new one is written */
  fresh: false,
  /** Index of the current chord in the progression (null = the last) – suggestions continue from it */
  current: null as number | null,
  /** Accompaniment: the melody track (null = automatic) and how rich the chords get */
  melodyTrack: null as number | null,
  style: "einfach" as AccompanyStyle,
  /** Sound for the generated harmony (core: HARMONY_SOUNDS); "" = the track's own; null = not chosen yet */
  sound: null as string | null,
};

/** Sounds for the harmony (core: harmony.rs, HARMONY_SOUNDS): identifier, name, explanation. */
const SOUNDS: Array<[string, string, string]> = [
  ["pad", t("Pad"), t("warm synthesizer surface in a hall")],
  ["streicher", t("Strings"), t("string section from the synthesizer, in a hall")],
  ["chor", t("Choir"), t("voices on \"ah\", in a church")],
  ["ozean", t("Ocean"), t("wide, slowly moving soundscape")],
  ["nebel", t("Mist"), t("shimmering, far-away soundscape")],
  ["orgel", t("Organ"), t("flute stops, in a church")],
  ["zupf", t("Plucked"), t("guitar-like, close by")],
  ["lichtkranz", t("Halo pad"), t("warm surface with a glowing octave halo, in a church")],
  ["atem", t("Breathing strings"), t("strings through a slowly wandering filter, wide")],
  ["fuzzwand", t("Fuzz wall"), t("shoegaze chords in a wall of fuzz, in a hall")],
];

/** "More" (circle of fifths, paths, cadences) open – a setting of this device. */
const MORE_KEY = "klangwelt.harmonie.mehr";
function moreOpen(): boolean {
  try {
    return localStorage.getItem(MORE_KEY) === "1";
  } catch {
    return false;
  }
}
function setMoreOpen(on: boolean): void {
  try {
    if (on) localStorage.setItem(MORE_KEY, "1");
    else localStorage.removeItem(MORE_KEY);
  } catch {
    // storage blocked: until the page is closed
  }
}

/** Tracks that can carry a melody: pitched instrument tracks with notes, not the chord track. */
function melodyTracks(): Track[] {
  return melodicTracks().filter((t) => !isChordTrack(t.name) && t.clips.some((c) => c.source.type === "notes" && c.source.notes.length > 0));
}

/** The last melody picked automatically (stays while it exists). */
let autoMelody: number | null = null;

/** The melody to accompany: chosen, otherwise the selected clip's track, otherwise the one before, otherwise the first. */
function melodyTrackId(): number | null {
  const all = melodyTracks();
  if (st.melodyTrack != null && all.some((t) => t.id === st.melodyTrack)) return st.melodyTrack;
  const sel = selection.peek();
  const picked = all.find((t) => t.id === sel?.trackId) ?? all.find((t) => t.id === autoMelody) ?? all[0];
  autoMelody = picked?.id ?? null;
  return autoMelody;
}
/** currently shown with the mouse (takes precedence over the pinned one) */
let hover: Overlay | null = null;
const sameOverlay = (a: Overlay | null, b: Overlay | null) => !!a && !!b && a.kind === b.kind && a.id === b.id;

const same = (a: Chord, b: Chord) => a.root === b.root && a.quality === b.quality && (a.bass ?? -1) === (b.bass ?? -1);
const ckey = (c: Chord) => `${c.root}|${c.quality}|${c.bass ?? ""}`;
const pct = (x: number) => (x >= 0.095 ? Math.round(x * 100) : Math.round(x * 1000) / 10).toLocaleString(language());

function triadClass(c: Chord): 0 | 1 | 2 | null {
  switch (c.quality) {
    case "major": case "dom7": case "maj7": return 0;
    case "minor": case "min7": return 1;
    case "dim": case "halfDim7": case "dim7": return 2;
    default: return null;
  }
}

/** Place in the circle: [ring, position] - seventh chords with the triad. */
function cellOf(c: Chord): [number, number] | null {
  const ring = triadClass(c);
  const posOf = (r: number) => (r * 7) % 12;
  if (ring === 0) return [0, posOf(c.root)];
  if (ring === 1) return [1, posOf((c.root + 3) % 12)];
  if (ring === 2) return [2, posOf((c.root + 1) % 12)];
  return null;
}

function melodicTracks(): Track[] {
  return (project()?.tracks ?? []).filter((t) => t.kind === "instrument" && t.instrument?.kind !== "drums");
}

function beatsPerBar(): number {
  return project()?.beatsPerBar ?? 4;
}

function currentKey(): KeySpec {
  const k = st.view?.key;
  return k ? { tonic: k.tonic, minor: k.minor } : { tonic: 0, minor: false };
}

function targetTrackId(): number | null {
  return typeof st.target === "number" && melodicTracks().some((t) => t.id === st.target) ? st.target : null;
}

/**
 * The note clip the progression shows and edits live: the selected clip, if it holds chord
 * units – otherwise the chord clip of the target track (the chord track) at the playhead, or
 * the last one before it, or its first.
 */
function boundClip(): { trackId: number; clipId: number } | null {
  const sel = selection.peek();
  const line = harmonyLine.peek();
  // just written: bound already, before the timeline's harmony knows the clip
  if (awaiting && awaiting.trackId === sel?.trackId && awaiting.clipId === sel.clipId) return awaiting;
  if (!line) return null;
  if (sel?.clipId && line.groups.some((g) => g.trackId === sel.trackId && g.clipId === sel.clipId)) return { trackId: sel.trackId, clipId: sel.clipId };
  if (st.fresh) return null;
  const p = project();
  const trackId = targetTrackId() ?? melodicTracks().find((x) => isChordTrack(x.name))?.id;
  const track = p?.tracks.find((x) => x.id === trackId);
  if (!p || !track) return null;
  const clips = track.clips.filter((c) => line.groups.some((g) => g.trackId === track.id && g.clipId === c.id)).sort((a, b) => a.startBeats - b.startBeats);
  if (!clips.length) return null;
  const beat = (status.peek().positionSecs * p.tempoBpm) / 60;
  const clip = clips.filter((c) => c.startBeats <= beat + 1e-6).at(-1) ?? clips[0]!;
  return { trackId: track.id, clipId: clip.id };
}

/** The clip chords were just written into (until its chord units show up in the harmony line). */
let awaiting: { trackId: number; clipId: number } | null = null;

function curIndex(): number {
  const n = st.sketch.length;
  return st.current == null ? n - 1 : Math.max(0, Math.min(n - 1, st.current));
}

/** The current chord: the one picked, otherwise the last. */
function cur(): SketchItem | undefined {
  return st.sketch[curIndex()];
}

/** Where the chord after `c` begins: its end, up to the next sixteenth (chords end slightly early). */
function nextStart(c: SketchItem): number {
  return Math.ceil(((c.startBeats ?? 0) + (c.lengthBeats ?? 0)) * 4 - 0.2) / 4;
}

/** Notes of a clip without chord units, grouped where they start together (at least two at a time). */
function groupedByOnset(notes: Note[]): Note[] | null {
  const starts = new Map<number, number>();
  for (const n of notes) starts.set(Math.round(n.startBeats * 64), (starts.get(Math.round(n.startBeats * 64)) ?? 0) + 1);
  const ids = new Map<number, number>();
  for (const [at, count] of [...starts].sort((a, b) => a[0] - b[0])) if (count >= 2) ids.set(at, ids.size + 1);
  if (!ids.size) return null;
  return notes.map((n) => {
    const id = ids.get(Math.round(n.startBeats * 64));
    return id ? { ...n, chord: id } : n;
  });
}

// ---------------------------------------------------------------- SVG

const NS = "http://www.w3.org/2000/svg";
function svg<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number> = {}, ...kids: Array<Node | string>): SVGElementTagNameMap[K] {
  const el = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  for (const c of kids) el.append(c);
  return el;
}

const RINGS: Array<[number, number]> = [[150, 206], [100, 150], [64, 100]];
const pt = (r: number, deg: number): [number, number] => {
  const t = (deg * Math.PI) / 180;
  return [Math.round(r * Math.cos(t) * 100) / 100, Math.round(r * Math.sin(t) * 100) / 100];
};
function sector(ring: number, pos: number): string {
  const [r0, r1] = RINGS[ring]!;
  const a0 = pos * 30 - 105;
  const a1 = a0 + 30;
  const [x0, y0] = pt(r1, a0), [x1, y1] = pt(r1, a1), [x2, y2] = pt(r0, a1), [x3, y3] = pt(r0, a0);
  return `M${x0} ${y0}A${r1} ${r1} 0 0 1 ${x1} ${y1}L${x2} ${y2}A${r0} ${r0} 0 0 0 ${x3} ${y3}Z`;
}
const centerOf = (ring: number, pos: number) => pt((RINGS[ring]![0] + RINGS[ring]![1]) / 2, pos * 30 - 90);
const r2 = (x: number) => Math.round(x * 10) / 10;

/** Arc from field a to field b (curved toward the center, ends shortened); same field: loop. */
function segPath(a: [number, number], b: [number, number]): string {
  const [x0, y0] = centerOf(a[0], a[1]);
  const [x1, y1] = centerOf(b[0], b[1]);
  if (a[0] === b[0] && a[1] === b[1]) {
    // loop: inward in the outer ring, otherwise outward
    const len = Math.hypot(x0, y0) || 1;
    const dir = a[0] === 0 ? -1 : 1;
    const ux = (x0 / len) * dir, uy = (y0 / len) * dir;
    const px = -uy, py = ux;
    const p = (u: number, v: number) => `${r2(x0 + ux * u + px * v)} ${r2(y0 + uy * u + py * v)}`;
    return `M${p(8, 6)}C${p(34, 20)} ${p(34, -20)} ${p(10, -7)}`;
  }
  const cx = ((x0 + x1) / 2) * 0.62, cy = ((y0 + y1) / 2) * 0.62;
  const toward = (x: number, y: number, by: number): [number, number] => {
    const dx = cx - x, dy = cy - y;
    const l = Math.hypot(dx, dy) || 1;
    return [x + (dx / l) * by, y + (dy / l) * by];
  };
  const [sx, sy] = toward(x0, y0, 7);
  const [ex, ey] = toward(x1, y1, 12);
  return `M${r2(sx)} ${r2(sy)}Q${r2(cx)} ${r2(cy)} ${r2(ex)} ${r2(ey)}`;
}

/**
 * Path in the circle: arcs colored by mood (moods[i] for chords[i] → chords[i+1])
 * and numbered steps. skipFirst: chords[0] is the current chord (without a number).
 */
function route(chords: Chord[], moods: Mood[], skipFirst: boolean): SVGGElement {
  const g = svg("g", { class: "hc-route" });
  const cells = chords.map(cellOf);
  for (let i = 0; i + 1 < cells.length; i++) {
    const a = cells[i], b = cells[i + 1];
    if (!a || !b) continue;
    const m = moods[i] ?? "hell";
    const d = segPath(a, b);
    g.append(svg("path", { d, class: "halo" }), svg("path", { d, class: `seg m-${m}`, "data-mood": m, "marker-end": `url(#hc-mk-${m})` }));
  }
  const used = new Map<string, number>();
  cells.forEach((c, i) => {
    if (!c || (skipFirst && i === 0)) return;
    const k = `${c[0]}:${c[1]}`;
    const n = used.get(k) ?? 0;
    used.set(k, n + 1);
    const [x, y] = centerOf(c[0], c[1]);
    const m = i > 0 ? moods[i - 1] : undefined;
    // same chord several times in the path: numbers side by side
    const bx = x + n * 15, by = y - 17;
    g.append(svg("g", { class: `step${m ? ` m-${m}` : ""}`, ...(m ? { "data-mood": m } : {}) },
      svg("circle", { cx: r2(bx), cy: r2(by), r: 7.5 }), svg("text", { x: r2(bx), y: r2(by + 3.3) }, String(skipFirst ? i : i + 1))));
  });
  return g;
}

// ---------------------------------------------------------------- Panel

let libraryListening = false;
let onLibrary: () => void = () => {};

export function harmonyPanel(): { el: HTMLElement; update(): void } {
  const keySel = h("select", { class: "hc-select", title: t("Key – estimated automatically from the notes or set manually") });
  keySel.addEventListener("change", () => {
    const v = keySel.value;
    st.keyChoice = v === "auto" ? null : { tonic: Number(v.split(":")[0]), minor: v.endsWith(":m") };
    harmonyKey.value = st.keyChoice;
    void loadView();
  });
  const durSeg = h("div", { class: "seg mini hc-dur", title: t("Length of new chords – also the rhythm of a generated harmony; drag a chord's edge in the progression for its own length") });
  for (const [bars, label] of [[0.25, t("¼ bar")], [0.5, t("½ bar")], [1, t("1 bar")], [2, t("2 bars")]] as const) {
    const b = h("button", { class: "seg-btn" }, label);
    b.dataset.v = String(bars);
    b.addEventListener("click", () => {
      st.barsPerChord = bars;
      for (const x of durSeg.children) x.classList.toggle("on", (x as HTMLElement).dataset.v === String(bars));
    });
    b.classList.toggle("on", bars === st.barsPerChord);
    durSeg.append(b);
  }
  const targetSel = h("select", { class: "hc-select", title: t("Where new chords go – the chord track or another instrument track") });
  targetSel.addEventListener("change", () => {
    st.target = targetSel.value === "akkorde" ? "akkorde" : Number(targetSel.value);
  });

  const circleBox = h("div", { class: "hc-circle" });
  const sketchBox = h("div", { class: "hc-sketch" });
  const libLine = h("div", { class: "hc-lib" });
  const suggBox = h("div", { class: "hc-sugg" });
  const cadBox = h("div", { class: "hc-cad" });
  const pathBox = h("div", { class: "hc-paths" });
  const pathFrom = h("span", { class: "muted" });

  /** Legend: hovering over a mood highlights its transitions. */
  const focusMood = (m: Mood | null) => {
    for (const e of el.querySelectorAll<HTMLElement | SVGElement>("[data-mood]")) e.classList.toggle("faded", m !== null && e.dataset.mood !== m);
  };
  const legend = h("div", { class: "hc-legend" },
    h("span", { class: "hc-lg-title" }, t("Mood")),
    ...MOODS.map(([m, label, desc]) => {
      const item = h("span", { class: `hc-lg m-${m}`, title: `${label}: ${desc}` }, h("i"), label);
      item.addEventListener("mouseenter", () => focusMood(m));
      item.addEventListener("mouseleave", () => focusMood(null));
      return item;
    }));

  const field = (label: string, control: HTMLElement) => h("span", { class: "hc-field" }, h("label", {}, label), control);

  // ------------------------------------------------------------ Accompaniment for a melody
  const melodyBox = h("div", { class: "hc-melody" });
  const fitsBox = h("div", { class: "hc-mel-fit" });
  const melSel = h("select", { class: "hc-select hc-mel-track", title: t("The melody to accompany: its notes decide the key and the chords") }) as HTMLSelectElement;
  melSel.addEventListener("change", () => {
    st.melodyTrack = melSel.value === "auto" ? null : Number(melSel.value);
    void loadMelody();
  });
  const STYLES: Array<[AccompanyStyle, string, string]> = [
    ["einfach", t("Simple"), t("I, IV, V, vi – like a folk song")],
    ["pop", t("Pop"), t("The pop loops: I, V, vi, IV, ii, iii")],
    ["choral", t("Chorale"), t("Every degree, the dominant seventh, secondary dominants")],
    ["jazz", t("Jazz"), t("Seventh chords, ii–V, secondary dominants")],
  ];
  const styleSeg = h("div", { class: "seg mini hc-style", title: t("How rich the chords for the melody get") });
  for (const [s, label, tip] of STYLES) {
    const b = h("button", { class: `seg-btn${st.style === s ? " on" : ""}`, title: tip }, label);
    b.dataset.style = s;
    b.addEventListener("click", () => {
      st.style = s;
      for (const x of styleSeg.children) x.classList.toggle("on", (x as HTMLElement).dataset.style === s);
      fitSig = "";
      void loadFits();
    });
    styleSeg.append(b);
  }
  const soundSel = h("select", { class: "hc-select hc-sound", title: t("Sound of the chord track for the generated harmony – a pad or another soundscape under the melody") }) as HTMLSelectElement;
  soundSel.addEventListener("change", () => {
    st.sound = soundSel.value;
  });
  const pathSection = h("div", { class: "hc-pathsec" },
    h("div", { class: "hc-title", title: t("Multi-step cadences from the current chord – the best path for each cadence type, plus a longer one where available.\nHover: show in the circle · Click: pin") }, t("Paths to a cadence"), pathFrom),
    pathBox);
  // "More": circle of fifths with its legend on the left, paths and cadences beside it (narrow: below)
  const more = h("details", { class: "hc-more" },
    h("summary", { title: t("The circle of fifths with the moods of the transitions, paths to a cadence and cadence templates") }, t("Circle of fifths, paths and cadences")),
    h("div", { class: "hc-more-body" },
      h("div", { class: "hc-left" }, circleBox, legend),
      h("div", { class: "hc-side" }, pathSection, h("div", { class: "hc-title" }, t("Cadences")), cadBox))) as HTMLDetailsElement;
  more.open = moreOpen();
  more.addEventListener("toggle", () => setMoreOpen(more.open));
  const studioBtn = h("button", { class: "btn small hc-studio", title: t("Melody and harmony in the whole window: chords on a time line under the melody, suggestions when hovering") }, icon("fifths"), t("Harmony Studio"));
  studioBtn.addEventListener("click", () => setStudioOpen(true));
  const bodyEl = h("div", { class: "hc-body" },
    melodyBox,
    sketchBox,
    h("div", { class: "hc-title" }, t("Continuations"), libLine),
    suggBox,
    more);
  const el = h(
    "div",
    { class: "harmony" },
    h("div", { class: "hc-head" }, field(t("Key"), keySel), field(t("Duration"), durSeg), field(t("Target"), targetSel), studioBtn),
    bodyEl,
  );

  // ------------------------------------------------------------ Data

  let loadSeq = 0;
  async function loadView(): Promise<void> {
    const seq = ++loadSeq;
    try {
      const v = await backend.harmonyView(st.keyChoice);
      if (seq !== loadSeq) return;
      const keyChanged = !st.view || st.view.key.tonic !== v.key.tonic || st.view.key.minor !== v.key.minor;
      st.view = v;
      // Only the initial tonic in the progression: start over with the new key
      if (keyChanged && st.sketch.length === 1 && !st.sketch[0]!.fixed) st.sketch = [];
      if (keyChanged && st.sketch.length) {
        const infos = await backend.harmonyDescribe(currentKey(), st.sketch.map((s) => s.chord));
        st.sketch = st.sketch.map((s, i) => ({ ...s, ...infos[i]! }));
      }
      if (!st.sketch.length) {
        // beginning: tonic
        const tonic = v.circle.find((c) => c.chord.root === v.key.tonic && c.chord.quality === (v.key.minor ? "minor" : "major"));
        if (tonic) st.sketch = [{ chord: tonic.chord, name: tonic.name, roman: tonic.roman, function: tonic.function, role: tonic.role, diatonic: tonic.diatonic, seed: true }];
      }
      renderHead();
      renderCadences();
      await loadSuggestions();
    } catch (e) {
      notify(errorText(e), "error");
    }
  }

  async function loadSuggestions(): Promise<void> {
    try {
      st.result = await backend.harmonySuggest(currentKey(), st.sketch.slice(0, curIndex() + 1).map((s) => s.chord), st.group);
    } catch (e) {
      st.result = null;
      notify(errorText(e), "error");
    }
    renderAll();
  }

  /** What the melody says about its key – refreshed with the notes. */
  let melody: MelodyView | null = null;
  let melodyError = "";
  let melSeq = 0;
  async function loadMelody(): Promise<void> {
    const seq = ++melSeq;
    const id = melodyTrackId();
    if (id == null) {
      melody = null;
      melodyError = "";
    } else {
      try {
        const v = await backend.melodyView(id, null);
        if (seq !== melSeq) return;
        melody = v;
        melodyError = "";
      } catch (e) {
        if (seq !== melSeq) return;
        melody = null;
        melodyError = errorText(e);
      }
    }
    fitSig = "";
    renderMelody();
  }

  /** A key of the melody: the window (and the chords for the melody) work in it. */
  function useKey(k: KeySpec): void {
    st.keyChoice = { tonic: k.tonic, minor: k.minor };
    harmonyKey.value = st.keyChoice;
    void loadView();
  }

  /** The track new chords go to, if it exists: the chosen one, otherwise the chord track. */
  function harmonyTrack(): Track | undefined {
    const id = targetTrackId();
    return melodicTracks().find((x) => (id != null ? x.id === id : isChordTrack(x.name)));
  }

  /** The sound for a generated harmony: the chosen one; unchosen a pad – unless the track already has its own. */
  function chosenSound(): string {
    return st.sound ?? (harmonyTrack() ? "" : "pad");
  }

  function renderSound(): void {
    const track = harmonyTrack();
    const preset = track?.instrument?.preset;
    const own = preset && preset !== "standard" ? t("Sound of the track ({sound})", { sound: t(preset) }) : t("Sound of the track");
    const want = chosenSound();
    soundSel.replaceChildren(
      ...(track || want === "" ? [h("option", { value: "" }, own)] : []),
      ...SOUNDS.map(([v, label, tip]) => h("option", { value: v, title: tip }, label)));
    soundSel.value = want;
  }

  /**
   * Chords for the melody, straight into the target track (or "Chords", never the melody's own
   * track) as chord units over the whole melody, in the chosen sound – one undo step; the
   * progression then edits them.
   */
  async function accompanyMelody(): Promise<void> {
    const id = melodyTrackId();
    if (id == null) return;
    const bpb = beatsPerBar();
    const bpc = Math.max(1, st.barsPerChord * bpb);
    const own = melody?.trackId === id ? melody.keys[0] : undefined;
    const chosen = st.keyChoice ?? (own ? { tonic: own.tonic, minor: own.minor } : null);
    try {
      const a = await backend.melodyAccompany(id, null, chosen, st.style, bpc);
      const first = a.slots[0];
      if (!first) return;
      const target = targetTrackId() === id ? null : targetTrackId();
      const r = await backend.harmonyPlace(a.key, a.slots.map((s) => s.chord), bpc, first.startBeats, target, null, "ersetzen", chosenSound() || null);
      snapshot.value = r.snapshot;
      st.sound = null;
      st.fresh = false;
      // the key the chords are in stays – otherwise the estimate would reinterpret them
      st.keyChoice = { tonic: a.key.tonic, minor: a.key.minor };
      harmonyKey.value = st.keyChoice;
      pendingChord = r.written.chordIds[0] ?? null;
      pendingUntil = performance.now() + 2000;
      st.sketch = a.slots.map((s, i) => ({ ...s, fixed: true, seed: false, lengthBeats: bpc * 0.98, chordId: r.written.chordIds[i] }));
      st.current = 0;
      st.candidate = null;
      awaiting = { trackId: r.written.trackId, clipId: r.written.clipId };
      selection.value = { trackId: r.written.trackId, clipId: r.written.clipId };
      followIx = -2;
      if (!status.peek().playing) seekToBeat(r.written.startBeats);
      const where = project()?.tracks.find((x) => x.id === r.written.trackId)?.name ?? t("Chords");
      notify(plural(a.slots.length,
        "Chord for the melody written into \"{track}\" from bar {bar} – pick it to swap it for one that fits the melody there",
        "{n} chords for the melody written into \"{track}\" from bar {bar} – pick one to swap it for one that fits the melody there",
        { track: where, bar: Math.floor(r.written.startBeats / bpb) + 1 }));
      void loadView();
    } catch (e) {
      notify(errorText(e), "error");
    }
  }

  // ------------------------------------------------------------ Sound

  const preview = (chords: Chord[], bars: number) =>
    backend.harmonyPreview(currentKey(), chords, Math.max(1, bars * beatsPerBar()), targetTrackId(), null).catch((e) => notify(errorText(e), "error"));

  /** Choose a candidate and preview the transition from the last chord. */
  function tryChord(info: ChordInfo): void {
    st.candidate = info;
    const last = cur();
    void preview(last ? [last.chord, info.chord] : [info.chord], 0.5);
    renderCircle();
    renderSketch();
    renderSuggestions();
  }

  /**
   * As soon as one works on the progression, the key stays fixed - otherwise the
   * estimate would jump after every chord written and reinterpret everything.
   */
  function pinKey(): void {
    if (st.keyChoice || !st.view) return;
    st.keyChoice = currentKey();
    harmonyKey.value = st.keyChoice;
    st.view = { ...st.view, key: { ...st.view.key, source: "gewaehlt" } };
    renderHead();
    renderCircle();
  }

  /** Adds a chord: straight into the track, after the current chord. */
  function accept(info: ChordInfo): void {
    pinKey();
    st.candidate = null;
    void place([info]);
  }

  /** Chord number the progression picks as current once the new chords show up in it. */
  let pendingChord: number | null = null;
  /** Until then it waits for that chord (an undo can take it away again). */
  let pendingUntil = 0;

  /**
   * Writes chords into the track at once (one undo step): with a bound clip after the current
   * chord, otherwise the new chords of the progression (with the starting tonic) after the chord
   * at the cursor, into the target track – then that clip is selected and the progression edits it.
   */
  async function place(steps: ChordInfo[]): Promise<boolean> {
    if (!steps.length) return false;
    const b = boundClip();
    const c = cur();
    const bpb = beatsPerBar();
    const bpc = Math.max(1, st.barsPerChord * bpb);
    const bpm = project()?.tempoBpm ?? 120;
    const live = !!(b && c?.chordId != null && c.startBeats != null);
    let infos: ChordInfo[];
    let start: number;
    let before: Chord | null;
    let trackId: number | null;
    if (live && b && c) {
      infos = steps;
      start = nextStart(c);
      before = c.chord;
      trackId = b.trackId;
    } else {
      infos = [...st.sketch.filter((x) => !x.fixed), ...steps];
      const lastFixed = st.sketch.filter((x) => x.fixed && x.startBeats != null).at(-1);
      start = lastFixed ? nextStart(lastFixed) : freshStart(Math.floor((status.peek().positionSecs * bpm) / 60 / bpb) * bpb);
      before = lastFixed?.chord ?? null;
      trackId = targetTrackId();
    }
    const chords = infos.map((x) => x.chord);
    try {
      // always inserting: the chords after it in the track move back, nothing else moves
      const r = await backend.harmonyPlace(currentKey(), chords, bpc, start, trackId, before, "einfuegen");
      snapshot.value = r.snapshot;
      st.fresh = false;
      pendingChord = r.written.chordIds.at(-1) ?? null;
      pendingUntil = performance.now() + 2000;
      const fresh = !live;
      // at once, before the timeline's harmony catches up: the new chords in the progression
      const placed: SketchItem[] = infos.map((x, i) => ({
        ...x, fixed: true, seed: false, startBeats: r.written.startBeats + i * bpc, lengthBeats: bpc * 0.98, chordId: r.written.chordIds[i],
      }));
      const i0 = curIndex();
      st.sketch = live ? [...st.sketch.slice(0, i0 + 1), ...placed, ...st.sketch.slice(i0 + 1)] : placed;
      st.current = live ? i0 + placed.length : placed.length - 1;
      st.candidate = null;
      renderSketch();
      renderCircle();
      void loadSuggestions();
      awaiting = { trackId: r.written.trackId, clipId: r.written.clipId };
      selection.value = { trackId: r.written.trackId, clipId: r.written.clipId };
      // the cursor onto the newest chord: listening and the next chord go on from there
      followIx = -2;
      if (!status.peek().playing) seekToBeat(r.written.startBeats + (chords.length - 1) * bpc);
      if (fresh) {
        const where = project()?.tracks.find((x) => x.id === r.written.trackId)?.name ?? t("Chords");
        notify(plural(chords.length, "Chord written into \"{track}\" from bar {bar} – the progression now edits it live", "{n} chords written into \"{track}\" from bar {bar} – the progression now edits them live", { track: where, bar: Math.floor(r.written.startBeats / bpb) + 1 }));
      }
      return true;
    } catch (e) {
      notify(errorText(e), "error");
      return false;
    }
  }

  /**
   * Where a new progression begins: at the bar of the playhead – unless a clip of the track the
   * chords go to lies there, then after the last of its clips (a clip of its own, nothing moves).
   */
  function freshStart(bar: number): number {
    const track = harmonyTrack();
    const len = (c: { source: { type: string; lengthBeats?: number } }) => (c.source.type === "notes" ? c.source.lengthBeats ?? 0 : 0);
    if (!st.fresh || !track?.clips.some((c) => c.startBeats <= bar + 1e-6 && bar < c.startBeats + len(c) - 1e-6)) return bar;
    const bpb = beatsPerBar();
    return Math.ceil(Math.max(...track.clips.map((c) => c.startBeats + len(c))) / bpb - 1e-6) * bpb;
  }

  /** Bound clip: the current chord becomes `info` – same place and length. */
  async function replaceCurrent(info: ChordInfo): Promise<void> {
    const b = boundClip();
    const c = cur();
    if (!b || c?.chordId == null) return;
    pinKey();
    st.candidate = null;
    pendingChord = c.chordId;
    const before = st.sketch[curIndex() - 1]?.chord ?? null;
    await act(backend.harmonyReplaceChord(currentKey(), b.trackId, b.clipId, c.chordId, info.chord, before));
  }

  /** Bound clip: removes the current chord from the track – the chords after it close up; otherwise drops the last new chord. */
  function back(): void {
    const b = boundClip();
    const c = cur();
    if (b && c?.chordId != null) {
      const clip = findClip(project(), b)?.clip;
      if (clip?.source.type !== "notes") return;
      const r = removeChord(clip.source.notes, c.chordId, clip.source.lengthBeats, beatsPerBar());
      const prev = st.sketch[curIndex() - 1];
      pendingChord = prev?.chordId ?? null;
      void run({ type: "batch", label: t("Remove chord {name}", { name: chordName(c.name) }), commands: [{ type: "setClipNotes", trackId: b.trackId, clipId: b.clipId, notes: r.notes, lengthBeats: r.length }] });
      return;
    }
    const last = st.sketch.at(-1);
    if (!last || last.fixed) return;
    st.sketch = st.sketch.slice(0, -1);
    st.candidate = null;
    void loadSuggestions();
  }

  /** A selected note clip without chord units: notes that start together become chords. */
  async function groupClip(): Promise<void> {
    const sel = selection.peek();
    const found = findClip(project(), sel);
    if (!sel || !found || found.clip.source.type !== "notes") return;
    const notes = groupedByOnset(found.clip.source.notes);
    if (!notes) {
      notify(t("No chords in this clip – no notes start together."));
      return;
    }
    await run({ type: "batch", label: t("Group chords"), commands: [{ type: "setClipNotes", trackId: sel.trackId, clipId: found.clip.id, notes }] });
  }

  /** Bound clip: picks a chord as the current one – selects it in the timeline and puts the cursor there. */
  function pick(i: number): void {
    const b = boundClip();
    const item = st.sketch[i];
    if (!item) return;
    st.current = i;
    st.candidate = null;
    // a chord picked by hand wins over the newest one still on its way
    if (item.chordId != null) pendingChord = item.chordId;
    void preview([item.chord], 0.5);
    if (b && item.chordId != null) {
      const clip = findClip(project(), b)?.clip;
      if (clip?.source.type === "notes") noteSel.value = { trackId: b.trackId, clipId: b.clipId, keys: clip.source.notes.filter((n) => n.chord === item.chordId).map(noteKey) };
      if (!status.peek().playing && item.startBeats != null) {
        followIx = -2;
        seekToBeat(item.startBeats);
      }
    }
    renderSketch();
    renderCircle();
    void loadSuggestions();
  }

  async function fromTracks(): Promise<void> {
    const sel = selection.peek();
    const found = findClip(project(), sel);
    const track = sel ? melodicTracks().find((t) => t.id === sel.trackId) : undefined;
    try {
      const placed = await backend.harmonyChords(currentKey(), track?.id ?? null, track && found ? found.clip.id : null);
      if (!placed.length) {
        notify(t("No chords detected – single-voice passages don't form a chord."));
        return;
      }
      pinKey();
      st.sketch = placed.map((p) => ({ ...p, fixed: true }));
      st.candidate = null;
      notify(track
        ? plural(placed.length, "Read {n} chord from \"{track}\"", "Read {n} chords from \"{track}\"", { track: track.name })
        : plural(placed.length, "Read {n} chord from all instrument tracks", "Read {n} chords from all instrument tracks"));
      await loadSuggestions();
    } catch (e) {
      notify(errorText(e), "error");
    }
  }

  // ------------------------------------------------------------ Rendering

  function renderHead(): void {
    const v = st.view;
    const auto = v && v.key.source !== "gewaehlt"
      ? v.key.source === "standard" ? t("Automatic ({key}, no notes)", { key: v.key.name }) : t("Automatic ({key}, estimated)", { key: v.key.name })
      : t("Automatic");
    const opts = [h("option", { value: "auto" }, auto)];
    for (const minor of [false, true]) {
      for (let i = 0; i < 12; i++) {
        const tonic = (i * 7 + (minor ? 9 : 0)) % 12; // sorted by circle of fifths
        opts.push(h("option", { value: `${tonic}:${minor ? "m" : "d"}` }, keyName({ tonic, minor })));
      }
    }
    keySel.replaceChildren(...opts);
    keySel.value = st.keyChoice ? `${st.keyChoice.tonic}:${st.keyChoice.minor ? "m" : "d"}` : "auto";
    renderTargets();
  }

  let targetSig = "";
  function renderTargets(): void {
    const tracks = melodicTracks();
    const sig = tracks.map((t) => `${t.id}:${t.name}`).join(",");
    if (sig === targetSig && targetSel.childElementCount) return;
    targetSig = sig;
    targetSel.replaceChildren(
      h("option", { value: "akkorde" }, t("Track \"{name}\"", { name: t("Chords") })),
      ...tracks.filter((tr) => !isChordTrack(tr.name)).map((tr) => h("option", { value: String(tr.id) }, t("Track \"{name}\"", { name: tr.name }))),
    );
    if (typeof st.target === "number" && !tracks.some((t) => t.id === st.target)) st.target = "akkorde";
    targetSel.value = String(st.target);
  }

  function renderCircle(): void {
    const v = st.view;
    if (!v || !v.circle.length) {
      circleBox.replaceChildren(h("div", { class: "lib-empty" }, t("Loading circle of fifths…")));
      return;
    }
    const last = cur()?.chord ?? null;
    const lastCell = last ? cellOf(last) : null;
    const cand = st.candidate ? cellOf(st.candidate.chord) : null;
    const sugg = (st.result?.suggestions ?? []).slice().sort((a, b) => b.score - a.score);
    const rankOf = new Map<string, { rank: number; s: ChordSuggestion }>();
    sugg.forEach((s, i) => {
      const c = cellOf(s.chord);
      if (c && !rankOf.has(`${c[0]}:${c[1]}`)) rankOf.set(`${c[0]}:${c[1]}`, { rank: i + 1, s });
    });
    const shown = hover ?? st.pinned;
    const cadence = shown?.kind === "cadence" ? v.cadences.find((c) => c.id === shown.id) ?? null : null;
    const path = shown?.kind === "path" ? (st.result?.paths ?? []).find((p) => pathId(p) === shown.id) ?? null : null;

    const root = svg("svg", { viewBox: "-212 -212 424 424", class: "hc-svg", role: "img", "aria-label": t("Circle of fifths in {key}", { key: v.key.name }) });
    // arrowheads per mood (markers do not reliably inherit the stroke color)
    const defs = svg("defs", {},
      ...MOODS.map(([m]) => svg("marker", { id: `hc-mk-${m}`, viewBox: "0 0 10 10", refX: "7", refY: "5", markerWidth: "4.2", markerHeight: "4.2", orient: "auto-start-reverse" },
        svg("path", { d: "M0 0L10 5L0 10z", class: `hc-mk m-${m}` }))));
    root.append(defs);

    for (const cell of v.circle) {
      const key = `${cell.ring}:${cell.pos}`;
      const s = rankOf.get(key);
      const inKey = cell.diatonic && cell.function !== "–";
      const related = !cell.diatonic && cell.function !== "–";
      const cls = ["hc-cell", `ring${cell.ring}`];
      if (inKey) cls.push("in-key");
      else if (related) cls.push("related");
      if (lastCell && lastCell[0] === cell.ring && lastCell[1] === cell.pos) cls.push("current");
      if (cand && cand[0] === cell.ring && cand[1] === cell.pos) cls.push("cand");
      if (s && s.rank <= 8) cls.push("sugg");
      const g = svg("g", { class: cls.join(" ") });
      const path = svg("path", { d: sector(cell.ring, cell.pos) });
      if (s && s.rank <= 8) path.style.setProperty("--s", String(Math.max(0.15, s.s.score)));
      const [cx, cy] = centerOf(cell.ring, cell.pos);
      const label = svg("text", { x: cx, y: cy + (inKey || s ? -2 : 4), class: "hc-name" }, chordName(cell.name));
      g.append(path, label);
      if (inKey || (s && s.rank <= 8)) g.append(svg("text", { x: cx, y: cy + 11, class: "hc-roman" }, cell.roman));
      const tip = `${chordName(cell.name)} · ${cell.roman} · ${cell.function} – ${cell.role}${s ? `\n${t("Suggestion #{rank}: {reason}", { rank: s.rank, reason: s.s.reason })}` : ""}${s?.s.library ? `\n${t("Library: {pct}%", { pct: pct(s.s.library.share) })}` : ""}\n${t("Click: hear the transition · Double-click: add")}`;
      g.append(svg("title", {}, tip));
      g.addEventListener("click", () => tryChord(cell));
      g.addEventListener("dblclick", () => accept(cell));
      root.append(g);
    }

    // arrows from the current chord to the best suggestions, colored by mood
    // (faded while a path or a cadence is shown)
    if (lastCell) {
      const [x0, y0] = centerOf(lastCell[0], lastCell[1]);
      const arrows = svg("g", { class: `hc-arrows${cadence || path ? " dim" : ""}` });
      for (const { rank, s } of [...rankOf.values()].filter((r) => r.rank <= 5)) {
        const c = cellOf(s.chord)!;
        if (c[0] === lastCell[0] && c[1] === lastCell[1]) continue;
        const [x1, y1] = centerOf(c[0], c[1]);
        const mx = (x0 + x1) / 2 * 0.45, my = (y0 + y1) / 2 * 0.45;
        const d = `M${x0} ${y0}Q${mx} ${my} ${x1} ${y1}`;
        const m = s.mood ?? "hell";
        arrows.append(svg("path", { d, class: `hc-arrow r${rank} m-${m}`, "data-mood": m, "stroke-width": 1 + 2.5 * s.score, "marker-end": `url(#hc-mk-${m})` }));
      }
      root.append(arrows);
    }
    // rank badges
    for (const [key, { rank }] of rankOf) {
      if (rank > 8) continue;
      const [ring, pos] = key.split(":").map(Number) as [number, number];
      const [bx, by] = pt(RINGS[ring]![1] - 9, pos * 30 - 90 + 10);
      root.append(svg("g", { class: `hc-badge${cadence || path ? " dim" : ""}` }, svg("circle", { cx: bx, cy: by, r: 7.5 }), svg("text", { x: bx, y: by + 3.2 }, String(rank))));
    }
    // path to a cadence (from the current chord) or cadence template, numbered
    if (path && last) root.append(route([last, ...path.steps.map((s) => s.chord)], path.moods, true));
    else if (cadence) root.append(route(cadence.steps.map((s) => s.chord), cadence.moods ?? [], false));
    // center: key and current chord
    const center = st.candidate ?? cur() ?? null;
    root.append(
      svg("circle", { r: 62, class: "hc-center" }),
      svg("text", { y: -22, class: "hc-key" }, v.key.name),
      svg("text", { y: -8, class: "hc-keysrc" }, v.key.source === "gewaehlt" ? t("selected") : v.key.source === "geschaetzt" ? t("from the notes") : t("default")),
      svg("text", { y: 16, class: "hc-cur" }, center ? chordName(center.name) : "–"),
      svg("text", { y: 31, class: "hc-curfn" }, center ? `${center.roman} · ${center.function}` : ""),
    );
    circleBox.replaceChildren(root);
  }

  /** From this index on, the chords in the progression briefly light up (just appended). */
  let flashFrom = -1;
  let flashTimer = 0;

  /** A drag in the strip just ended: the click of the same release doesn't pick. */
  let dragged = false;
  const endDrag = () => {
    dragged = true;
    setTimeout(() => (dragged = false), 0);
  };
  /** A chord is being dragged or resized: the strip isn't rebuilt under the pointer. */
  let stripBusy = false;
  let stripStale = false;

  function chip(item: SketchItem, i: number, isCur: boolean, live: boolean): HTMLElement {
    const b = h("button", {
      class: `hc-chip${item.fixed ? " fixed" : ""}${isCur ? " last cur" : ""}${flashFrom >= 0 && i >= flashFrom ? " new" : ""}`,
      title: `${chordName(item.name)} · ${item.roman} · ${item.function} – ${item.role}${item.fixed ? `\n${t("already in the track")}` : ""}\n${live ? t("Click: pick it – listen, select it in the track, the next chord follows it\nDrag: move it in the progression · its right edge: longer or shorter · Delete: remove it") : t("Click: listen")}`,
      onclick: () => {
        if (dragged) return;
        if (live) pick(i);
        else void preview([item.chord], 0.5);
      },
    }, h("b", {}, chordName(item.name)), h("span", {}, item.roman));
    b.dataset.i = String(i);
    if (item.chordId != null) b.dataset.chord = String(item.chordId);
    return b;
  }

  /** The bound clip with its chord units (positions in the clip). */
  function boundNotes(b: { trackId: number; clipId: number } | null) {
    const clip = b ? findClip(project(), b)?.clip : undefined;
    if (!b || clip?.source.type !== "notes") return null;
    return { b, notes: clip.source.notes, length: clip.source.lengthBeats, units: chordUnits(clip.source.notes) };
  }

  /** Length in bars and beats: "1 bar 2 beats". */
  const lenText = (beats: number) => fmtShift(beats, beatsPerBar()).replace(/^[+−]/, "");

  /** Bound clip: chord `item` to place `to` of the order – the others close up behind it (one undo step). */
  async function moveTo(item: SketchItem, i: number, to: number): Promise<void> {
    const d = boundNotes(boundClip());
    if (!d || item.chordId == null || to === i) return;
    st.current = i;
    const notes = moveChord(d.notes, item.chordId, to);
    await run({ type: "batch", label: t("Move chord {name}", { name: chordName(item.name) }), commands: [{ type: "setClipNotes", trackId: d.b.trackId, clipId: d.b.clipId, notes }] });
  }

  /** Bound clip: chord `item` gets `length` beats – the chords after it follow (one undo step). */
  async function setLength(item: SketchItem, i: number, length: number): Promise<void> {
    const d = boundNotes(boundClip());
    if (!d || item.chordId == null) return;
    st.current = i;
    const r = resizeChord(d.notes, item.chordId, length, d.length, beatsPerBar());
    await run({ type: "batch", label: t("Chord {name}: {length}", { name: chordName(item.name), length: lenText(length) }), commands: [{ type: "setClipNotes", trackId: d.b.trackId, clipId: d.b.clipId, notes: r.notes, lengthBeats: r.length }] });
  }

  /** Strip: a chord dragged sideways goes to another place in the order. */
  function draggable(c: HTMLElement, item: SketchItem, i: number, strip: HTMLElement): void {
    c.addEventListener("keydown", (e) => {
      if (e.key !== "Delete" && e.key !== "Backspace") return;
      e.preventDefault();
      e.stopPropagation();
      st.current = i;
      back();
    });
    c.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || item.chordId == null || (e.target as HTMLElement).closest(".hc-grip")) return;
      const x0 = e.clientX;
      const others = [...strip.querySelectorAll<HTMLElement>(".hc-unit")].filter((o) => o !== c);
      let moving = false;
      let to = i;
      const mark = () => {
        for (const o of others) o.classList.remove("drop-before", "drop-after");
        if (to < others.length) others[to]?.classList.add("drop-before");
        else others.at(-1)?.classList.add("drop-after");
      };
      const move = (ev: PointerEvent) => {
        const dx = ev.clientX - x0;
        if (!moving && Math.abs(dx) < 5) return;
        if (!moving) {
          moving = true;
          stripBusy = true;
          c.classList.add("dragging");
        }
        c.style.transform = `translateX(${dx}px)`;
        const k = others.findIndex((o) => {
          const r = o.getBoundingClientRect();
          return ev.clientX < r.left + r.width / 2;
        });
        to = k < 0 ? others.length : k;
        mark();
      };
      const up = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", up);
        if (!moving) return;
        endDrag();
        stripBusy = false;
        c.style.transform = "";
        c.classList.remove("dragging");
        for (const o of others) o.classList.remove("drop-before", "drop-after");
        if (to !== i) void moveTo(item, i, to);
        else if (stripStale) renderSketch();
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", up);
    });
  }

  /** Strip: the right edge of a chord – dragged, the chord gets longer or shorter (whole beats, Shift: sixteenths). */
  function grip(c: HTMLElement, item: SketchItem, i: number, length: number, strip: HTMLElement): HTMLElement {
    const g = h("i", { class: "hc-grip", title: t("Drag: make the chord longer or shorter – the chords after it follow (Shift: in sixteenths)") });
    g.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || item.chordId == null) return;
      e.preventDefault();
      e.stopPropagation();
      // the strip stands still while dragging: every chord keeps its width, this one follows the pointer
      const kids = [...strip.children] as HTMLElement[];
      const widths = kids.map((k) => k.getBoundingClientRect().width);
      kids.forEach((k, j) => {
        k.style.flex = "none";
        k.style.width = `${widths[j]}px`;
      });
      const w0 = c.getBoundingClientRect().width;
      const perBeat = w0 / Math.max(0.25, length);
      const x0 = e.clientX;
      const tag = c.querySelector("span");
      let want = length;
      stripBusy = true;
      c.classList.add("resizing");
      const move = (ev: PointerEvent) => {
        const grid = ev.shiftKey ? 0.25 : 1;
        want = Math.max(grid, Math.round((length + (ev.clientX - x0) / perBeat) / grid) * grid);
        c.style.width = `${Math.max(24, w0 + (want - length) * perBeat)}px`;
        if (tag) tag.textContent = lenText(want);
      };
      const up = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", up);
        endDrag();
        stripBusy = false;
        c.classList.remove("resizing");
        if (Math.abs(want - length) > 1e-6) void setLength(item, i, want);
        else renderSketch();
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", up);
    });
    return g;
  }

  /** The bound clip as a strip: every chord as wide as it is long, rests as gaps. */
  function strip(ci: number): HTMLElement {
    const box = h("div", { class: "hc-chips hc-strip" });
    const d = boundNotes(boundClip());
    const unitOf = new Map((d?.units ?? []).map((u) => [u.id, u]));
    let lastEnd: number | null = null;
    st.sketch.forEach((s, i) => {
      const u = s.chordId != null ? unitOf.get(s.chordId) : undefined;
      const length = u ? u.end - u.start : Math.max(0.25, s.lengthBeats ?? 1);
      if (u && lastEnd != null && u.start - lastEnd > 0.01) {
        const gap = h("i", { class: "hc-gap", title: t("Rest: {length}", { length: lenText(u.start - lastEnd) }) });
        gap.style.flexGrow = String(u.start - lastEnd);
        box.append(gap);
      }
      const c = chip(s, i, i === ci, true);
      c.classList.add("hc-unit");
      c.style.flexGrow = String(length);
      c.dataset.len = String(length);
      c.append(grip(c, s, i, length, box));
      draggable(c, s, i, box);
      box.append(c);
      if (u) lastEnd = u.end;
    });
    return box;
  }

  /** Length buttons for the picked chord: a beat, half a bar, a bar, two bars. */
  function lengthSeg(item: SketchItem | undefined, i: number): HTMLElement | null {
    const d = boundNotes(boundClip());
    const u = item?.chordId != null ? d?.units.find((x) => x.id === item.chordId) : undefined;
    if (!item || !u) return null;
    const bpb = beatsPerBar();
    const now = u.end - u.start;
    const seg = h("div", { class: "seg mini hc-len", title: t("Length of the picked chord – the chords after it follow") });
    const seen = new Set<number>();
    for (const [beats, label] of [[1, plural(1, "{n} beat", "{n} beats")], [bpb / 2, t("½ bar")], [bpb, t("1 bar")], [2 * bpb, t("2 bars")]] as const) {
      if (seen.has(beats) || beats < 1) continue;
      seen.add(beats);
      const b = h("button", { class: `seg-btn${Math.abs(now - beats) < 0.01 ? " on" : ""}`, onclick: () => void setLength(item, i, beats) }, label);
      b.dataset.beats = String(beats);
      seg.append(b);
    }
    return seg;
  }

  function renderSketch(): void {
    if (stripBusy) {
      stripStale = true;
      return;
    }
    stripStale = false;
    const b = boundClip();
    const live = !!b;
    const ci = curIndex();
    const curItem = cur();
    const cand: Node[] = [];
    if (st.candidate) {
      const c = st.candidate;
      const after = curItem ? chordName(curItem.name) : "";
      cand.push(h("i", { class: "hc-to" }, "→"),
        h("span", { class: "hc-chip cand", title: `${chordName(c.name)} · ${c.roman} · ${c.function} – ${c.role}` }, h("b", {}, chordName(c.name)), h("span", {}, c.roman),
          h("button", { class: "btn small blue hc-add", title: curItem ? t("Into the track after {chord} (or double-click)", { chord: after }) : t("Into the track (or double-click)"), onclick: () => accept(c) }, t("+ Add")),
          live && curItem?.chordId != null
            ? h("button", { class: "btn small hc-swap", title: t("Put it in the track instead of {chord} – same place and length", { chord: after }), onclick: () => void replaceCurrent(c) }, `↻ ${t("instead of {chord}", { chord: after })}`)
            : null));
    }
    let chips: HTMLElement[];
    if (live) {
      // the row for a tried chord is always there – a click on a suggestion doesn't move the list below
      chips = [strip(ci), h("div", { class: "hc-chips hc-cand-row" }, ...(cand.length ? cand : [h("span", { class: "muted" }, t("Click a suggestion: hear it after the picked chord here – double-click: put it in"))]))];
    } else {
      const row: Node[] = [];
      st.sketch.forEach((s, i) => {
        if (i) row.push(h("i", { class: "hc-to" }, "→"));
        row.push(chip(s, i, i === ci, false));
      });
      chips = [h("div", { class: "hc-chips" }, ...row, ...cand)];
    }
    const trackName = b ? project()?.tracks.find((x) => x.id === b.trackId)?.name ?? "" : "";
    const canBack = live ? curItem?.chordId != null : !!st.sketch.length && !st.sketch.at(-1)!.fixed;
    // a chord of the strip had the keyboard focus: the new one of the same chord gets it
    const focused = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>(".hc-strip .hc-unit")?.dataset.chord;
    const sel = selection.peek();
    const selClip = findClip(project(), sel)?.clip;
    const selBound = !!b && !!sel && sel.trackId === b.trackId && sel.clipId === b.clipId;
    const canGroup = !selBound && !!sel && selClip?.source.type === "notes" && selClip.source.notes.length > 1 && !selClip.source.notes.some((n) => n.chord) && melodicTracks().some((x) => x.id === sel.trackId);
    sketchBox.replaceChildren(
      h("div", { class: "hc-title" }, t("Progression"),
        h("span", { class: "muted" }, ` – ${live ? t("the clip in \"{track}\": click picks a chord, dragging moves it, its edge changes the length", { track: trackName }) : t("Click a chord: hear the transition, double-click: add")}`)),
      ...chips,
      // what fits the melody under the picked chord: right below it
      ...(live ? [fitsBox] : []),
      h("div", { class: "hc-actions" },
        h("button", { class: "btn small", title: t("Play the whole progression"), onclick: () => st.sketch.length && void preview(st.sketch.map((s) => s.chord), st.barsPerChord) }, icon("play"), t("Progression")),
        live
          ? h("button", { class: "btn small hc-remove", title: t("Remove the picked chord from the track"), disabled: !canBack, onclick: back }, icon("undo"), t("Remove chord"))
          : h("button", { class: "btn small", title: t("Remove last chord"), disabled: !canBack, onclick: back }, icon("undo"), t("Back")),
        live ? lengthSeg(curItem, ci) : null,
        h("button", { class: "btn small ghost", title: live ? t("Start a new progression (the chords stay in the track)") : t("Start over (with the tonic)"), onclick: () => {
          if (live) {
            st.fresh = true;
            awaiting = null;
            selection.value = null;
          }
          st.sketch = [];
          st.current = null;
          st.candidate = null;
          holdFollow();
          void loadView();
        } }, live ? t("New progression") : t("Clear")),
        live ? null : h("button", { class: "btn small", title: t("Read chords from the selected clip (with nothing selected: from all instrument tracks)"), onclick: () => void fromTracks() }, icon("clip"), t("Read from track")),
        canGroup ? h("button", { class: "btn small hc-group-clip", title: t("Notes of the selected clip that start together become chords – movable as units and edited live here"), onclick: () => void groupClip() }, t("Group chords")) : null),
      h("div", { class: "hint hc-live" }, live
        ? t("Every change goes straight into the track – one undo step each; what you move in the timeline shows up here.")
        : t("New chords go straight into the target track as chords you can move as a whole.")),
      h("label", { class: "check small hc-follow", title: t("During playback and when you set the cursor, the progression picks up the chords at that position (your own new chords stay)") },
        followBox(), t("follows playback position")),
    );
    if (focused) sketchBox.querySelector<HTMLElement>(`.hc-strip .hc-unit[data-chord="${focused}"]`)?.focus({ preventScroll: true });
    void loadFits();
  }

  function followBox(): HTMLInputElement {
    const c = h("input", { type: "checkbox" }) as HTMLInputElement;
    c.checked = st.follow;
    c.addEventListener("change", () => {
      st.follow = c.checked;
      followIx = -2;
      if (st.follow) followCursor();
    });
    return c;
  }

  // ------------------------------------------------------------ Playhead

  /** Index and content of the chord picked up last (-2 = pick up again). */
  let followIx = -2;
  /** A jump of the cursor on its way: following waits for it (up to a second). */
  let seeking: { beat: number; until: number } | null = null;
  function seekToBeat(beat: number): void {
    seeking = { beat, until: performance.now() + 1000 };
    void backend.seek((beat * 60) / (project()?.tempoBpm ?? 120)).catch(() => (seeking = null));
  }
  let followSig = "";
  let followTimer = 0;
  /** After "Clear": follow again only once the cursor moves (position in seconds at clearing). */
  let followHold: number | null = null;
  function holdFollow(): void {
    followHold = status.peek().positionSecs;
  }
  /**
   * Adjust the progression to the playhead: the chords of the piece up to the
   * point (the chord there and up to three before it) - new chords of one's own stay after it.
   */
  function followCursor(): void {
    if (!st.follow) return;
    if (boundClip()) {
      const beat = (status.peek().positionSecs * (project()?.tempoBpm ?? 120)) / 60;
      if (seeking && Math.abs(beat - seeking.beat) > 1e-3 && performance.now() < seeking.until) return;
      seeking = null;
      let i = -1;
      st.sketch.forEach((x, k) => {
        if ((x.startBeats ?? 0) <= beat + 1e-6) i = k;
      });
      const sig = `live|${i}|${st.sketch.length}`;
      if (i < 0 || (followIx === i && followSig === sig)) return;
      followIx = i;
      followSig = sig;
      if (st.current !== i) {
        st.current = i;
        st.candidate = null;
        renderSketch();
        renderCircle();
        clearTimeout(followTimer);
        followTimer = window.setTimeout(() => void loadSuggestions(), 200);
      }
      return;
    }
    const line = harmonyLine.peek();
    const p = project();
    if (line && p && !line.chords.length && st.sketch.some((x) => x.fixed)) {
      // the piece has no chords (any more, e.g. a new project): only one's own chords stay
      st.sketch = st.sketch.filter((x) => !x.fixed);
      st.current = null;
      followIx = -2;
      if (st.sketch.length) renderSketch();
      else void loadView();
      return;
    }
    if (!line || !line.chords.length || !p) return;
    if (line.key.tonic !== currentKey().tonic || line.key.minor !== currentKey().minor) return;
    const i = Math.max(0, chordIndexAt(line, (status.peek().positionSecs * p.tempoBpm) / 60));
    if (followHold !== null) {
      if (Math.abs(status.peek().positionSecs - followHold) < 0.02) return;
      followHold = null;
      followIx = -2;
    }
    const ctx = line.chords.slice(Math.max(0, i - 3), i + 1);
    const sig = `${i}|${ctx.map((c) => `${c.startBeats}:${c.name}`).join(",")}`;
    if (i === followIx && sig === followSig) return;
    followIx = i;
    followSig = sig;
    const fresh = st.sketch.filter((s) => !s.fixed && !s.seed);
    st.sketch = [
      ...ctx.map((c) => ({ chord: c.chord, name: c.name, roman: c.roman, function: c.function, role: c.role, diatonic: c.diatonic, fixed: true, startBeats: c.startBeats, lengthBeats: c.lengthBeats })),
      ...fresh,
    ];
    st.current = null;
    st.candidate = null;
    renderSketch();
    renderCircle();
    clearTimeout(followTimer);
    followTimer = window.setTimeout(() => void loadSuggestions(), 200);
  }

  function exampleRow(e: HarmonyExample): HTMLElement {
    const who = e.composer ? `${e.composer} – ` : "";
    const name = `${who}${e.title || t("(untitled)")}`;
    return h("div", { class: "hc-ex" },
      h("span", { class: "hc-ex-name", title: t("{title}, bar {bar}", { title: name, bar: e.bar }) }, name, h("em", {}, ` · ${t("Bar {bar}", { bar: e.bar })}`)),
      h("button", { class: "btn small ghost", title: t("Listen to this passage"), onclick: () => void backend.harmonyPlayExample(e.doc, e.start, e.end).catch((x) => notify(errorText(x), "error")) }, icon("play")),
      h("button", { class: "btn small ghost", title: t("Open the score at this spot in the \"Library\" window"), onclick: () => void openInLibrary(e.doc, [e.start, e.end]) }, icon("book"), t("Open")));
  }

  function suggestionRow(s: ChordSuggestion, rank: number, maxShare: number): HTMLElement {
    const k = ckey(s.chord);
    const lib = s.library;
    const isCand = !!st.candidate && same(st.candidate.chord, s.chord);
    const prevName = chordName(cur()?.name ?? "");
    const share = lib
      ? h("div", {
          class: "hc-share",
          title: lib.exact
            ? t("{count} of {total} continuations after {chord} in the library", { count: lib.count.toLocaleString(language()), total: lib.total.toLocaleString(language()), chord: prevName })
            : t("{count} of {total} continuations after {chord} in the library (counted as root position – there's too little data for this form)", { count: lib.count.toLocaleString(language()), total: lib.total.toLocaleString(language()), chord: prevName }),
        },
          h("i", { style: `width:${maxShare > 0 ? Math.max(2, (lib.share / maxShare) * 100) : 0}%` }),
          h("b", {}, `${pct(lib.share)} %`))
      : null;
    const m = s.mood ?? "hell";
    const row = h("div", { class: `hc-row${isCand ? " cand" : ""}` },
      h("span", { class: "hc-rank" },
        h("i", { class: `hc-mood m-${m}`, "data-mood": m, title: `${prevName} → ${chordName(s.name)}: ${moodLabel(m)} – ${MOODS.find((x) => x[0] === m)?.[2] ?? ""}` }),
        String(rank)),
      h("button", { class: "hc-pick", title: t("Hear the transition (double-click: add)"), onclick: () => tryChord(s), ondblclick: () => accept(s) },
        h("b", {}, chordName(s.name)),
        h("span", { class: "hc-fn" }, `${s.roman} · ${s.function}`),
        h("span", { class: "hc-why" }, s.reason, s.toKey ? h("em", {}, ` → ${s.toKey}`) : null)),
      share,
      lib && lib.examples.length
        ? h("button", { class: `btn small ghost hc-exbtn${st.expanded === k ? " on" : ""}`, title: t("Examples from the library"),
            onclick: () => { st.expanded = st.expanded === k ? null : k; renderSuggestions(); } }, `${t("{n} ex.", { n: lib.examples.length })} ${st.expanded === k ? "▴" : "▾"}`)
        : h("span"),
      h("button", { class: "btn small blue hc-plus", title: t("Into the track after the current chord"), onclick: () => accept(s) }, "+"),
    );
    if (st.expanded !== k || !lib) return row;
    return h("div", { class: "hc-rowwrap" }, row, h("div", { class: "hc-exlist" }, ...lib.examples.map(exampleRow)));
  }

  function renderSuggestions(): void {
    const r = st.result;
    if (r?.library) {
      const lib = r.library;
      const groups = lib.groups.length > 1
        ? h("span", { class: "seg mini hc-groups", title: t("Where the frequencies come from") },
            ...lib.groups.map((g) => {
              const count = g.scores.toLocaleString(language());
              const b = h("button", { class: `seg-btn${g.id === lib.group ? " on" : ""}`, title: currentKey().minor
                ? plural(g.scores, "{count} minor-key piece with a chord progression", "{count} minor-key pieces with chord progressions", { count })
                : plural(g.scores, "{count} major-key piece with a chord progression", "{count} major-key pieces with chord progressions", { count }),
                onclick: () => { st.group = g.id; void loadSuggestions(); } }, g.label);
              return b;
            }))
        : null;
      const libVars = { name: lib.name, count: lib.scores.toLocaleString(language()) };
      libLine.replaceChildren(
        h("span", { class: "muted" }, ` · ${currentKey().minor
          ? plural(lib.scores, "Frequency in \"{name}\" ({count} minor-key piece)", "Frequency in \"{name}\" ({count} minor-key pieces)", libVars)
          : plural(lib.scores, "Frequency in \"{name}\" ({count} major-key piece)", "Frequency in \"{name}\" ({count} major-key pieces)", libVars)}`),
        groups ?? "",
        r.hint ? h("span", { class: "muted" }, ` · ${r.hint}`) : "");
    } else if (r?.hint) {
      const reindex = r.reindex
        ? h("button", { class: "btn small blue", onclick: () => void backend.libraryReindex().then(() => notify(t("Library is being re-indexed – progress in the \"Library\" window"))).catch((e) => notify(errorText(e), "error")) }, t("Re-index"))
        : null;
      libLine.replaceChildren(h("span", { class: "muted" }, ` · ${r.hint}`), reindex ?? "");
    } else {
      libLine.replaceChildren();
    }
    const list = r?.suggestions ?? [];
    if (!list.length) {
      suggBox.replaceChildren(h("div", { class: "lib-empty" }, st.view ? t("No suggestions.") : "…"));
      return;
    }
    const ranked = list.slice().sort((a, b) => b.score - a.score);
    const rankOf = new Map(ranked.map((s, i) => [ckey(s.chord), i + 1]));
    const maxShare = Math.max(0, ...list.map((s) => s.library?.share ?? 0));
    const groups: Node[] = [];
    for (const [cat, label, hint] of CATEGORIES) {
      const items = ranked.filter((s) => s.category === cat);
      if (!items.length) continue;
      groups.push(h("div", { class: `hc-group ${cat}` }, h("div", { class: "hc-gtitle", title: hint }, label),
        ...items.map((s) => suggestionRow(s, rankOf.get(ckey(s.chord)) ?? 0, maxShare))));
    }
    suggBox.replaceChildren(...groups);
  }

  /** Chord progression with arrows in the mood's color (moods[i] leads into chords[i + 1]). */
  function moodSeq(chords: ChordInfo[], moods: Mood[], opt: { from?: boolean; shares?: Array<number | null> | null } = {}): Node[] {
    const out: Node[] = [];
    chords.forEach((s, i) => {
      if (i) {
        const m = moods[i - 1] ?? "hell";
        const sh = opt.shares?.[i - 1];
        const prev = chordName(chords[i - 1]!.name);
        // with a library: the transition probability right below the arrow
        out.push(h("i", { class: `hc-pto m-${m}${sh != null ? " has-pct" : ""}`, "data-mood": m, title: `${prev} → ${chordName(s.name)}: ${moodLabel(m)}${sh != null ? `\n${t("Library: {pct}% of continuations after {chord}", { pct: pct(sh), chord: prev })}` : ""}` },
          ...(sh != null ? [h("span", {}, "→"), h("small", { class: "hc-pct" }, `${pct(sh)} %`)] : ["→"])));
      }
      const from = i === 0 && opt.from;
      out.push(h("span", { class: `hc-pchip${from ? " from" : ""}`, title: `${chordName(s.name)} · ${s.roman} · ${s.function} – ${s.role}${from ? `\n${t("(current chord)")}` : ""}` }, h("b", {}, chordName(s.name)), h("span", {}, s.roman)));
    });
    return out;
  }

  /** Pin or release the overlay and redraw everything it shows. */
  function togglePin(o: Overlay, force?: boolean): void {
    st.pinned = force || !sameOverlay(st.pinned, o) ? o : null;
    renderPaths();
    renderCadences();
    renderCircle();
  }

  function showHover(o: Overlay | null): void {
    if (sameOverlay(hover, o) || (!hover && !o)) return;
    hover = o;
    renderCircle();
  }

  /** Chords of a path or cadence into the track after the current chord – they light up briefly. */
  function appendSteps(steps: ChordInfo[], what: string): void {
    if (!steps.length) {
      notify(t("The progression already ends that way – nothing to append."));
      return;
    }
    pinKey();
    st.candidate = null;
    flashFrom = curIndex() + 1;
    clearTimeout(flashTimer);
    flashTimer = window.setTimeout(() => {
      flashFrom = -1;
      renderSketch();
    }, 1600);
    void place(steps).then((ok) => {
      if (!ok) return;
      // the buttons sit far below – the progression comes into view with its new chords
      sketchBox.scrollIntoView({ block: "nearest", behavior: "smooth" });
      notify(plural(steps.length, "{what}: {n} chord into the track", "{what}: {n} chords into the track", { what }));
    });
  }

  function renderPaths(): void {
    const from = cur();
    pathFrom.textContent = from ? ` · ${t("from {chord}", { chord: chordName(from.name) })}` : "";
    const paths = st.result?.paths ?? [];
    if (!paths.length) {
      pathBox.replaceChildren(h("div", { class: "lib-empty" }, st.result ? t("No cadence within reach.") : "…"));
      return;
    }
    pathBox.replaceChildren(...paths.map((p) => {
      const o: Overlay = { kind: "path", id: pathId(p) };
      const pinned = sameOverlay(st.pinned, o);
      const libAvg = p.shares && p.shares.length ? p.shares.reduce<number>((a, x) => a + (x ?? 0), 0) / p.shares.length : null;
      const tip = `${p.longer ? t("{label} (longer path)", { label: p.label }) : p.label}: ${[chordName(from?.name ?? ""), ...p.steps.map((s) => chordName(s.name))].join(" → ")}`
        + `\n${t("Rating {score}", { score: p.score.toLocaleString(language()) })}${libAvg != null ? ` · ${t("Steps average {pct}% in the library", { pct: pct(libAvg) })}` : ""}`
        + `\n${t("Hover: show in the circle · Click: pin")}`;
      const row = h("div", { class: `hc-path${p.longer ? " longer" : ""}${pinned ? " on" : ""}`, title: tip },
        h("span", { class: "hc-plabel" }, p.longer ? t("longer") : p.label),
        h("span", { class: "hc-pseq" }, ...(from
          ? moodSeq([from, ...p.steps], p.moods, { from: true, shares: p.shares })
          : moodSeq(p.steps, p.moods.slice(1), { shares: p.shares?.slice(1) }))),
        h("span", { class: "hc-pbtns" },
          h("button", { class: "btn small ghost", title: t("Play from the current chord to the cadence and pin it in the circle"), onclick: (e: Event) => {
            e.stopPropagation();
            togglePin(o, true);
            void preview([...(from ? [from.chord] : []), ...p.steps.map((s) => s.chord)], st.barsPerChord);
          } }, icon("play")),
          h("button", { class: "btn small blue", title: t("These chords into the track after the current chord, in four parts"), onclick: (e: Event) => {
            e.stopPropagation();
            st.pinned = null;
            hover = null;
            appendSteps(p.steps, p.label);
          } }, "+")));
      row.addEventListener("mouseenter", () => showHover(o));
      row.addEventListener("mouseleave", () => showHover(null));
      row.addEventListener("click", () => togglePin(o));
      return row;
    }));
  }

  /** Cadence without its first chord, if the progression already ends on it. */
  function cadenceTail(steps: ChordInfo[]): ChordInfo[] {
    const last = cur();
    return last && steps[0] && same(last.chord, steps[0].chord) ? steps.slice(1) : steps;
  }

  function renderCadences(): void {
    const v = st.view;
    if (!v) return;
    cadBox.replaceChildren(...v.cadences.map((c) => {
      const o: Overlay = { kind: "cadence", id: c.id };
      const card = h("div", { class: `hc-cadcard${sameOverlay(st.pinned, o) ? " on" : ""}`, title: `${c.description}\n${c.steps.map((s) => `${chordName(s.name)} (${s.roman})`).join(" – ")}\n${t("Hover: show in the circle · Click: pin")}` },
        h("b", {}, c.name), h("span", { class: "hc-pseq" }, ...moodSeq(c.steps, c.moods ?? [])),
        h("div", {},
          h("button", { class: "btn small", title: t("Play and pin in the circle"), onclick: (e: Event) => {
            e.stopPropagation();
            togglePin(o, true);
            void preview(c.steps.map((s) => s.chord), st.barsPerChord);
          } }, icon("play")),
          h("button", { class: "btn small blue", title: t("Into the track after the current chord, in four parts"), onclick: (e: Event) => {
            e.stopPropagation();
            st.pinned = o;
            appendSteps(cadenceTail(c.steps), c.name);
          } }, t("+ Append"))));
      card.addEventListener("mouseenter", () => showHover(o));
      card.addEventListener("mouseleave", () => showHover(null));
      card.addEventListener("click", () => togglePin(o));
      return card;
    }));
  }

  function renderAll(): void {
    renderCircle();
    renderSketch();
    renderSuggestions();
    renderPaths();
    renderMelody();
  }

  let melSig = "";
  function renderMelodyTracks(): void {
    const all = melodyTracks();
    const auto = melodyTrackId();
    const sig = `${all.map((x) => `${x.id}:${x.name}`).join(",")}|${st.melodyTrack}|${auto}`;
    if (sig === melSig && melSel.childElementCount) return;
    melSig = sig;
    const autoName = all.find((x) => x.id === auto)?.name;
    melSel.replaceChildren(
      h("option", { value: "auto" }, autoName ? t("Automatic ({track})", { track: autoName }) : t("Automatic")),
      ...all.map((x) => h("option", { value: String(x.id) }, x.name)));
    melSel.value = st.melodyTrack != null && all.some((x) => x.id === st.melodyTrack) ? String(st.melodyTrack) : "auto";
  }

  function renderMelody(): void {
    renderMelodyTracks();
    const id = melodyTrackId();
    const v = melody && melody.trackId === id ? melody : null;
    const k = currentKey();
    const keys = (v?.keys ?? []).map((c) =>
      h("button", {
        class: `hc-chip hc-mkey${c.tonic === k.tonic && c.minor === k.minor ? " on" : ""}`,
        title: t("{key} fits the melody's notes to {pct} % – click: work in this key", { key: keyName(c), pct: pct(c.fit) }),
        onclick: () => useKey(c),
      }, h("b", {}, keyName(c)), h("span", {}, `${pct(c.fit)} %`)));
    const info: string[] = [];
    if (v?.pentatonic) info.push(t("pentatonic – five notes carry the line, many chords fit"));
    if (v && v.outOfKey > 0) info.push(plural(v.outOfKey, "a note outside the key: {notes}", "{n} notes outside the key: {notes}", { notes: v.foreign.map((n) => chordName(n)).join(", ") }));
    if (v && v.windows.length) info.push(t("modulates: {path}", { path: v.windows.map((w) => t("bars {from}–{to} {key}", { from: w.fromBar, to: w.toBar, key: keyName(w.key) })).join(" → ") }));
    renderSound();
    melodyBox.replaceChildren(
      h("div", { class: "hc-title" }, t("Harmony for the melody"), h("span", { class: "muted" }, ` – ${t("its key and chords that carry it, in a sound of their own")}`)),
      h("div", { class: "hc-mel-row" }, field(t("Melody"), melSel), field(t("Style"), styleSeg), field(t("Sound"), soundSel)),
      id == null
        ? h("div", { class: "hint" }, t("No melody yet – play or write one into an instrument track."))
        : melodyError
          ? h("div", { class: "hint" }, melodyError)
          : h("div", { class: "hc-mel-keys" }, h("span", { class: "muted" }, t("Key of the melody:")), ...keys),
      ...(info.length ? [h("div", { class: "hint hc-mel-info" }, info.join(" · "))] : []),
      h("div", { class: "hc-actions" },
        h("button", {
          class: "btn small blue hc-accompany", disabled: !v,
          title: t("Finds chords that carry the melody – one per chord length (Duration above), in the chosen style, closing with a cadence – and writes them into the chord track in the chosen sound (one undo step); then the progression below edits them"),
          onclick: () => void accompanyMelody(),
        }, t("Generate harmony"))));
    void loadFits();
  }

  /** For the picked chord of a live progression: which chords fit the melody there. */
  let fitSeq = 0;
  let fitSig = "";
  async function loadFits(): Promise<void> {
    const id = melodyTrackId();
    const c = cur();
    if (id == null || !melody || !boundClip() || !c || c.startBeats == null) {
      fitSig = "";
      fitsBox.replaceChildren();
      return;
    }
    const start = c.startBeats;
    const len = Math.max(0.5, nextStart(c) - start);
    const k = currentKey();
    const sig = `${id}|${melSeq}|${start}|${len}|${c.chordId}|${c.name}|${k.tonic}${k.minor}|${st.style}`;
    if (sig === fitSig) return;
    fitSig = sig;
    const seq = ++fitSeq;
    try {
      const fits = await backend.melodyFit(id, null, k, st.style, start, len);
      if (seq !== fitSeq) return;
      renderFits(fits.filter((f) => f.fit > 0).slice(0, 5), c);
    } catch {
      fitsBox.replaceChildren();
    }
  }

  function renderFits(fits: FitChord[], c: ChordInfo): void {
    if (!fits.length) {
      fitsBox.replaceChildren();
      return;
    }
    fitsBox.replaceChildren(
      h("span", { class: "muted", title: t("Chords of the style that carry the melody under the picked chord, best first") }, t("Fits the melody here:")),
      ...fits.map((f) => h("button", {
        class: `hc-chip hc-fit${same(f.chord, c.chord) ? " on" : ""}`,
        title: t("{chord} carries {pct} % of the melody here – click: listen, double-click: put it in instead of {current}", { chord: chordName(f.name), pct: pct(Math.max(0, f.fit)), current: chordName(c.name) }),
        // only listening: a candidate in the progression would move this row under the second click
        onclick: () => {
          const prev = st.sketch[curIndex() - 1]?.chord;
          void preview(prev ? [prev, f.chord] : [f.chord], 0.5);
        },
        ondblclick: () => void replaceCurrent(f),
      }, h("b", {}, chordName(f.name)), h("span", {}, f.roman), h("em", {}, `${pct(Math.max(0, f.fit))} %`))));
  }

  // ------------------------------------------------------------ Lifecycle

  let lastSnap: Snapshot | null = null;
  let timer = 0;
  let melTimer = 0;
  renderSketch();
  renderCircle();
  void loadView();
  void loadMelody();
  // Load the chord progression of the piece; the progression follows the playhead
  watchHarmonyLine();
  harmonyKey.value = st.keyChoice;
  effect(() => {
    status.value;
    harmonyLine.value;
    followCursor();
  });
  // Bound clip: the progression is its chord units – whatever changes in the track shows up here
  let boundKey = "";
  let boundSig = "";
  let pendingTimer = 0;
  const syncBound = () => {
    const b = boundClip();
    const line = harmonyLine.peek();
    if (!b || !line) {
      if (boundKey) {
        boundKey = "";
        boundSig = "";
        st.sketch = [];
        st.current = null;
        followIx = -2;
        void loadView();
      }
      return;
    }
    const items: SketchItem[] = line.groups
      .filter((g) => g.trackId === b.trackId && g.clipId === b.clipId && g.info)
      .map((g) => ({ ...g.info!, fixed: true, startBeats: g.startBeats, lengthBeats: g.lengthBeats, chordId: g.chordId }));
    // chords just written: keep showing them until the harmony line has them too
    if (pendingChord != null && !items.some((x) => x.chordId === pendingChord)) {
      const wait = pendingUntil - performance.now();
      if (wait > 0) {
        // look again once the wait is over (an undo may have taken the chord away)
        clearTimeout(pendingTimer);
        pendingTimer = window.setTimeout(syncBound, wait + 20);
        return;
      }
      pendingChord = null;
      awaiting = null;
    }
    if (awaiting && awaiting.clipId === b.clipId) awaiting = null;
    // a chord selected in the timeline becomes the current one
    const clip = findClip(project(), b)?.clip;
    const ns = noteSel.peek();
    let picked: number | null = null;
    if (clip?.source.type === "notes" && ns?.clipId === b.clipId && ns.keys.length) {
      const keys = new Set(ns.keys);
      const ids = new Set(clip.source.notes.filter((n) => keys.has(noteKey(n))).map((n) => n.chord ?? 0));
      if (ids.size === 1 && !ids.has(0)) picked = [...ids][0]!;
    }
    const key = `${b.trackId}:${b.clipId}`;
    const sig = `${items.map((x) => `${x.chordId}@${x.startBeats}:${x.name}`).join(",")}|${pendingChord ?? ""}|${picked ?? ""}`;
    if (key === boundKey && sig === boundSig) return;
    const wasId = key === boundKey ? cur()?.chordId : undefined;
    boundKey = key;
    st.sketch = items;
    const want = pendingChord ?? picked ?? wasId;
    const at = want != null ? items.findIndex((x) => x.chordId === want) : -1;
    if (pendingChord != null && at >= 0) pendingChord = null;
    st.current = at >= 0 ? at : items.length - 1;
    boundSig = `${items.map((x) => `${x.chordId}@${x.startBeats}:${x.name}`).join(",")}|${pendingChord ?? ""}|${picked ?? ""}`;
    st.candidate = null;
    renderSketch();
    renderCircle();
    clearTimeout(followTimer);
    followTimer = window.setTimeout(() => void loadSuggestions(), 120);
  };
  effect(() => {
    harmonyLine.value;
    selection.value;
    noteSel.value;
    syncBound();
    renderSketch();
  });
  // the playhead in another chord clip of the chord track: the progression is that one now
  effect(() => {
    status.value;
    const b = boundClip();
    if ((b ? `${b.trackId}:${b.clipId}` : "") !== boundKey) {
      syncBound();
      renderSketch();
    }
  });
  // Working in the window: show the harmony band in the timeline
  let leaveTimer = 0;
  const focusOn = () => {
    clearTimeout(leaveTimer);
    harmonyFocus.value = true;
  };
  const focusOff = () => {
    clearTimeout(leaveTimer);
    leaveTimer = window.setTimeout(() => {
      if (!el.matches(":hover") && !el.contains(document.activeElement)) harmonyFocus.value = false;
    }, 500);
  };
  el.addEventListener("pointerenter", focusOn);
  el.addEventListener("focusin", focusOn);
  el.addEventListener("pointerleave", focusOff);
  el.addEventListener("focusout", focusOff);
  // Library loaded or re-indexed: catch up on frequencies
  onLibrary = () => {
    if (st.view) void loadSuggestions();
  };
  if (!libraryListening) {
    libraryListening = true;
    let lastLib: string | null = null;
    let lastChords = "";
    backend.onLibraryChanged((i) => {
      const sig = JSON.stringify(i.chordScores);
      if (i.id !== lastLib || sig !== lastChords) {
        lastLib = i.id;
        lastChords = sig;
        onLibrary();
      }
    });
  }

  return {
    el,
    update() {
      const snap = snapshot.peek();
      renderTargets();
      renderMelodyTracks();
      renderSound();
      if (snap !== lastSnap) {
        const first = lastSnap === null;
        lastSnap = snap;
        // the melody's key follows its notes (throttled like the estimate)
        if (!first) {
          clearTimeout(melTimer);
          melTimer = window.setTimeout(() => void loadMelody(), 600);
        }
        // Estimated key follows the notes (throttled, editing produces many snapshots)
        if (!first && !st.keyChoice) {
          clearTimeout(timer);
          timer = window.setTimeout(() => void loadView(), 600);
        }
      }
    },
  };
}
