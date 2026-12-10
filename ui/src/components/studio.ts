// Harmony Studio: a view of the whole window for melody and harmony only. On top the melody
// in a time line (its notes colored by whether the chord under them carries them), right below
// it the harmony – the chords of the chord track as blocks as long as they sound – and the
// other tracks only when switched on.
//
// Putting a chord in: hovering over the harmony line suggests chords for that spot – what fits
// the melody there and follows the chord before – and a click there opens the whole circle of
// fifths; resting on a suggestion or a cell lets you hear it. The first click picks the chord,
// the second click (further right) sets how long it lasts, on the chosen grid (bar, beat …
// free) or with Shift freely. A chord block can be dragged somewhere else, its right edge
// makes it longer or shorter, its length can be typed too (any value), a double-click picks
// another chord for its place, Delete takes it out. Whatever lay there gives way; nothing else
// moves, so every chord stays under the part of the melody it belongs to (studiomath.ts).
// Every change is one undo step and shows up in the timeline as well.
//
// The melody can be changed right here: notes moved (up and down: another pitch), made longer
// or shorter, added with a double-click, removed with Delete.
//
// Listening: one click plays melody and harmony together – only them, with the instruments
// switched on here. Each row has a speaker that silences it in the studio only; the project
// stays as it is (the core plays through a mask, see `setListen`).
//
// "Generate harmony" writes chords for the whole melody (style and chord length in the bar) in
// the chosen sound, as the Harmony window does.

import { backend } from "../bridge.js";
import { seekBeats, togglePlay } from "../actions.js";
import { h, icon } from "../dom.js";
import { harmonyKey, harmonyLine, watchHarmonyLine } from "../harmonyline.js";
import { language, plural, t } from "../i18n.js";
import { effect, signal } from "../signals.js";
import { chordName } from "../spelling.js";
import { act, notify, project, run, selection, snapshot, status } from "../store.js";
import { FINEST, type LaneChord, type LaneClip, chordAt, chordsBefore, laneChords, parseBeats, placeChord, rankSuggestions, removeChordAt, snapEnd, snapStart, voicesFor, voicesOf } from "../studiomath.js";
import type { AccompanyStyle, Chord, ChordInfo, ChordLayer, CircleCell, Command, KeySpec, LayerRole, Note, Ornament, Project, Track } from "../types.js";

// ---------------------------------------------------------------- Open or closed

const OPEN_KEY = "klangwelt.studio";
const OTHERS_KEY = "klangwelt.studio.andere";
const GRID_KEY = "klangwelt.studio.raster";

function stored(key: string): boolean {
  try {
    return localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}
function store(key: string, on: boolean): void {
  try {
    if (on) localStorage.setItem(key, "1");
    else localStorage.removeItem(key);
  } catch {
    // storage blocked: until the page is closed
  }
}
function storedText(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function storeText(key: string, v: string): void {
  try {
    localStorage.setItem(key, v);
  } catch {
    // storage blocked: until the page is closed
  }
}

/** The Harmony Studio covers the windows (a setting of this device). */
export const studioOpen = signal(stored(OPEN_KEY));
export function setStudioOpen(on: boolean): void {
  studioOpen.value = on;
  store(OPEN_KEY, on);
}

// ---------------------------------------------------------------- Tracks and chords

/** The chord track (core: harmony.rs, is_chord_track). */
const isChordTrackName = (name: string) => ["Akkorde", "Chords", t("Chords")].includes(name);
const pitched = (tr: Track) => tr.kind === "instrument" && tr.instrument?.kind !== "drums";

function chordTrackOf(p: Project | null): Track | undefined {
  return p?.tracks.find((tr) => isChordTrackName(tr.name) && pitched(tr));
}

function melodyTracksOf(p: Project | null): Track[] {
  // chord layers play the chords – they are no melody
  return (p?.tracks ?? []).filter((tr) => pitched(tr) && !isChordTrackName(tr.name) && !tr.layer && tr.clips.some((c) => c.source.type === "notes" && c.source.notes.length > 0));
}

function laneClipsOf(tr: Track | undefined): LaneClip[] {
  return (tr?.clips ?? []).flatMap((c) => (c.source.type === "notes" ? [{ id: c.id, startBeats: c.startBeats, lengthBeats: c.source.lengthBeats, notes: c.source.notes }] : []));
}

const ckey = (c: Chord) => `${c.root}|${c.quality}|${c.bass ?? ""}`;
const unitKey = (u: { clipId: number; chordId: number }) => `${u.clipId}|${u.chordId}`;

/** Color family of a chord by its function: tonic, subdominant, dominant, other. */
function family(info: ChordInfo | null | undefined): string {
  const f = info?.function ?? "";
  if (/^D|^\(D/.test(f) || f.startsWith("DD")) return "dom";
  if (/^S|^s/.test(f)) return "sub";
  if (/^T|^t/.test(f)) return "ton";
  return "other";
}

const MAJOR = ["C", "Des", "D", "Es", "E", "F", "Fis", "G", "As", "A", "B", "H"];
const MINOR = ["c", "cis", "d", "es", "e", "f", "fis", "g", "gis", "a", "b", "h"];
const keyLabel = (k: KeySpec) => chordName(k.minor ? MINOR[k.tonic]! : MAJOR[k.tonic]!) + " " + (k.minor ? t("minor") : t("major"));

const STYLES: Array<[AccompanyStyle, string, string]> = [
  ["einfach", t("Simple"), t("I, IV, V, vi – like a folk song")],
  ["pop", t("Pop"), t("The pop loops: I, V, vi, IV, ii, iii")],
  ["choral", t("Chorale"), t("Every degree, the dominant seventh, secondary dominants")],
  ["jazz", t("Jazz"), t("Seventh chords, ii–V, secondary dominants")],
];

/** Sounds for the harmony (core: harmony.rs, HARMONY_SOUNDS). */
const SOUNDS: Array<[string, string]> = [
  ["pad", t("Pad")],
  ["streicher", t("Strings")],
  ["chor", t("Choir")],
  ["ozean", t("Ocean")],
  ["nebel", t("Mist")],
  ["orgel", t("Organ")],
  ["zupf", t("Plucked")],
];

/** Further sounds for chord layers (core: harmony.rs, LAYER_SOUNDS). */
const LAYER_SOUNDS: Array<[string, string]> = [
  ["bass", t("Bass")],
  ["subbass", t("Sub bass")],
  ["harfe", t("Harp")],
  ["cembalo", t("Harpsichord")],
  ["horn", t("Horn")],
  ["floete", t("Flute")],
  ["klarinette", t("Clarinet")],
];

/** The starting point of each sound in its character field – which one a track has. */
const SOUND_PRESET: Record<string, string> = {
  pad: "Wärme", streicher: "Streicher", chor: "Chor", ozean: "Ozean", nebel: "Nebel", orgel: "Flöten", zupf: "Warm",
  bass: "Finger", subbass: "Sub-Bass", harfe: "Harfe", cembalo: "8′", horn: "Horn", floete: "Flöte", klarinette: "Klarinette",
};

/** What a layer plays of every chord (core: layers.rs, LayerRole). */
const ROLES: Array<[LayerRole, string, string]> = [
  ["chord", t("Chord"), t("The whole chord, as written")],
  ["bass", t("Bass"), t("Its lowest note")],
  ["top", t("Top voice"), t("Its highest note")],
  ["inner", t("Inner voices"), t("The notes between the lowest and the highest")],
  ["arpeggio", t("Arpeggio"), t("Its notes one after another, up and down again")],
];

/** Coloraturas for a layer's voices (core: layers.rs, Ornament). */
const ORNAMENTS: Array<[Ornament, string, string]> = [
  ["none", t("None"), t("The notes as they are")],
  ["grace", t("Grace note"), t("The step above, short, on the beat – then the note")],
  ["mordent", t("Mordent"), t("Note, the step above, note – a quick flick at the start")],
  ["turn", t("Turn"), t("The step above, the note, the step below, the note")],
  ["trill", t("Trill"), t("Note and the step above in quick turns – then held")],
  ["run", t("Run"), t("Held, then stepwise into the voice's note of the next chord")],
];

const STEPS: Array<[number, string]> = [[0.25, t("Sixteenths")], [1 / 3, t("Triplets")], [0.5, t("Eighths")], [1, t("Quarters")]];

/** Where chords begin and end when set or dragged ("bar": the bar of the piece). */
const GRIDS: Array<[string, string]> = [["bar", t("Bars")], ["1", t("Quarters")], ["0.5", t("Eighths")], ["t", t("Triplets")], ["0.25", t("Sixteenths")], ["free", t("Free")]];

/** Melody notes: their start and length on the sixteenth (Shift: free). */
const NOTE_STEP = 0.25;

/** Instruments to add with one click: sound, part of the chords, octave. */
const LAYER_PRESETS: Array<{ sound: string; role: LayerRole; octave: number; name: string }> = [
  { sound: "bass", role: "bass", octave: -1, name: t("Bass") },
  { sound: "streicher", role: "chord", octave: 0, name: t("Strings") },
  { sound: "harfe", role: "arpeggio", octave: 0, name: t("Harp arpeggio") },
  { sound: "floete", role: "top", octave: 1, name: t("Flute on top") },
  { sound: "horn", role: "inner", octave: 0, name: t("Horns inside") },
  { sound: "chor", role: "chord", octave: 0, name: t("Choir") },
];

const isLayerOf = (tr: Track, ct: Track | undefined) => !!ct && !!tr.layer && tr.layer.of === ct.id;
const octaveText = (o: number) => (o === 0 ? "" : o > 0 ? t("+{n} oct.", { n: o }) : t("−{n} oct.", { n: -o }));

/** What a layer plays, short: "Bass · −1 oct. · Run". */
function layerSummary(l: ChordLayer): string {
  const parts = [ROLES.find((r) => r[0] === l.role)?.[1] ?? l.role, octaveText(l.octave)];
  if (l.role === "arpeggio") parts.push(STEPS.find((s) => Math.abs(s[0] - l.step) < 1e-3)?.[1] ?? "");
  else if (l.ornament !== "none") parts.push(ORNAMENTS.find((o) => o[0] === l.ornament)?.[1] ?? "");
  return parts.filter(Boolean).join(" · ");
}

/** Length of a span in beats, readable: "3 beats", "1 bar 2 beats". */
function spanText(beats: number, bpb: number): string {
  const bars = Math.floor(beats / bpb + 1e-6);
  const rest = Math.round((beats - bars * bpb) * 100) / 100;
  const parts: string[] = [];
  if (bars) parts.push(plural(bars, "{n} bar", "{n} bars"));
  if (rest > 1e-6) parts.push(plural(rest, "{n} beat", "{n} beats", { n: rest.toLocaleString(language()) }));
  return parts.join(" ");
}

// ---------------------------------------------------------------- Layout

const LABEL_W = 168;
const MEL_H = 160;
const CHORD_H = 58;
const OTHER_H = 30;
const LAYER_H = 46;
const MIN_PPB = 6;
const MAX_PPB = 160;

interface Suggestion {
  chord: Chord;
  info: ChordInfo;
  fit: number | null;
  follow: number | null;
}

type Mode =
  | { kind: "idle" }
  /** first click done: the chord is picked, the second click sets its end */
  | { kind: "sizing"; chord: Chord; info: ChordInfo; start: number; replace: LaneChord | null }
  | { kind: "drag"; what: "move" | "resize"; unit: LaneChord; grab: number; start: number; end: number; moved: boolean };

class Studio extends HTMLElement {
  #ppb = 28;
  #melodyChoice: number | null = null;
  #style: AccompanyStyle = "pop";
  #sound = "pad";
  #chordLen = 0;
  #others = stored(OTHERS_KEY);
  #mode: Mode = { kind: "idle" };
  #selected: { clipId: number; chordId: number } | null = null;
  #lane: LaneChord[] = [];
  #names = new Map<string, ChordInfo>();
  #circle: { key: string; cells: CircleCell[] } | null = null;
  #sugCache = new Map<string, Suggestion[]>();
  #hoverTimer = 0;
  #hideTimer = 0;
  #popAt: { start: number; unit: LaneChord | null; pinned: boolean } | null = null;
  #lastDown: { key: string; at: number } | null = null;
  #hearTimer = 0;
  #gridKey = storedText(GRID_KEY) ?? "1";
  /** Tracks silent in the studio (its speakers; the project stays as it is). */
  #off = new Set<number>();
  /** Playing melody and harmony only (started with the play button; ends when playback stops). */
  #focus: { since: number; played: boolean } | null = null;
  #listenSent = "";
  #playSig = "";
  /** The picked melody note – where it is, so it is found again after the core sorted the notes. */
  #melPick: { clipId: number; at: number; pitch: number } | null = null;
  /** Rows of the melody lane: lowest and highest pitch shown, height of a semitone. */
  #melGeo = { lo: 60, hi: 72, rowH: 8 };
  #noteDrag: {
    trackId: number; clipId: number; clipStart: number; at: number; pitch: number; len: number;
    mode: "move" | "len"; x0: number; y0: number; el: HTMLElement;
    dBeats: number; dPitch: number; newLen: number; moved: boolean;
  } | null = null;
  #lastNoteLen = 1;

  // elements
  #bar = h("div", { class: "st-bar" });
  #scroll = h("div", { class: "st-scroll" });
  #canvas = h("div", { class: "st-canvas" });
  #ruler = h("div", { class: "st-ruler" });
  #melLane = h("div", { class: "st-lane st-melody" });
  #chordLane = h("div", { class: "st-lane st-chords" });
  #othersBox = h("div", { class: "st-others" });
  #layersBox = h("div", { class: "st-layers" });
  #layerEd = h("div", { class: "st-pop st-layer-ed", hidden: true });
  /** The track whose sound and part the editor shows. */
  #editing: number | null = null;
  #gainDrag = false;
  #ghost = h("div", { class: "st-ghost", hidden: true });
  #pop = h("div", { class: "st-pop", hidden: true });
  #playhead = h("div", { class: "st-playhead" });
  #melSel = h("select", { class: "hc-select st-melody-sel", title: t("The melody to accompany: its notes decide the key and the chords") }) as HTMLSelectElement;
  #keySel = h("select", { class: "hc-select st-key", title: t("Key of the harmony – automatic: from the notes") }) as HTMLSelectElement;
  #styleSeg = h("div", { class: "seg mini st-style", title: t("How rich the chords for the melody get") });
  #lenSel = h("select", { class: "hc-select st-len", title: t("How long each generated chord lasts") }) as HTMLSelectElement;
  #soundSel = h("select", { class: "hc-select st-sound", title: t("Sound of the chord track for generated chords and a new chord track") }) as HTMLSelectElement;
  #othersBox2 = h("input", { type: "checkbox", class: "st-others-box" }) as HTMLInputElement;
  #empty = h("div", { class: "st-empty", hidden: true });
  #playBtn = h("button", { class: "btn small st-play" }) as HTMLButtonElement;
  #gridSel = h("select", { class: "hc-select st-grid", title: t("Where chords begin and end when you set or drag them – with Shift: free") }) as HTMLSelectElement;
  #lenBox = h("label", { class: "st-field st-chord-len", hidden: true });
  #lenName = h("b", { class: "st-chord-len-name" });
  #lenIn = h("input", { type: "text", inputmode: "decimal", class: "st-len-in", title: t("How long the picked chord lasts, in beats – any value, e.g. 1.5 or 2/3; Enter sets it") }) as HTMLInputElement;

  connectedCallback(): void {
    if (this.childElementCount) return;
    this.#build();
    effect(() => {
      const open = studioOpen.value;
      this.hidden = !open;
      document.body.classList.toggle("studio-open", open);
      if (open) {
        watchHarmonyLine();
        this.#render();
      } else {
        this.#closePop();
        this.#focus = null;
        void this.#syncListen();
      }
    });
    effect(() => {
      snapshot.value;
      harmonyLine.value;
      this.#sugCache.clear();
      if (studioOpen.peek()) this.#render();
    });
    effect(() => {
      const playing = status.value.playing;
      // melody and harmony only: until playback stops (or never started)
      const f = this.#focus;
      if (f && playing) f.played = true;
      if (f && !playing && (f.played || performance.now() - f.since > 3000)) {
        this.#focus = null;
        void this.#syncListen();
      }
      if (studioOpen.peek()) {
        this.#placePlayhead();
        this.#renderPlay();
      }
    });
    window.addEventListener("keydown", (e) => this.#onKey(e), true);
  }

  // ------------------------------------------------------------ Building

  #build(): void {
    const back = h("button", { class: "btn small st-back", title: t("Back to all tracks and windows") }, icon("back"), t("All tracks"));
    back.addEventListener("click", () => setStudioOpen(false));
    this.#melSel.addEventListener("change", () => {
      this.#melodyChoice = this.#melSel.value === "auto" ? null : Number(this.#melSel.value);
      this.#sugCache.clear();
      this.#render();
    });
    this.#keySel.addEventListener("change", () => {
      const v = this.#keySel.value;
      harmonyKey.value = v === "auto" ? null : { tonic: Number(v.slice(1)), minor: v[0] === "m" };
    });
    for (const [s, label, tip] of STYLES) {
      const b = h("button", { class: `seg-btn${this.#style === s ? " on" : ""}`, title: tip }, label);
      b.dataset.style = s;
      b.addEventListener("click", () => {
        this.#style = s;
        for (const x of this.#styleSeg.children) x.classList.toggle("on", (x as HTMLElement).dataset.style === s);
        this.#sugCache.clear();
      });
      this.#styleSeg.append(b);
    }
    for (const [v, label] of SOUNDS) this.#soundSel.append(h("option", { value: v }, label));
    this.#soundSel.value = this.#sound;
    this.#soundSel.addEventListener("change", () => (this.#sound = this.#soundSel.value));
    const gen = h("button", { class: "btn small primary st-generate", title: t("Chords for the whole melody, in the style, chord length and sound chosen here – one undo step") }, icon("sparkle"), t("Generate harmony"));
    gen.addEventListener("click", () => void this.#generate());
    this.#othersBox2.checked = this.#others;
    this.#othersBox2.addEventListener("change", () => {
      this.#others = this.#othersBox2.checked;
      store(OTHERS_KEY, this.#others);
      this.#render();
    });
    const others = h("label", { class: "st-others-toggle", title: t("Show the other tracks below the harmony") }, this.#othersBox2, t("Other tracks"));
    const zoom = (f: number) => {
      const mid = this.#scroll.scrollLeft + this.#scroll.clientWidth / 2 - LABEL_W;
      const beat = mid / this.#ppb;
      this.#ppb = Math.max(MIN_PPB, Math.min(MAX_PPB, this.#ppb * f));
      this.#render();
      this.#scroll.scrollLeft = beat * this.#ppb - this.#scroll.clientWidth / 2 + LABEL_W;
    };
    const zOut = h("button", { class: "btn icon small st-zoom-out", title: t("Zoom out") }, "−");
    const zIn = h("button", { class: "btn icon small st-zoom-in", title: t("Zoom in") }, "+");
    zOut.addEventListener("click", () => zoom(1 / 1.25));
    zIn.addEventListener("click", () => zoom(1.25));
    const field = (label: string, el: HTMLElement) => h("label", { class: "st-field" }, h("span", {}, label), el);
    // one click: melody and harmony together
    this.#playBtn.addEventListener("click", () => void this.#playTogether());
    this.#renderPlay();
    // the grid for chords, and the exact length of the picked one
    for (const [v, label] of GRIDS) this.#gridSel.append(h("option", { value: v }, label));
    if (!GRIDS.some(([v]) => v === this.#gridKey)) this.#gridKey = "1";
    this.#gridSel.value = this.#gridKey;
    this.#gridSel.addEventListener("change", () => {
      this.#gridKey = this.#gridSel.value;
      storeText(GRID_KEY, this.#gridKey);
    });
    this.#lenIn.addEventListener("change", () => this.#applyLength());
    this.#lenIn.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        this.#lenIn.blur();
      } else if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        this.#renderLenField(true);
        this.#lenIn.blur();
      }
    });
    this.#lenBox.append(this.#lenName, this.#lenIn, h("span", {}, t("beats")));
    this.#bar.append(
      back,
      h("div", { class: "st-title" }, icon("fifths"), t("Harmony Studio")),
      this.#playBtn,
      field(t("Melody"), this.#melSel),
      field(t("Key"), this.#keySel),
      h("div", { class: "st-sep" }),
      this.#styleSeg,
      field(t("Chord length"), this.#lenSel),
      field(t("Sound"), this.#soundSel),
      gen,
      h("div", { class: "st-sep" }),
      field(t("Grid"), this.#gridSel),
      this.#lenBox,
      h("div", { class: "st-gap" }),
      others,
      zOut,
      zIn,
    );
    this.#scroll.addEventListener("wheel", (e) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      zoom(e.deltaY < 0 ? 1.15 : 1 / 1.15);
    }, { passive: false });
    this.#ruler.addEventListener("pointerdown", (e) => seekBeats(this.#beatAt(e.clientX)));
    this.#chordLane.addEventListener("pointermove", (e) => this.#laneMove(e));
    this.#chordLane.addEventListener("pointerdown", (e) => this.#laneDown(e));
    this.#chordLane.addEventListener("pointerleave", () => this.#laneLeave());
    this.#chordLane.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      this.#cancel();
    });
    this.#pop.addEventListener("pointerenter", () => clearTimeout(this.#hideTimer));
    this.#pop.addEventListener("pointerleave", () => this.#laneLeave());
    this.#melLane.addEventListener("pointerdown", (e) => this.#melDown(e));
    this.#melLane.addEventListener("dblclick", (e) => this.#melDouble(e));
    this.#melLane.addEventListener("pointermove", (e) => {
      const el = (e.target as HTMLElement).closest(".st-note") as HTMLElement | null;
      if (el && !this.#noteDrag) el.classList.toggle("edge", this.#noteEdge(el, e.clientX));
    });
    window.addEventListener("pointermove", (e) => this.#dragMove(e));
    window.addEventListener("pointerup", (e) => this.#dragEnd(e));
    this.#canvas.append(this.#ruler, this.#melLane, this.#chordLane, this.#layersBox, this.#othersBox, this.#playhead, this.#pop, this.#layerEd);
    // a click elsewhere closes the layer editor
    this.addEventListener("pointerdown", (e) => {
      if (this.#editing != null && !(e.target as Element).closest(".st-layer-ed, .st-edit-label")) this.#closeEditor();
    }, true);
    this.#chordLane.append(this.#ghost);
    this.#scroll.append(this.#canvas, this.#empty);
    this.append(this.#bar, this.#scroll);
  }

  // ------------------------------------------------------------ Data

  #key(): KeySpec {
    return harmonyKey.peek() ?? harmonyLine.peek()?.key ?? { tonic: 0, minor: false };
  }

  #bpb(): number {
    return Math.max(1, project()?.beatsPerBar ?? 4);
  }

  #melodyTrack(p: Project | null): Track | undefined {
    const all = melodyTracksOf(p);
    if (this.#melodyChoice != null) {
      const m = all.find((tr) => tr.id === this.#melodyChoice);
      if (m) return m;
    }
    const sel = selection.peek();
    return all.find((tr) => tr.id === sel?.trackId) ?? [...all].sort((a, b) => noteCount(b) - noteCount(a))[0];
  }

  /** End of the piece (beats): the last clip, at least 16 bars, and room to go on. */
  #totalBeats(p: Project): number {
    let end = 0;
    for (const tr of p.tracks) for (const c of tr.clips) end = Math.max(end, c.startBeats + (c.source.type === "notes" ? c.source.lengthBeats : (c.source.durationSecs * p.tempoBpm) / 60));
    const bpb = this.#bpb();
    return Math.max(16 * bpb, Math.ceil(end / bpb) * bpb + 8 * bpb);
  }

  #x(beat: number): number {
    return LABEL_W + beat * this.#ppb;
  }

  #beatAt(clientX: number): number {
    const r = this.#canvas.getBoundingClientRect();
    return Math.max(0, (clientX - r.left - LABEL_W) / this.#ppb);
  }

  /** Step for setting and dragging chords (beats): the chosen grid; with Shift free. */
  #grid(e: { shiftKey: boolean }): number {
    if (e.shiftKey || this.#gridKey === "free") return FINEST;
    if (this.#gridKey === "bar") return this.#bpb();
    if (this.#gridKey === "t") return 1 / 3;
    return Number(this.#gridKey) || 1;
  }

  /** How close (beats) a new chord is pulled to the end of the one before it. */
  #magnet(): number {
    return 8 / this.#ppb;
  }

  // ------------------------------------------------------------ Rendering

  #render(): void {
    const p = project();
    if (!p || this.hidden) return;
    const bpb = this.#bpb();
    const total = this.#totalBeats(p);
    const width = this.#x(total) + 40;
    this.#canvas.style.width = `${width}px`;
    const ct = chordTrackOf(p);
    const mel = this.#melodyTrack(p);
    this.#lane = laneChords(laneClipsOf(ct));
    this.#names = new Map((harmonyLine.peek()?.groups ?? []).filter((g) => g.trackId === ct?.id && g.info).map((g) => [unitKey(g), g.info!]));

    // toolbar choices
    const mels = melodyTracksOf(p);
    const melOpts: Array<[string, string]> = [["auto", mel ? t("Automatic ({name})", { name: mel.name }) : t("Automatic")], ...mels.map((tr) => [String(tr.id), tr.name] as [string, string])];
    fillSelect(this.#melSel, melOpts, this.#melodyChoice == null ? "auto" : String(this.#melodyChoice));
    const k = harmonyLine.peek()?.key;
    const keyOpts: Array<[string, string]> = [["auto", k ? t("Automatic ({key})", { key: keyLabel(k) }) : t("Automatic")]];
    for (const minor of [false, true]) for (let i = 0; i < 12; i++) keyOpts.push([`${minor ? "m" : "M"}${i}`, keyLabel({ tonic: i, minor })]);
    const hk = harmonyKey.peek();
    fillSelect(this.#keySel, keyOpts, hk ? `${hk.minor ? "m" : "M"}${hk.tonic}` : "auto");
    const lens: Array<[string, string]> = [[String(bpb / 2), spanText(bpb / 2, bpb)], [String(bpb), spanText(bpb, bpb)], [String(2 * bpb), spanText(2 * bpb, bpb)]];
    fillSelect(this.#lenSel, lens, String(this.#chordLen || bpb));

    this.#renderRuler(total, bpb);
    this.#renderMelody(mel);
    this.#renderChords();
    this.#renderLayers(p, ct);
    this.#renderOthers(p, ct, mel);
    this.#empty.hidden = !!mel || this.#lane.length > 0;
    this.#empty.textContent = t("No melody yet: record one or write notes into a track – then the studio suggests chords for it. Chords can be set without a melody too.");
    this.#placePlayhead();
    this.#renderPlay();
    void this.#syncListen();
  }

  #renderRuler(total: number, bpb: number): void {
    const step = this.#ppb * bpb < 28 ? (this.#ppb * bpb < 12 ? 8 : 4) : 1;
    const marks: HTMLElement[] = [h("div", { class: "st-corner", style: `width:${LABEL_W}px` }, t("Bar"))];
    for (let bar = 0; bar * bpb < total; bar += step) {
      marks.push(h("div", { class: "st-mark", style: `left:${this.#x(bar * bpb)}px` }, String(bar + 1)));
    }
    const range = snapshot.peek()?.engine.loopRange;
    if (range) marks.push(h("div", { class: "st-range", style: `left:${this.#x(range[0])}px;width:${(range[1] - range[0]) * this.#ppb}px` }));
    this.#ruler.replaceChildren(...marks);
  }

  #renderMelody(mel: Track | undefined): void {
    const label = h(
      "div",
      { class: "st-label st-mel-label", title: mel ? t("Click a note: hear and pick it · drag: move it, up or down: another pitch · its right edge: longer or shorter · double-click: a new note · Delete: remove · ↑ ↓: a semitone (Shift: an octave)") : "" },
      h("b", {}, t("Melody")),
      h("span", {}, mel?.name ?? "–"),
    );
    this.#melLane.classList.toggle("silent", !!mel && this.#off.has(mel.id));
    if (!mel) {
      this.#melLane.replaceChildren(label);
      return;
    }
    label.append(this.#hearBtn(mel));
    const notes: Array<{ clipId: number; at: number; pitch: number; start: number; len: number }> = [];
    for (const c of mel.clips) {
      if (c.source.type !== "notes") continue;
      for (const n of c.source.notes) if (n.startBeats < c.source.lengthBeats) notes.push({ clipId: c.id, at: n.startBeats, pitch: n.pitch, start: c.startBeats + n.startBeats, len: Math.min(n.lengthBeats, c.source.lengthBeats - n.startBeats) });
    }
    // room above and below, so a note can be dragged to another pitch
    const lo0 = notes.length ? Math.min(...notes.map((n) => n.pitch)) : 60;
    const hi0 = notes.length ? Math.max(...notes.map((n) => n.pitch)) : 72;
    const pad = Math.max(3, Math.ceil((14 - (hi0 - lo0)) / 2));
    const lo = Math.max(0, lo0 - pad);
    const hi = Math.min(127, hi0 + pad);
    const rowH = (MEL_H - 10) / (hi - lo + 1);
    this.#melGeo = { lo, hi, rowH };
    const top = (pitch: number) => 5 + (hi - pitch) * rowH;
    // the chord sounding under each note: does it carry the note?
    const ct = chordTrackOf(project());
    const pcs = new Map<string, Set<number>>();
    for (const c of ct?.clips ?? []) {
      if (c.source.type !== "notes") continue;
      for (const n of c.source.notes) if (n.chord) {
        const k = unitKey({ clipId: c.id, chordId: n.chord });
        if (!pcs.has(k)) pcs.set(k, new Set());
        pcs.get(k)!.add(n.pitch % 12);
      }
    }
    const shift = Math.round(mel.pitchSemitones) - Math.round(ct?.pitchSemitones ?? 0);
    const pick = this.#melPick;
    const els = notes.map((n) => {
      const u = chordAt(this.#lane, n.start + 0.01);
      const set = u ? pcs.get(unitKey(u)) : undefined;
      const cls = !set ? "" : set.has((((n.pitch + shift) % 12) + 12) % 12) ? " fits" : " tension";
      const picked = !!pick && pick.clipId === n.clipId && pick.pitch === n.pitch && Math.abs(pick.at - n.at) < 1e-6;
      const el = h("div", { class: `st-note${cls}${picked ? " sel" : ""}`, style: `left:${this.#x(n.start)}px;width:${Math.max(2, n.len * this.#ppb - 1)}px;top:${top(n.pitch)}px;height:${Math.max(2, rowH - 1)}px` });
      el.dataset.clip = String(n.clipId);
      el.dataset.at = String(n.at);
      el.dataset.pitch = String(n.pitch);
      return el;
    });
    this.#melLane.replaceChildren(label, ...els);
  }

  #renderChords(): void {
    const ct = chordTrackOf(project());
    const label = h("div", { class: "st-label" + (ct ? " st-edit-label" : ""), title: ct ? t("Click: sound and volume of the chords") : "" }, h("b", {}, t("Harmony")), h("span", {}, ct ? ct.name : t("hover to get suggestions")));
    if (ct) {
      label.addEventListener("click", () => this.#openEditor(ct.id));
      label.append(this.#hearBtn(ct));
    }
    this.#chordLane.classList.toggle("silent", !!ct && this.#off.has(ct.id));
    const bpb = this.#bpb();
    const blocks = this.#lane.map((u) => {
      const info = this.#names.get(unitKey(u));
      const sel = this.#selected && unitKey(this.#selected) === unitKey(u);
      const drag = this.#mode.kind === "drag" && unitKey(this.#mode.unit) === unitKey(u) ? this.#mode : null;
      const start = drag ? drag.start : u.start;
      const end = drag ? drag.end : u.end;
      const b = h(
        "div",
        { class: `st-chord fam-${family(info)}${sel ? " sel" : ""}${drag ? " dragging" : ""}`, style: `left:${this.#x(start)}px;width:${Math.max(6, (end - start) * this.#ppb - 2)}px`, title: info ? `${chordName(info.name)} · ${info.roman} · ${spanText(end - start, bpb)}\n${t("Drag: move · right edge: longer or shorter · double-click: another chord · Delete: remove")}` : "" },
        h("b", { class: "st-chord-name" }, info ? chordName(info.name) : "…"),
        h("span", { class: "st-chord-roman" }, info?.roman ?? ""),
        h("div", { class: "st-chord-end" }),
      );
      b.dataset.clip = String(u.clipId);
      b.dataset.chord = String(u.chordId);
      return b;
    });
    this.#chordLane.replaceChildren(label, ...blocks, this.#ghost);
    this.#renderGhost();
    this.#renderLenField();
  }

  /** The picked chord's name and length (beats) in the bar; `force`: even while typing. */
  #renderLenField(force = false): void {
    const s = this.#selected;
    const u = s ? this.#lane.find((x) => unitKey(x) === unitKey(s)) : undefined;
    this.#lenBox.hidden = !u;
    if (!u) return;
    const info = this.#names.get(unitKey(u));
    this.#lenName.textContent = info ? chordName(info.name) : t("Chord");
    if (force || document.activeElement !== this.#lenIn) this.#lenIn.value = beatsText(u.end - u.start);
  }

  /** The typed length for the picked chord – any value. */
  #applyLength(): void {
    const s = this.#selected;
    const u = s ? this.#lane.find((x) => unitKey(x) === unitKey(s)) : undefined;
    if (!u) return;
    const typed = parseBeats(this.#lenIn.value);
    if (typed == null) {
      notify(t("A length in beats, e.g. 2, 1.5 or 2/3"), "error");
      this.#renderLenField(true);
      return;
    }
    // at least a sixteenth; as fine as a chord keeps it (chordstrip.ts, unitEnd)
    const len = Math.max(0.25, Math.round(typed * 960) / 960);
    if (Math.abs(len - (u.end - u.start)) < 1e-6) {
      this.#renderLenField(true);
      return;
    }
    void this.#move(u, u.start, len, "resize");
  }

  #renderOthers(p: Project, ct: Track | undefined, mel: Track | undefined): void {
    this.#othersBox.hidden = !this.#others;
    if (!this.#others) {
      this.#othersBox.replaceChildren();
      return;
    }
    const rows = p.tracks.filter((tr) => tr.id !== ct?.id && tr.id !== mel?.id && !isLayerOf(tr, ct)).map((tr) => {
      const clips = tr.clips.map((c) => {
        const len = c.source.type === "notes" ? c.source.lengthBeats : (c.source.durationSecs * p.tempoBpm) / 60;
        const box = h("div", { class: "st-oclip", style: `left:${this.#x(c.startBeats)}px;width:${Math.max(3, len * this.#ppb - 1)}px;--c:${tr.color}` });
        if (c.source.type === "notes" && c.source.notes.length) {
          const ps = c.source.notes.map((n) => n.pitch);
          const lo = Math.min(...ps);
          const span = Math.max(1, Math.max(...ps) - lo);
          for (const n of c.source.notes.slice(0, 400)) {
            box.append(h("i", { style: `left:${n.startBeats * this.#ppb}px;width:${Math.max(1, n.lengthBeats * this.#ppb - 1)}px;top:${3 + (1 - (n.pitch - lo) / span) * (OTHER_H - 10)}px` }));
          }
        }
        return box;
      });
      return h("div", { class: `st-lane st-other${this.#off.has(tr.id) ? " silent" : ""}` }, h("div", { class: "st-label" }, h("span", {}, tr.name), this.#hearBtn(tr)), ...clips);
    });
    this.#othersBox.replaceChildren(...rows);
  }

/** Instruments playing the chords together: one row per layer, then buttons to add one. */
  #renderLayers(p: Project, ct: Track | undefined): void {
    const layers = p.tracks.filter((tr) => isLayerOf(tr, ct));
    const rows = layers.map((tr) => this.#layerRow(tr));
    const chips = LAYER_PRESETS.map((pr) => {
      const b = h("button", { class: "btn small st-add", title: t("Adds an instrument that plays this part of the chords – one undo step") }, "+ ", pr.name);
      b.disabled = !ct;
      b.addEventListener("click", () => {
        if (ct) void act(backend.harmonyLayerAdd(ct.id, pr.sound, pr.role, pr.octave, pr.name));
      });
      return b;
    });
    const add = h(
      "div",
      { class: "st-lane st-layer-add" },
      h("div", { class: "st-label" }, h("b", {}, t("Instruments")), h("span", {}, ct ? t("playing the chords together") : t("set chords first"))),
      h("div", { class: "st-add-chips" }, ...chips),
    );
    this.#layersBox.replaceChildren(...rows, add);
    if (this.#editing != null) {
      if (p.tracks.some((tr) => tr.id === this.#editing)) this.#renderEditor();
      else this.#closeEditor();
    }
  }

  #layerRow(tr: Track): HTMLElement {
    const label = h(
      "div",
      { class: "st-label st-edit-label", title: t("Click: sound, part, octave and coloratura") },
      h("b", {}, tr.name),
      h("span", {}, tr.layer ? layerSummary(tr.layer) : ""),
      this.#hearBtn(tr),
    );
    label.addEventListener("click", () => this.#openEditor(tr.id));
    const notes: HTMLElement[] = [];
    const all = tr.clips.flatMap((c) => (c.source.type === "notes" ? c.source.notes.filter((n) => n.startBeats < (c.source as { lengthBeats: number }).lengthBeats).map((n) => ({ n, at: c.startBeats })) : []));
    if (all.length) {
      const lo = Math.min(...all.map((x) => x.n.pitch));
      const span = Math.max(1, Math.max(...all.map((x) => x.n.pitch)) - lo);
      for (const { n, at } of all.slice(0, 3000)) {
        notes.push(h("i", { class: "st-lnote", style: `left:${this.#x(at + n.startBeats)}px;width:${Math.max(2, n.lengthBeats * this.#ppb - 1)}px;top:${4 + (1 - (n.pitch - lo) / span) * (LAYER_H - 12)}px` }));
      }
    }
    const row = h("div", { class: `st-lane st-layer${tr.mute ? " muted" : ""}${this.#off.has(tr.id) ? " silent" : ""}`, style: `--c:${tr.color}` }, label, ...notes);
    row.dataset.track = String(tr.id);
    row.addEventListener("pointerdown", (e) => {
      if (e.button === 0 && !(e.target as HTMLElement).closest(".st-label")) seekBeats(this.#beatAt(e.clientX));
    });
    return row;
  }

  #openEditor(trackId: number): void {
    this.#closePop();
    this.#editing = trackId;
    this.#renderEditor();
  }

  #closeEditor(): void {
    this.#editing = null;
    this.#layerEd.hidden = true;
    this.#layerEd.replaceChildren();
  }

  /** Sound, volume and – for a layer – part, octave and coloratura of a track. */
  #renderEditor(): void {
    const tr = project()?.tracks.find((x) => x.id === this.#editing);
    if (!tr) {
      this.#closeEditor();
      return;
    }
    // don't rebuild under a moving volume slider
    if (this.#gainDrag && !this.#layerEd.hidden) return;
    const l = tr.layer;
    const setLayer = (patch: Partial<ChordLayer>) => {
      if (l) void run({ type: "setTrack", trackId: tr.id, patch: { layer: { ...l, ...patch } } });
    };
    const seg = <V extends string | number>(items: Array<[V, string, string?]>, value: V, pick: (v: V) => void, cls: string) =>
      h(
        "div",
        { class: `seg mini ${cls}` },
        ...items.map(([v, label, tip]) => {
          const b = h("button", { class: `seg-btn${(typeof v === "number" ? Math.abs((v as number) - (value as number)) < 1e-3 : v === value) ? " on" : ""}`, title: tip ?? "" }, label);
          b.addEventListener("click", () => pick(v));
          return b;
        }),
      );
    const row = (label: string, ...kids: Array<Node | string>) => h("div", { class: "st-ed-row" }, h("span", { class: "st-ed-label" }, label), ...kids);
    // sound
    const sound = h("select", { class: "hc-select st-ed-sound", title: t("Sound of the track") }) as HTMLSelectElement;
    const current = Object.entries(SOUND_PRESET).find(([, preset]) => preset === tr.instrument?.preset)?.[0] ?? "";
    const opts: Array<[string, string]> = [...SOUNDS, ...LAYER_SOUNDS];
    if (!current) sound.append(h("option", { value: "" }, t("Own sound")));
    for (const [v, label] of opts) sound.append(h("option", { value: v }, label));
    sound.value = current;
    sound.addEventListener("change", () => {
      if (sound.value) void act(backend.harmonyLayerSound(tr.id, sound.value));
    });
    // volume: one undo step per drag
    const gain = h("input", { type: "range", min: "-30", max: "6", step: "0.5", class: "st-ed-gain", title: t("Volume") }) as HTMLInputElement;
    gain.value = String(tr.gainDb);
    const gainText = h("span", { class: "st-ed-db" }, `${tr.gainDb.toFixed(1)} dB`);
    let first = true;
    gain.addEventListener("pointerdown", () => {
      this.#gainDrag = true;
      first = true;
    });
    gain.addEventListener("input", () => {
      const db = Number(gain.value);
      gainText.textContent = `${db.toFixed(1)} dB`;
      void run({ type: "setTrack", trackId: tr.id, patch: { gainDb: db } }, !first);
      first = false;
    });
    gain.addEventListener("change", () => {
      this.#gainDrag = false;
      first = true;
    });
    const mute = h("button", { class: `btn small st-ed-mute${tr.mute ? " on" : ""}` }, tr.mute ? t("Muted") : t("Mute"));
    mute.addEventListener("click", () => void run({ type: "setTrack", trackId: tr.id, patch: { mute: !tr.mute } }));
    const close = h("button", { class: "btn icon small st-ed-close", title: t("Close") }, "×");
    close.addEventListener("click", () => this.#closeEditor());
    const kids: Node[] = [
      h("div", { class: "st-ed-head" }, h("b", {}, tr.name), close),
      row(t("Sound"), sound),
      row(t("Volume"), gain, gainText, mute),
    ];
    if (l) {
      kids.push(row(t("Plays"), seg(ROLES, l.role, (role) => setLayer({ role }), "st-ed-role")));
      const down = h("button", { class: "btn icon small st-oct-down", title: t("An octave lower") }, "−");
      const up = h("button", { class: "btn icon small st-oct-up", title: t("An octave higher") }, "+");
      down.disabled = l.octave <= -3;
      up.disabled = l.octave >= 3;
      down.addEventListener("click", () => setLayer({ octave: l.octave - 1 }));
      up.addEventListener("click", () => setLayer({ octave: l.octave + 1 }));
      kids.push(row(t("Octave"), down, h("span", { class: "st-oct" }, l.octave > 0 ? `+${l.octave}` : String(l.octave).replace("-", "−")), up));
      if (l.role === "arpeggio") kids.push(row(t("Notes"), seg(STEPS, l.step, (step) => setLayer({ step }), "st-ed-step")));
      else kids.push(row(t("Coloratura"), seg(ORNAMENTS, l.ornament, (ornament) => setLayer({ ornament }), "st-ed-orn")));
      if (l.role === "chord" && l.ornament !== "none") kids.push(h("div", { class: "st-ed-hint" }, t("In the whole chord the top voice gets the coloratura.")));
      const remove = h("button", { class: "btn small danger st-ed-remove" }, t("Remove instrument"));
      remove.addEventListener("click", () => {
        this.#closeEditor();
        void run({ type: "removeTrack", trackId: tr.id });
      });
      kids.push(h("div", { class: "st-ed-foot" }, h("span", { class: "st-ed-hint" }, t("Its notes follow the chords – change them there.")), remove));
    }
    this.#layerEd.replaceChildren(...kids);
    this.#layerEd.hidden = false;
    // under its row, at the left edge of what is visible
    const rowEl = (l ? this.#layersBox.querySelector(`.st-layer[data-track="${tr.id}"]`) : this.#chordLane) as HTMLElement | null;
    const top = rowEl ? rowEl.offsetTop + rowEl.offsetHeight + 4 : 0;
    this.#layerEd.style.left = `${this.#scroll.scrollLeft + 8}px`;
    this.#layerEd.style.top = `${top}px`;
  }

  #placePlayhead(): void {
    const p = project();
    if (!p) return;
    const beat = (status.peek().positionSecs * p.tempoBpm) / 60;
    const x = this.#x(beat);
    this.#playhead.style.left = `${x}px`;
    // follow while playing
    if (status.peek().playing) {
      const s = this.#scroll;
      if (x > s.scrollLeft + s.clientWidth - 40 || x < s.scrollLeft + LABEL_W) s.scrollLeft = Math.max(0, x - LABEL_W - 40);
    }
  }

  // ------------------------------------------------------------ Listening

  /** A row's speaker: heard in the studio or silent there – the project stays as it is. */
  #hearBtn(tr: Track): HTMLElement {
    const off = this.#off.has(tr.id);
    const b = h(
      "button",
      { class: `st-hear${off ? " off" : ""}`, title: off ? t("Silent in the studio – click: hear it again. The project stays as it is.") : t("Heard in the studio – click: silent here. The project stays as it is.") },
      icon("speaker"),
    );
    b.dataset.track = String(tr.id);
    // not a seek, not the settings
    b.addEventListener("pointerdown", (e) => e.stopPropagation());
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      if (this.#off.has(tr.id)) this.#off.delete(tr.id);
      else this.#off.add(tr.id);
      this.#render();
    });
    return b;
  }

  /** Tells the core what sounds: the rows silent here, while playing melody and harmony only them. */
  async #syncListen(): Promise<void> {
    const p = project();
    let silent: number[] = [];
    let only: number[] | null = null;
    if (p && studioOpen.peek()) {
      silent = p.tracks.filter((tr) => this.#off.has(tr.id)).map((tr) => tr.id);
      if (this.#focus) {
        const ct = chordTrackOf(p);
        const mel = this.#melodyTrack(p);
        only = p.tracks.filter((tr) => tr.id === mel?.id || tr.id === ct?.id || isLayerOf(tr, ct)).map((tr) => tr.id);
      }
    }
    const sig = JSON.stringify([silent, only]);
    if (sig === this.#listenSent) return;
    this.#listenSent = sig;
    try {
      await backend.setListen(silent, only);
    } catch {
      this.#listenSent = "";
    }
  }

  /** One click: melody and harmony together from the playhead – only them; again: stop. */
  async #playTogether(): Promise<void> {
    if (status.peek().playing) {
      await togglePlay();
      return;
    }
    this.#focus = { since: performance.now(), played: false };
    await this.#syncListen();
    await togglePlay();
    this.#renderPlay();
  }

  #renderPlay(): void {
    const playing = status.peek().playing;
    const sig = `${playing}|${!!this.#focus}`;
    if (sig === this.#playSig) return;
    this.#playSig = sig;
    this.#playBtn.classList.toggle("on", playing && !!this.#focus);
    this.#playBtn.title = playing ? t("Stop") : t("Plays melody and harmony together from the playhead – only them, with the instruments switched on here");
    this.#playBtn.replaceChildren(icon(playing ? "stop" : "play"), playing ? t("Stop") : t("Melody + harmony"));
  }

  // ------------------------------------------------------------ Hover, suggestions, circle

  #laneMove(e: PointerEvent): void {
    if (this.#mode.kind === "drag") return;
    if ((e.target as HTMLElement).closest(".st-label")) {
      // the label column: no place for a chord
      if (this.#mode.kind === "idle") this.#laneLeave();
      return;
    }
    const beat = this.#beatAt(e.clientX);
    if (this.#mode.kind === "sizing") {
      this.#ghostEnd = snapEnd(this.#mode.start, beat, this.#grid(e));
      this.#renderGhost();
      return;
    }
    const target = (e.target as HTMLElement).closest(".st-chord") as HTMLElement | null;
    if (target) {
      this.#ghostAt = null;
      this.#renderGhost();
      target.classList.toggle("edge", this.#nearEnd(target, e.clientX));
      if (!this.#popAt?.pinned) this.#closePop();
      return;
    }
    const start = snapStart(this.#lane, beat, this.#grid(e), this.#magnet());
    if (this.#ghostAt === start) return;
    this.#ghostAt = start;
    this.#renderGhost();
    if (this.#popAt?.pinned) return;
    clearTimeout(this.#hoverTimer);
    clearTimeout(this.#hideTimer);
    this.#hoverTimer = window.setTimeout(() => void this.#openPop(start, null, false), 220);
  }

  #laneLeave(): void {
    clearTimeout(this.#hoverTimer);
    if (this.#popAt?.pinned || this.#mode.kind !== "idle") return;
    clearTimeout(this.#hideTimer);
    this.#hideTimer = window.setTimeout(() => {
      this.#ghostAt = null;
      this.#renderGhost();
      this.#closePop();
    }, 260);
  }

  #ghostAt: number | null = null;
  #ghostEnd = 0;

  #renderGhost(): void {
    const m = this.#mode;
    if (m.kind === "sizing") {
      const end = Math.max(this.#ghostEnd, m.start + 0.25);
      this.#ghost.hidden = false;
      this.#ghost.className = "st-ghost sizing";
      this.#ghost.style.left = `${this.#x(m.start)}px`;
      this.#ghost.style.width = `${(end - m.start) * this.#ppb}px`;
      this.#ghost.replaceChildren(h("b", {}, chordName(m.info.name)), h("span", {}, spanText(end - m.start, this.#bpb())));
      return;
    }
    if (this.#ghostAt == null || m.kind === "drag" || chordAt(this.#lane, this.#ghostAt + 0.01)) {
      this.#ghost.hidden = true;
      return;
    }
    this.#ghost.hidden = false;
    this.#ghost.className = "st-ghost";
    this.#ghost.style.left = `${this.#x(this.#ghostAt)}px`;
    this.#ghost.style.width = `${Math.max(8, this.#ppb)}px`;
    this.#ghost.replaceChildren(h("b", {}, "+"));
  }

  /** The chords before `start` as chords (what a new chord there follows). */
  #progressionBefore(start: number): Chord[] {
    return chordsBefore(this.#lane, start).slice(-8).flatMap((u) => {
      const i = this.#names.get(unitKey(u));
      return i ? [i.chord] : [];
    });
  }

  async #suggestions(start: number, length: number): Promise<Suggestion[]> {
    const key = this.#key();
    const mel = this.#melodyTrack(project());
    const prog = this.#progressionBefore(start);
    const id = `${start}|${length}|${key.tonic}${key.minor}|${this.#style}|${mel?.id}|${prog.map(ckey).join(",")}`;
    const hit = this.#sugCache.get(id);
    if (hit) return hit;
    const [fits, next] = await Promise.all([
      mel ? backend.melodyFit(mel.id, null, key, this.#style, start, length).catch(() => []) : Promise.resolve([]),
      prog.length ? backend.harmonySuggest(key, prog).then((r) => r.suggestions).catch(() => []) : Promise.resolve([]),
    ]);
    let out: Suggestion[] = rankSuggestions(fits, next, (x) => ckey(x.chord), 8).map((r) => ({ chord: r.item.chord, info: r.item, fit: r.fit, follow: r.follow }));
    if (!out.length) {
      // nothing to go by: the chords of the key
      const cells = (await this.#circleCells()).filter((c) => c.diatonic && c.ring < 2);
      out = cells.slice(0, 8).map((c) => ({ chord: c.chord, info: c, fit: null, follow: null }));
    }
    this.#sugCache.set(id, out);
    return out;
  }

  async #circleCells(): Promise<CircleCell[]> {
    const key = this.#key();
    const k = `${key.tonic}${key.minor}`;
    if (this.#circle?.key === k) return this.#circle.cells;
    const v = await backend.harmonyView(key).catch(() => null);
    this.#circle = { key: k, cells: v?.circle ?? [] };
    return this.#circle.cells;
  }

  /** Suggestions for a spot (`unit`: a chord there to replace); pinned: opened by a click, with the circle. */
  async #openPop(start: number, unit: LaneChord | null, pinned: boolean): Promise<void> {
    const length = unit ? unit.end - unit.start : this.#bpb();
    this.#popAt = { start, unit, pinned };
    const sugg = await this.#suggestions(start, length);
    if (this.#popAt?.start !== start || this.#popAt.unit !== unit) return;
    const pick = (s: { chord: Chord; info: ChordInfo }) => this.#pick(s.chord, s.info, start, unit);
    const hear = (c: Chord) => this.#hearSoon(c, start, unit);
    const chips = sugg.map((s) => {
      const b = h(
        "button",
        { class: `st-sug fam-${family(s.info)}`, title: this.#sugTitle(s) },
        h("b", {}, chordName(s.info.name)),
        h("span", {}, s.info.roman),
        s.fit != null ? h("i", { class: "st-fit", style: `width:${Math.max(0, Math.min(1, s.fit)) * 100}%` }) : "",
      );
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        pick(s);
      });
      b.addEventListener("pointerenter", () => hear(s.chord));
      b.addEventListener("pointerleave", () => clearTimeout(this.#hearTimer));
      return b;
    });
    const head = h("div", { class: "st-pop-head" }, unit ? t("Another chord here") : t("Chord at bar {bar}", { bar: barBeat(start, this.#bpb()) }));
    const kids: Node[] = [head, h("div", { class: "st-sugs" }, ...chips)];
    if (pinned) {
      kids.push(h("div", { class: "st-pop-sub" }, t("Circle of fifths – every chord")));
      kids.push(this.#circleSvg(await this.#circleCells(), (c) => pick({ chord: c.chord, info: c }), (c) => hear(c.chord)));
    } else {
      const more = h("button", { class: "btn ghost small st-circle-btn", title: t("Click into the harmony line: the whole circle of fifths") }, icon("fifths"), t("Circle of fifths"));
      more.addEventListener("click", (e) => {
        e.stopPropagation();
        void this.#openPop(start, unit, true);
      });
      kids.push(more);
    }
    this.#pop.replaceChildren(...kids);
    this.#pop.hidden = false;
    this.#pop.classList.toggle("pinned", pinned);
    // above the harmony line, at the spot – inside the canvas
    const x = Math.min(this.#x(start), this.#canvas.clientWidth - 340);
    this.#pop.style.left = `${Math.max(LABEL_W, x)}px`;
    this.#pop.style.top = `${this.#chordLane.offsetTop + CHORD_H + 4}px`;
  }

  #sugTitle(s: Suggestion): string {
    const parts = [`${chordName(s.info.name)} · ${s.info.roman} · ${s.info.function}`];
    if (s.fit != null) parts.push(t("Carries the melody here: {pct} %", { pct: Math.round(Math.max(0, s.fit) * 100) }));
    if (s.follow != null) parts.push(t("Follows the chord before well"));
    parts.push(t("Rest on it: hear it · click: pick it – then click where it should end"));
    return parts.join("\n");
  }

  /** Resting on a suggestion or a cell of the circle: it sounds, voiced as it would be there. */
  #hearSoon(chord: Chord, start: number, unit: LaneChord | null): void {
    clearTimeout(this.#hearTimer);
    this.#hearTimer = window.setTimeout(() => {
      const ct = chordTrackOf(project());
      const before = this.#progressionBefore(start).at(-1) ?? null;
      const len = unit ? unit.end - unit.start : this.#bpb();
      void backend.harmonyPreview(this.#key(), [chord], Math.min(2, len), ct?.id ?? null, before).catch(() => {});
    }, 160);
  }

  #circleSvg(cells: CircleCell[], pick: (c: CircleCell) => void, hear: (c: CircleCell) => void): SVGSVGElement {
    const NS = "http://www.w3.org/2000/svg";
    const el = <K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number>, ...kids: Array<Node | string>) => {
      const e = document.createElementNS(NS, tag);
      for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
      e.append(...kids);
      return e;
    };
    const rings: Array<[number, number]> = [[96, 132], [62, 96], [36, 62]];
    const pt = (r: number, deg: number): [number, number] => {
      const a = (deg * Math.PI) / 180;
      return [140 + r * Math.cos(a), 140 + r * Math.sin(a)];
    };
    const svg = el("svg", { viewBox: "0 0 280 280", class: "st-circle" });
    for (const c of cells) {
      const [r0, r1] = rings[c.ring]!;
      const a0 = c.pos * 30 - 105;
      const a1 = a0 + 30;
      const [x0, y0] = pt(r1, a0);
      const [x1, y1] = pt(r1, a1);
      const [x2, y2] = pt(r0, a1);
      const [x3, y3] = pt(r0, a0);
      const path = el("path", { d: `M${x0},${y0} A${r1},${r1} 0 0 1 ${x1},${y1} L${x2},${y2} A${r0},${r0} 0 0 0 ${x3},${y3} Z`, class: `st-cell fam-${family(c)}${c.diatonic ? " dia" : ""}` });
      const [tx, ty] = pt((r0 + r1) / 2, a0 + 15);
      const label = el("text", { x: tx, y: ty + 4, "text-anchor": "middle", class: "st-cell-text" }, chordName(c.name));
      const g = el("g", { class: "st-cell-g" }, el("title", {}, `${chordName(c.name)} · ${c.roman}`), path, label);
      g.addEventListener("click", (e) => {
        e.stopPropagation();
        pick(c);
      });
      g.addEventListener("pointerenter", () => hear(c));
      g.addEventListener("pointerleave", () => clearTimeout(this.#hearTimer));
      svg.append(g);
    }
    return svg;
  }

  #closePop(): void {
    clearTimeout(this.#hearTimer);
    this.#popAt = null;
    this.#pop.hidden = true;
    this.#pop.replaceChildren();
  }

  /** First click: the chord is picked – heard at once; for a chord in place, it is replaced right away. */
  #pick(chord: Chord, info: ChordInfo, start: number, unit: LaneChord | null): void {
    const ct = chordTrackOf(project());
    const before = this.#progressionBefore(start).at(-1) ?? null;
    void backend.harmonyPreview(this.#key(), [chord], Math.min(2, this.#bpb()), ct?.id ?? null, before).catch(() => {});
    this.#closePop();
    if (unit && ct) {
      void act(backend.harmonyReplaceChord(this.#key(), ct.id, unit.clipId, unit.chordId, chord, before));
      return;
    }
    this.#mode = { kind: "sizing", chord, info, start, replace: null };
    this.#ghostEnd = start + this.#bpb();
    this.#renderGhost();
    notify(t("{chord}: now click where it should end (Shift: free, Esc: cancel)", { chord: chordName(info.name) }));
  }

  #cancel(): void {
    this.#mode = { kind: "idle" };
    this.#ghostAt = null;
    this.#closePop();
    this.#renderGhost();
  }

  // ------------------------------------------------------------ Clicks and dragging

  #nearEnd(block: HTMLElement, clientX: number): boolean {
    const r = block.getBoundingClientRect();
    return clientX > r.right - Math.min(10, r.width / 3);
  }

  #unitOf(block: HTMLElement): LaneChord | undefined {
    return this.#lane.find((u) => u.clipId === Number(block.dataset.clip) && u.chordId === Number(block.dataset.chord));
  }

  #laneDown(e: PointerEvent): void {
    if (e.button !== 0 || (e.target as HTMLElement).closest(".st-label")) return;
    const beat = this.#beatAt(e.clientX);
    if (this.#mode.kind === "sizing") {
      const m = this.#mode;
      const end = snapEnd(m.start, beat, this.#grid(e));
      this.#mode = { kind: "idle" };
      this.#ghostAt = null;
      this.#renderGhost();
      void this.#put(m.chord, m.info, m.start, end - m.start, null);
      return;
    }
    this.#unpickNote();
    const block = (e.target as HTMLElement).closest(".st-chord") as HTMLElement | null;
    if (block) {
      const unit = this.#unitOf(block);
      if (!unit) return;
      this.#selected = { clipId: unit.clipId, chordId: unit.chordId };
      // a double click (pointerdown gives no click count): another chord for this place
      const now = performance.now();
      const again = this.#lastDown && this.#lastDown.key === unitKey(unit) && now - this.#lastDown.at < 450;
      this.#lastDown = again ? null : { key: unitKey(unit), at: now };
      if (again) {
        void this.#openPop(unit.start, unit, true);
        this.#renderChords();
        return;
      }
      this.#mode = { kind: "drag", what: this.#nearEnd(block, e.clientX) ? "resize" : "move", unit, grab: beat, start: unit.start, end: unit.end, moved: false };
      this.#closePop();
      this.#renderChords();
      return;
    }
    // a click on an empty spot: suggestions and the whole circle
    this.#selected = null;
    const start = snapStart(this.#lane, beat, this.#grid(e), this.#magnet());
    clearTimeout(this.#hoverTimer);
    void this.#openPop(start, null, true);
    this.#renderChords();
  }

  #dragMove(e: PointerEvent): void {
    if (this.#noteDrag) {
      this.#noteMove(e);
      return;
    }
    const m = this.#mode;
    if (m.kind !== "drag") return;
    const beat = this.#beatAt(e.clientX);
    const g = this.#grid(e);
    if (m.what === "move") {
      const len = m.unit.end - m.unit.start;
      const start = Math.max(0, Math.round((m.unit.start + beat - m.grab) / g) * g);
      m.moved ||= Math.abs(start - m.unit.start) > 1e-6;
      m.start = start;
      m.end = start + len;
    } else {
      m.end = snapEnd(m.unit.start, beat, g);
      m.moved ||= Math.abs(m.end - m.unit.end) > 1e-6;
    }
    this.#renderChords();
  }

  #dragEnd(_e: PointerEvent): void {
    if (this.#noteDrag) {
      this.#noteEnd();
      return;
    }
    const m = this.#mode;
    if (m.kind !== "drag") return;
    this.#mode = { kind: "idle" };
    if (!m.moved) {
      // a plain click: hear the chord
      const info = this.#names.get(unitKey(m.unit));
      const ct = chordTrackOf(project());
      if (info) void backend.harmonyPreview(this.#key(), [info.chord], Math.min(2, m.unit.end - m.unit.start), ct?.id ?? null, null).catch(() => {});
      this.#renderChords();
      return;
    }
    void this.#move(m.unit, m.start, m.end - m.start, m.what);
  }

  // ------------------------------------------------------------ The melody's notes

  #unpickNote(): void {
    if (!this.#melPick) return;
    this.#melPick = null;
    for (const x of this.#melLane.querySelectorAll(".st-note.sel")) x.classList.remove("sel");
  }

  /** Near a note's right edge: dragging there makes it longer or shorter. */
  #noteEdge(el: HTMLElement, clientX: number): boolean {
    const r = el.getBoundingClientRect();
    return r.width > 9 && clientX > r.right - Math.min(6, r.width / 3);
  }

  #melDown(e: PointerEvent): void {
    if (e.button !== 0 || (e.target as HTMLElement).closest(".st-label")) return;
    const mel = this.#melodyTrack(project());
    const el = (e.target as HTMLElement).closest(".st-note") as HTMLElement | null;
    if (!mel || !el) {
      this.#unpickNote();
      seekBeats(this.#beatAt(e.clientX));
      return;
    }
    e.preventDefault();
    const clipId = Number(el.dataset.clip);
    const at = Number(el.dataset.at);
    const pitch = Number(el.dataset.pitch);
    const clip = mel.clips.find((c) => c.id === clipId);
    const note = clip?.source.type === "notes" ? clip.source.notes.find((n) => n.pitch === pitch && Math.abs(n.startBeats - at) < 1e-6) : undefined;
    if (!clip || !note) return;
    // a note now, not a chord: Delete and the arrows go to it
    this.#closePop();
    if (this.#selected) {
      this.#selected = null;
      this.#renderChords();
    }
    this.#unpickNote();
    this.#melPick = { clipId, at, pitch };
    el.classList.add("sel");
    void backend.previewNote(mel.id, pitch).catch(() => {});
    this.#noteDrag = {
      trackId: mel.id, clipId, clipStart: clip.startBeats, at, pitch, len: note.lengthBeats,
      mode: this.#noteEdge(el, e.clientX) ? "len" : "move", x0: e.clientX, y0: e.clientY, el,
      dBeats: 0, dPitch: 0, newLen: note.lengthBeats, moved: false,
    };
  }

  #noteMove(e: PointerEvent): void {
    const d = this.#noteDrag!;
    if (!d.moved && Math.abs(e.clientX - d.x0) < 3 && Math.abs(e.clientY - d.y0) < 3) return;
    d.moved = true;
    d.el.classList.add("dragging");
    const step = e.shiftKey ? FINEST : NOTE_STEP;
    const dx = (e.clientX - d.x0) / this.#ppb;
    if (d.mode === "len") {
      // the end on the grid of the piece, at least one step long
      const end = Math.round((d.clipStart + d.at + d.len + dx) / step) * step;
      d.newLen = Math.max(step, end - d.clipStart - d.at);
      d.el.style.width = `${Math.max(2, d.newLen * this.#ppb - 1)}px`;
      return;
    }
    const g = this.#melGeo;
    const start = Math.max(d.clipStart, Math.round((d.clipStart + d.at + dx) / step) * step);
    d.dBeats = start - d.clipStart - d.at;
    const pitch = Math.max(g.lo, Math.min(g.hi, d.pitch + Math.round(-(e.clientY - d.y0) / g.rowH)));
    if (pitch - d.pitch !== d.dPitch) {
      d.dPitch = pitch - d.pitch;
      void backend.previewNote(d.trackId, pitch).catch(() => {});
    }
    d.el.style.left = `${this.#x(start)}px`;
    d.el.style.top = `${5 + (g.hi - pitch) * g.rowH}px`;
  }

  #noteEnd(): void {
    const d = this.#noteDrag!;
    this.#noteDrag = null;
    d.el.classList.remove("dragging");
    if (!d.moved) return;
    if (d.mode === "len" && Math.abs(d.newLen - d.len) > 1e-9) {
      this.#lastNoteLen = d.newLen;
      void this.#editNote(d.trackId, d.clipId, d.at, d.pitch, (n) => ({ ...n, lengthBeats: d.newLen }), t("Melody: note longer or shorter"));
    } else if (d.mode === "move" && (Math.abs(d.dBeats) > 1e-9 || d.dPitch)) {
      void this.#editNote(d.trackId, d.clipId, d.at, d.pitch, (n) => ({ ...n, startBeats: n.startBeats + d.dBeats, pitch: n.pitch + d.dPitch }), t("Melody: note moved"));
    } else this.#render();
  }

  /** One melody note changed (null: removed) – one undo step; the clip grows to whole bars when the note reaches past its end. */
  async #editNote(trackId: number, clipId: number, at: number, pitch: number, change: (n: Note) => Note | null, label: string): Promise<void> {
    const clip = project()?.tracks.find((x) => x.id === trackId)?.clips.find((c) => c.id === clipId);
    if (!clip || clip.source.type !== "notes") return;
    const notes = clip.source.notes;
    const i = notes.findIndex((n) => n.pitch === pitch && Math.abs(n.startBeats - at) < 1e-6);
    if (i < 0) return;
    const next = notes.slice();
    const c = change(notes[i]!);
    let grow: number | undefined;
    if (c) {
      const n = { ...c, startBeats: Math.max(0, c.startBeats), pitch: Math.max(0, Math.min(127, c.pitch)) };
      next[i] = n;
      const bpb = this.#bpb();
      if (n.startBeats + n.lengthBeats > clip.source.lengthBeats + 1e-9) grow = Math.ceil((n.startBeats + n.lengthBeats) / bpb - 1e-9) * bpb;
      this.#melPick = { clipId, at: n.startBeats, pitch: n.pitch };
    } else {
      next.splice(i, 1);
      this.#melPick = null;
    }
    const ok = await run({ type: "batch", label, commands: [{ type: "setClipNotes", trackId, clipId, notes: next, ...(grow ? { lengthBeats: grow } : {}) }] });
    if (!ok) this.#render();
  }

  /** Double-click on an empty spot of the melody: a new note there – into the clip there, otherwise a new one. */
  #melDouble(e: MouseEvent): void {
    if ((e.target as HTMLElement).closest(".st-label, .st-note")) return;
    const mel = this.#melodyTrack(project());
    if (!mel) return;
    const g = this.#melGeo;
    const y = e.clientY - this.#melLane.getBoundingClientRect().top;
    const pitch = Math.max(0, Math.min(127, g.hi - Math.floor((y - 5) / g.rowH)));
    const step = e.shiftKey ? FINEST : NOTE_STEP;
    const beat = Math.floor(this.#beatAt(e.clientX) / step + 1e-9) * step;
    const len = this.#lastNoteLen;
    const bpb = this.#bpb();
    const label = t("Melody: note added");
    void backend.previewNote(mel.id, pitch).catch(() => {});
    const clip = mel.clips.find((c) => c.source.type === "notes" && beat >= c.startBeats - 1e-9 && beat < c.startBeats + c.source.lengthBeats - 1e-9);
    if (clip?.source.type === "notes") {
      const at = beat - clip.startBeats;
      const grow = at + len > clip.source.lengthBeats + 1e-9 ? Math.ceil((at + len) / bpb - 1e-9) * bpb : undefined;
      this.#melPick = { clipId: clip.id, at, pitch };
      void run({ type: "batch", label, commands: [{ type: "setClipNotes", trackId: mel.id, clipId: clip.id, notes: [...clip.source.notes, { pitch, startBeats: at, lengthBeats: len, velocity: 100 }], ...(grow ? { lengthBeats: grow } : {}) }] });
      return;
    }
    const bar = Math.floor(beat / bpb + 1e-9) * bpb;
    this.#melPick = null;
    const lengthBeats = Math.max(1, Math.ceil((beat - bar + len) / bpb - 1e-9)) * bpb;
    void run({ type: "batch", label, commands: [{ type: "addClip", trackId: mel.id, clip: { id: 0, name: t("Melody"), startBeats: bar, source: { type: "notes", lengthBeats, notes: [{ pitch, startBeats: beat - bar, lengthBeats: len, velocity: 100 }] } } }] });
  }

  // ------------------------------------------------------------ Writing

  /** A new chord at [start, start + length): voiced by the core, placed here. */
  async #put(chord: Chord, info: ChordInfo, start: number, length: number, replace: LaneChord | null): Promise<void> {
    const p = project();
    if (!p) return;
    const key = this.#key();
    const ct = chordTrackOf(p);
    const before = this.#progressionBefore(start).at(-1) ?? null;
    const name = chordName(info.name);
    if (!ct) {
      // no chord track yet: the core makes one, in the chosen sound
      await act(backend.harmonyPlace(key, [chord], length, start, null, before, "ersetzen", this.#sound).then((r) => r.snapshot));
      return;
    }
    try {
      const midi = (await backend.harmonyVoice(key, [chord], before))[0] ?? [];
      const r = placeChord(laneClipsOf(ct), { start, length, voices: voicesFor(midi, Math.round(ct.pitchSemitones)) }, replace);
      const ok = await run({ type: "batch", label: t("Chord {name} set", { name }), commands: this.#commands(ct, r) });
      if (ok) this.#selected = r.at.clipId != null ? { clipId: r.at.clipId, chordId: r.at.chordId } : null;
    } catch (e) {
      notify(String(e), "error");
    }
  }

  async #move(unit: LaneChord, start: number, length: number, what: "move" | "resize"): Promise<void> {
    const ct = chordTrackOf(project());
    const clip = laneClipsOf(ct).find((c) => c.id === unit.clipId);
    if (!ct || !clip) return;
    const info = this.#names.get(unitKey(unit));
    const name = info ? chordName(info.name) : t("Chord");
    const r = placeChord(laneClipsOf(ct), { start, length, voices: voicesOf(clip, unit.chordId) }, unit);
    const label = what === "move" ? t("Chord {name} moved", { name }) : t("Chord {name}: {len}", { name, len: spanText(length, this.#bpb()) });
    const ok = await run({ type: "batch", label, commands: this.#commands(ct, r) });
    if (ok && r.at.clipId != null) this.#selected = { clipId: r.at.clipId, chordId: r.at.chordId };
  }

  #commands(ct: Track, r: ReturnType<typeof placeChord>): Command[] {
    const commands: Command[] = r.changed.map((c) => ({ type: "setClipNotes", trackId: ct.id, clipId: c.id, notes: c.notes as Note[], ...(c.lengthBeats != null ? { lengthBeats: c.lengthBeats } : {}) }));
    if (r.added) commands.push({ type: "addClip", trackId: ct.id, clip: { id: 0, name: t("Chords"), startBeats: r.added.startBeats, source: { type: "notes", lengthBeats: r.added.lengthBeats, notes: r.added.notes as Note[] } } });
    return commands;
  }

  #removeSelected(): boolean {
    const s = this.#selected;
    const ct = chordTrackOf(project());
    const clip = laneClipsOf(ct).find((c) => c.id === s?.clipId);
    if (!s || !ct || !clip) return false;
    const info = this.#names.get(unitKey(s));
    const edit = removeChordAt(clip, s.chordId);
    this.#selected = null;
    void run({ type: "batch", label: t("Chord {name} removed", { name: info ? chordName(info.name) : "" }), commands: [{ type: "setClipNotes", trackId: ct.id, clipId: edit.id, notes: edit.notes as Note[] }] });
    return true;
  }

  async #generate(): Promise<void> {
    const p = project();
    const mel = this.#melodyTrack(p);
    if (!mel) {
      notify(t("No melody to accompany yet – record one or write notes into a track"), "error");
      return;
    }
    const bpc = Number(this.#lenSel.value) || this.#bpb();
    this.#chordLen = bpc;
    try {
      const a = await backend.melodyAccompany(mel.id, null, harmonyKey.peek(), this.#style, bpc);
      const first = a.slots[0];
      if (!first) {
        notify(t("The melody gives no chords – too few notes?"), "error");
        return;
      }
      const ct = chordTrackOf(p);
      await act(backend.harmonyPlace(a.key, a.slots.map((s) => s.chord), bpc, first.startBeats, ct?.id ?? null, null, "ersetzen", this.#sound).then((r) => r.snapshot));
    } catch (e) {
      notify(String(e), "error");
    }
  }

  // ------------------------------------------------------------ Keys

  #onKey(e: KeyboardEvent): void {
    if (this.hidden) return;
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement || e.target instanceof HTMLTextAreaElement;
    if (typing) return;
    if (e.key === "Escape" && this.#editing != null) {
      e.preventDefault();
      e.stopImmediatePropagation();
      this.#closeEditor();
    } else if (e.key === "Escape") {
      if (this.#mode.kind !== "idle" || this.#popAt) {
        e.preventDefault();
        e.stopImmediatePropagation();
        this.#cancel();
      } else if (this.#melPick) {
        e.preventDefault();
        e.stopImmediatePropagation();
        this.#unpickNote();
      }
    } else if ((e.key === "Delete" || e.key === "Backspace") && this.#melPick) {
      e.preventDefault();
      e.stopImmediatePropagation();
      const k = this.#melPick;
      const mel = this.#melodyTrack(project());
      if (mel) void this.#editNote(mel.id, k.clipId, k.at, k.pitch, () => null, t("Melody: note removed"));
    } else if ((e.key === "ArrowUp" || e.key === "ArrowDown") && this.#melPick && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      e.stopImmediatePropagation();
      const k = this.#melPick;
      const by = (e.key === "ArrowUp" ? 1 : -1) * (e.shiftKey ? 12 : 1);
      const mel = this.#melodyTrack(project());
      if (mel && k.pitch + by >= 0 && k.pitch + by <= 127) {
        void backend.previewNote(mel.id, k.pitch + by).catch(() => {});
        void this.#editNote(mel.id, k.clipId, k.at, k.pitch, (n) => ({ ...n, pitch: n.pitch + by }), t("Melody: note moved"));
      }
    } else if ((e.key === "Delete" || e.key === "Backspace") && this.#selected) {
      e.preventDefault();
      e.stopImmediatePropagation();
      this.#removeSelected();
    } else if (e.code === "Space" && !e.ctrlKey && !e.metaKey) {
      // play/stop as everywhere (the studio keeps the focus off the timeline)
      e.preventDefault();
      e.stopImmediatePropagation();
      void togglePlay();
    }
  }
}

function noteCount(tr: Track): number {
  return tr.clips.reduce((n, c) => n + (c.source.type === "notes" ? c.source.notes.length : 0), 0);
}

/** "5" or "5.3" – bar and beat of a position. */
function barBeat(beat: number, bpb: number): string {
  const bar = Math.floor(beat / bpb + 1e-6) + 1;
  const b = Math.round((beat - (bar - 1) * bpb) * 100) / 100;
  return b > 1e-6 ? `${bar}.${(b + 1).toLocaleString(language())}` : String(bar);
}

/** A length in beats for the field: "2", "1,5", "0,333" (up to three decimals). */
function beatsText(beats: number): string {
  return beats.toLocaleString(language(), { maximumFractionDigits: 3, useGrouping: false });
}

function fillSelect(sel: HTMLSelectElement, opts: Array<[string, string]>, value: string): void {
  const sig = opts.map((o) => o.join(":")).join("|");
  if (sel.dataset.sig !== sig) {
    sel.dataset.sig = sig;
    sel.replaceChildren(...opts.map(([v, l]) => h("option", { value: v }, l)));
  }
  if (sel.value !== value) sel.value = value;
}

customElements.define("kw-studio", Studio);
