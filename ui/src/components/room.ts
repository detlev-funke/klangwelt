// The Room window: the tracks as players in a hall around the conductor's podium, the
// listener – a head with a stereo microphone at its ears – and on the conductor's desk the
// score of all tracks together. Dragging a player or the head moves it and the mix follows
// (klang_core::stage: pan, level and reverb by distance and angle, the ear farther away
// hears later); dragging the knob in front of the head turns it. A click on a player mutes
// or unmutes its track and selects it for editing; a click on a row of the score selects
// that track and moves the playhead there.
// Drawn on a canvas with the projection of roomgeo.ts – a few spheres, a box and one
// textured face need no 3D library.

import { seekBeats } from "../actions.js";
import { fitCanvas, h, icon } from "../dom.js";
import { t } from "../i18n.js";
import { effect } from "../signals.js";
import { clipLengthBeats, project, run, selection, showPanel, snapshot, status, visiblePanels } from "../store.js";
import type { Command, Place, Project, Stage, Track } from "../types.js";
import {
  DEFAULT_STAGE, HALL, type Camera, type CameraPreset, type Hit, type Pt, type SeatKind, type Vec3, type View,
  add, affine, clampPlace, deskAt, deskNormal, deskPoint, dot, fmtDb, fmtPan, frame, headAxes, inside, makeView, onPlane, orbit, pan, pick,
  presetCamera, project as toScreen, projectPolygon, projectSegment, rayAt, scale, seatOrchestra, sub, v3, yawToward, zoom,
} from "../roomgeo.js";

/** Something to drag: a track's player (`t:<id>`), the listener's head or the knob that turns it. */
type Key = `t:${number}` | "listener" | "yaw";

const CAM_KEY = "klangwelt.room.camera";
/** Radius of a player's sphere and of the head (metres). */
const BODY = 0.42;
const HEAD = 0.2;
/** The knob that turns the head sits this far in front of it (metres). */
const YAW_REACH = 1.3;
/** The podium under the conductor (metres). */
const PODIUM = { half: 0.8, height: 0.2 };
/** The score on the desk: texture size and where the rows and the bars lie on it (pixels). */
const TEX_W = 1024;
const TEX_H = 512;
const SCORE = { left: 176, right: TEX_W - 24, top: 62, bottom: TEX_H - 20 } as const;
const TEAL = "#6ee7d8";
const ACCENT = "#ffb454";

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
const trackKey = (id: number): Key => `t:${id}`;
const keyTrack = (k: Key | null): number | null => (k && k.startsWith("t:") ? Number(k.slice(2)) : null);

/** Where a track sits by default: a recording like a singer in front, instruments by their kind. */
function kindOf(tr: Track): SeatKind {
  return tr.kind === "audio" ? "audio" : (tr.instrument?.kind ?? "pluck");
}

/** Does the track sound? As klang_core: mute wins; once anything is solo, only solo tracks sound. */
export function audible(p: Project, tr: Track): boolean {
  const group = (x: Track) => (x.group ? p.groups?.find((g) => g.id === x.group) : undefined);
  const muted = (x: Track) => x.mute || !!group(x)?.mute;
  const solo = (x: Track) => x.solo || !!group(x)?.solo;
  const anySolo = p.tracks.some(solo);
  return !muted(tr) && (!anySolo || solo(tr));
}

/** Commands that seat `which`; with `keep` around the places already taken by the others. */
function seatCommands(p: Project, which: Track[], keep: boolean): Command[] {
  const ids = new Set(which.map((x) => x.id));
  const taken = keep ? p.tracks.filter((x) => x.place && !ids.has(x.id)).map((x) => x.place!) : [];
  const seats = seatOrchestra(which.map((x) => ({ id: x.id, kind: kindOf(x) })), taken);
  return which.map((x) => ({ type: "setTrack", trackId: x.id, patch: { place: seats.get(x.id)! } }));
}

/** How loud a track sounds at `beat` (0 … 1): the strongest note there, or a recording playing. */
function sounding(tr: Track, beat: number, bpm: number): number {
  let best = 0;
  for (const c of tr.clips) {
    const local = beat - c.startBeats;
    if (local < 0 || local >= clipLengthBeats(c, bpm)) continue;
    if (c.source.type === "audio") return 0.7;
    for (const n of c.source.notes) if (n.startBeats <= local && local < n.startBeats + n.lengthBeats) best = Math.max(best, n.velocity / 127);
  }
  return best;
}

/** A colour `#rrggbb` moved towards white (`to` 255) or black (0). */
function shade(hex: string, to: number, amount: number): string {
  const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return hex;
  const n = parseInt(m[1]!, 16);
  const [r, g, b] = [n >> 16, (n >> 8) & 255, n & 255].map((x) => Math.round(x + (to - x) * amount));
  return `rgb(${r},${g},${b})`;
}

/** Points of a horizontal circle (metres). */
function circle(c: Vec3, r: number, n = 20): Vec3[] {
  return Array.from({ length: n }, (_, k) => v3(c.x + r * Math.cos((2 * Math.PI * k) / n), c.y, c.z + r * Math.sin((2 * Math.PI * k) / n)));
}

/**
 * Commands of one drag gesture, sent one after the other: while one is on its way only
 * the newest waits; the first one makes an undo step, the following ones merge into it.
 */
function gesture() {
  let sent = false;
  let busy = false;
  let next: Command | null = null;
  const settled: Array<() => void> = [];
  const pump = async () => {
    busy = true;
    while (next) {
      const c = next;
      next = null;
      await run(c, sent);
      sent = true;
    }
    busy = false;
    settled.splice(0).forEach((f) => f());
  };
  return {
    send(c: Command) {
      next = c;
      if (!busy) void pump();
    },
    /** Resolves once everything sent has arrived. */
    idle(): Promise<void> {
      return busy ? new Promise((r) => settled.push(r)) : Promise.resolve();
    },
  };
}

interface CamState {
  cam: Camera;
  preset: CameraPreset | null;
  /** The podium view follows the listener's head until the view is turned by hand. */
  follow: boolean;
  /** Frame the room's content at the next drawing (when the canvas size is known). */
  frame?: boolean;
}

function loadCam(): CamState {
  try {
    const s = JSON.parse(localStorage.getItem(CAM_KEY) ?? "null");
    if (s?.cam && typeof s.cam.yaw === "number" && s.cam.target) {
      const c = s.cam;
      return { cam: { target: v3(c.target.x, c.target.y, c.target.z), yaw: c.yaw, pitch: c.pitch, dist: c.dist, fov: c.fov }, preset: s.preset ?? null, follow: !!s.follow };
    }
  } catch {
    /* a broken entry: start over */
  }
  return { cam: presetCamera("hall"), preset: "hall", follow: false, frame: true };
}

/**
 * What a view from the buttons frames: the players, the head with its knob, the desk – and
 * at least the front row's arc, so an empty room still shows where the orchestra will sit.
 */
function framed(p: Project | null, st: Stage): Vec3[] {
  const pts: Vec3[] = [];
  for (const tr of p?.tracks ?? []) if (tr.place) pts.push(v3(tr.place.x, tr.place.y + BODY, tr.place.z), v3(tr.place.x, 0, tr.place.z));
  const l = v3(st.listener.x, st.listener.y, st.listener.z);
  pts.push(l, v3(l.x, 0, l.z), add(l, scale(headAxes(st.yaw).forward, YAW_REACH)));
  pts.push(deskAt(-1, -1), deskAt(1, -1), deskAt(1, 1), deskAt(-1, 1));
  for (const a of [-70, 0, 70]) pts.push(v3(3.5 * Math.sin((a * Math.PI) / 180), 0, 3.5 * Math.cos((a * Math.PI) / 180)));
  return pts;
}

// ---------------------------------------------------------------- The score on the desk

interface ScoreLayout {
  rows: number[];
  rowH: number;
  totalBeats: number;
}

function scoreX(beat: number, total: number): number {
  return SCORE.left + ((SCORE.right - SCORE.left) * beat) / total;
}

/** All tracks of the piece one below the other, like a conductor's score, the bars across. */
function drawScore(tex: HTMLCanvasElement, p: Project | null, selId: number | null): ScoreLayout {
  const c = tex.getContext("2d")!;
  c.setTransform(1, 0, 0, 1, 0, 0);
  c.fillStyle = "#f4eedf";
  c.fillRect(0, 0, TEX_W, TEX_H);
  c.strokeStyle = "#cdbf9f";
  c.lineWidth = 6;
  c.strokeRect(3, 3, TEX_W - 6, TEX_H - 6);
  const tracks = p?.tracks ?? [];
  const bpm = p?.tempoBpm ?? 120;
  const bpb = p?.beatsPerBar ?? 4;
  let end = 0;
  for (const tr of tracks) for (const cl of tr.clips) end = Math.max(end, cl.startBeats + clipLengthBeats(cl, bpm));
  const bars = Math.max(4, Math.ceil(end / bpb - 1e-6));
  const totalBeats = bars * bpb;
  c.fillStyle = "#2b2620";
  c.textBaseline = "alphabetic";
  c.font = "700 26px Georgia, 'Times New Roman', serif";
  c.fillText(p?.name ?? "", 24, 42, SCORE.right - 260);
  c.font = "500 18px Georgia, 'Times New Roman', serif";
  c.textAlign = "right";
  c.fillText(`♩ = ${Math.round(bpm)} · ${bpb}/${p?.beatUnit ?? 4}`, SCORE.right, 40);
  c.textAlign = "left";
  const n = tracks.length;
  const rowH = n ? (SCORE.bottom - SCORE.top) / n : 0;
  if (!n) {
    c.fillStyle = "#8c8272";
    c.font = "italic 22px Georgia, serif";
    c.fillText(t("No tracks yet"), SCORE.left, (SCORE.top + SCORE.bottom) / 2);
    return { rows: [], rowH, totalBeats };
  }
  // bars
  const every = bars > 96 ? 16 : bars > 48 ? 8 : bars > 16 ? 4 : 1;
  c.font = "500 12px system-ui, sans-serif";
  for (let b = 0; b <= bars; b++) {
    const x = scoreX(b * bpb, totalBeats);
    c.strokeStyle = b % 4 === 0 ? "#b4a582" : "#d8ccb0";
    c.lineWidth = b % 4 === 0 ? 1.4 : 0.8;
    c.beginPath();
    c.moveTo(x, SCORE.top);
    c.lineTo(x, SCORE.bottom);
    c.stroke();
    if (b < bars && b % every === 0) {
      c.fillStyle = "#8c8272";
      c.fillText(String(b + 1), x + 3, SCORE.top - 5);
    }
  }
  tracks.forEach((tr, i) => {
    const top = SCORE.top + i * rowH;
    const on = audible(p!, tr);
    if (tr.id === selId) {
      c.fillStyle = "rgba(255, 180, 84, .28)";
      c.fillRect(8, top, SCORE.right - 8, rowH);
    }
    c.strokeStyle = "#d2c5a6";
    c.lineWidth = 1;
    c.beginPath();
    c.moveTo(16, top + rowH);
    c.lineTo(SCORE.right, top + rowH);
    c.stroke();
    c.globalAlpha = on ? 1 : 0.35;
    // name
    const fs = clamp(rowH * 0.42, 9, 20);
    c.fillStyle = tr.color;
    c.fillRect(18, top + rowH * 0.2, 8, rowH * 0.6);
    c.fillStyle = "#2b2620";
    c.font = `600 ${fs}px system-ui, sans-serif`;
    c.textBaseline = "middle";
    let name = tr.name;
    while (name.length > 1 && c.measureText(name).width > SCORE.left - 46) name = name.slice(0, -1);
    c.fillText(name === tr.name ? name : `${name}…`, 34, top + rowH / 2);
    c.textBaseline = "alphabetic";
    // notes and recordings
    let lo = 127;
    let hi = 0;
    for (const cl of tr.clips) if (cl.source.type === "notes") for (const nt of cl.source.notes) [lo, hi] = [Math.min(lo, nt.pitch), Math.max(hi, nt.pitch)];
    if (lo > hi) [lo, hi] = [60, 60];
    [lo, hi] = [lo - 1, hi + 1];
    const step = (rowH - 6) / (hi - lo + 1);
    const ink = shade(tr.color, 0, 0.35);
    for (const cl of tr.clips) {
      const x0 = scoreX(cl.startBeats, totalBeats);
      if (cl.source.type === "audio") {
        const x1 = scoreX(cl.startBeats + clipLengthBeats(cl, bpm), totalBeats);
        c.fillStyle = tr.color;
        c.globalAlpha = on ? 0.35 : 0.12;
        c.fillRect(x0, top + 3, Math.max(1, x1 - x0), rowH - 6);
        c.globalAlpha = on ? 1 : 0.35;
        c.strokeStyle = ink;
        c.strokeRect(x0, top + 3, Math.max(1, x1 - x0), rowH - 6);
        continue;
      }
      const len = cl.source.lengthBeats;
      c.fillStyle = ink;
      for (const nt of cl.source.notes) {
        if (nt.startBeats >= len) continue;
        const a = scoreX(cl.startBeats + nt.startBeats, totalBeats);
        const b = scoreX(cl.startBeats + Math.min(len, nt.startBeats + nt.lengthBeats), totalBeats);
        c.fillRect(a, top + 3 + (hi - nt.pitch) * step, Math.max(1.5, b - a - 0.6), Math.max(1.5, step));
      }
    }
    c.globalAlpha = 1;
  });
  return { rows: tracks.map((x) => x.id), rowH, totalBeats };
}

// ---------------------------------------------------------------- For tests

/** Where the objects were drawn last, in canvas pixels. */
let drawn: { canvas: HTMLCanvasElement; at: Map<string, Pt> } | null = null;

/**
 * Where an object of the room was drawn, in window coordinates (tests drag it there):
 * "listener", "yaw", "t:<track id>" or "row:<track id>" (its row of the score on the desk);
 * null if it isn't on the canvas.
 */
export function roomTarget(key: string): Pt | null {
  const p = drawn?.at.get(key);
  if (!p || !drawn) return null;
  const r = drawn.canvas.getBoundingClientRect();
  return p.x >= 0 && p.y >= 0 && p.x <= r.width && p.y <= r.height ? { x: r.left + p.x, y: r.top + p.y } : null;
}

// ---------------------------------------------------------------- The window

type Drag =
  | { kind: "object"; key: Key; x0: number; y0: number; moved: boolean; start: Place; grab: Vec3; scale0: number; send: ReturnType<typeof gesture>; overTray: boolean }
  | { kind: "camera"; mode: "orbit" | "pan"; x: number; y: number; x0: number; y0: number; moved: boolean; row: { id: number; beat: number } | null };

export function roomPanel(): { el: HTMLElement; update(): void } {
  const canvas = h("canvas", { class: "room-canvas" });
  const info = h("div", { class: "room-info" });
  const offText = h("span", {});
  const offBtn = h("button", { class: "btn small", onclick: () => toggleRoom() }, t("Switch on"));
  const off = h("div", { class: "room-off" }, offText, offBtn);

  const sw = h(
    "button",
    {
      class: "room-switch",
      role: "switch",
      title: t("Room sound: where the tracks sit and where the listener stands decide pan, level, reverb and when each ear hears them – in place of the tracks' pan"),
      onclick: () => toggleRoom(),
    },
    h("span", { class: "switch" }), icon("room"), h("span", { class: "lbl" }, t("Room sound")),
  );
  const PRESETS: Array<[CameraPreset, string, string]> = [
    ["hall", t("Hall"), t("View over the conductor's shoulder into the hall")],
    ["conductor", t("Podium"), t("View from the listener's head – the score on the desk in front")],
    ["above", t("From above"), t("The hall seen from above, like a seating plan")],
  ];
  const camBtns = PRESETS.map(([id, label, title]) => h("button", { class: "seg-btn", "data-cam": id, title, onclick: () => setPreset(id) }, label));
  const seatBtn = h("button", { class: "btn small room-seat", title: t("Seat all tracks anew like an orchestra: each in its row by instrument"), onclick: () => seatAll() }, t("Seat anew"));
  const editBtn = h("button", { class: "btn small room-edit", title: t("Edit the selected track: its sound (instruments) or its clip (recordings)"), onclick: () => edit() }, t("Edit"));
  const bar = h("div", { class: "room-bar" }, sw, h("div", { class: "seg mini room-cams", title: t("View") }, ...camBtns), h("span", { class: "grow" }), seatBtn, editBtn);

  const chips = h("div", { class: "room-chips" });
  const seatRest = h("button", { class: "btn small", title: t("Give every track outside the room a free seat in its row"), onclick: () => seatUnplaced() }, t("Seat in the room"));
  const tray = h(
    "div",
    { class: "room-tray", title: t("Drag a track into the room – or a player out of the room onto this bar") },
    h("span", { class: "room-tray-label" }, t("Not in the room:")),
    h("span", { class: "room-drop-hint" }, t("Drop here to take it out of the room")),
    chips,
    seatRest,
  );
  const stageEl = h("div", { class: "room-stage" }, canvas, off, tray, info);
  const el = h("div", { class: "room" }, bar, stageEl);

  let cs = loadCam();
  let view: View | null = null;
  let hits: Hit<Key>[] = [];
  let hover: Key | null = null;
  let drag: Drag | null = null;
  /** Places while dragging (shown before the core has them). */
  const moved = new Map<Key, Place>();
  let turned: number | null = null;
  const tex = document.createElement("canvas");
  tex.width = TEX_W;
  tex.height = TEX_H;
  let texFor: unknown = null;
  let texSel: number | null = null;
  let score: ScoreLayout = { rows: [], rowH: 0, totalBeats: 16 };
  let raf = 0;
  let chipsFor = "";

  const visible = () => canvas.isConnected && visiblePanels.peek().has("raum");
  const schedule = () => {
    if (!raf) raf = requestAnimationFrame(draw);
  };
  const saveCam = () => {
    try {
      localStorage.setItem(CAM_KEY, JSON.stringify(cs));
    } catch {
      /* private mode */
    }
  };

  const roomOn = (p: Project | null) => !!p?.stage?.on;
  const stageNow = (p: Project | null): Stage => {
    const st = p?.stage ?? DEFAULT_STAGE;
    return { ...st, listener: moved.get("listener") ?? st.listener, yaw: turned ?? st.yaw };
  };
  const placeOf = (tr: Track): Place | null => moved.get(trackKey(tr.id)) ?? tr.place ?? null;
  /** The room to change: as it is, or – never set up yet – the podium setup, still switched off. */
  const baseStage = (p: Project): Stage => p.stage ?? { ...DEFAULT_STAGE, on: false };
  const camera = (p: Project | null): Camera => (cs.follow ? presetCamera("conductor", stageNow(p)) : cs.cam);

  function setPreset(id: CameraPreset) {
    cs = { cam: presetCamera(id, stageNow(project())), preset: id, follow: id === "conductor", frame: id !== "conductor" };
    saveCam();
    update();
  }

  function toggleRoom() {
    const p = project();
    if (!p) return;
    if (p.stage?.on) {
      void run({ type: "batch", label: t("Room sound off"), commands: [{ type: "setProject", patch: { stage: { ...p.stage, on: false } } }] });
      return;
    }
    const stage: Stage = { ...(p.stage ?? DEFAULT_STAGE), on: true };
    // the first time everyone takes a seat; later the tracks outside the room stay outside
    const seat = p.stage ? [] : seatCommands(p, p.tracks.filter((x) => !x.place), true);
    void run({ type: "batch", label: t("Room sound on"), commands: [{ type: "setProject", patch: { stage } }, ...seat] }).then(reframe);
  }

  /** After seating: a view chosen from the buttons frames the orchestra anew. */
  function reframe() {
    if (cs.preset && !cs.follow) {
      cs = { ...cs, frame: true };
      schedule();
    }
  }

  function seatAll() {
    const p = project();
    if (p?.tracks.length) void run({ type: "batch", label: t("Seat the orchestra anew"), commands: seatCommands(p, p.tracks, false) }).then(reframe);
  }

  function seatUnplaced() {
    const p = project();
    const rest = p?.tracks.filter((x) => !x.place) ?? [];
    if (p && rest.length) void run({ type: "batch", label: t("Seat in the room"), commands: seatCommands(p, rest, true) });
  }

  function edit() {
    const tr = project()?.tracks.find((x) => x.id === selection.peek()?.trackId);
    if (tr) showPanel(tr.kind === "instrument" ? "klang" : "clip");
  }

  const local = (e: { clientX: number; clientY: number }) => {
    const r = canvas.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const overTray = (e: PointerEvent) => {
    if (tray.hidden) return false;
    const r = tray.getBoundingClientRect();
    return e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
  };

  /** The row of the score (and the beat across it) under a canvas point. */
  function scoreAt(x: number, y: number): { id: number; beat: number } | null {
    if (!view || !score.rows.length || dot(sub(view.eye, deskAt(0, 0)), deskNormal()) <= 0) return null;
    const q = deskPoint(view, x, y);
    if (!q) return null;
    const tx = ((q.u + 1) / 2) * TEX_W;
    const ty = ((1 - q.w) / 2) * TEX_H;
    if (ty < SCORE.top || ty >= SCORE.bottom) return null;
    const id = score.rows[Math.floor((ty - SCORE.top) / score.rowH)];
    const beat = clamp(((tx - SCORE.left) / (SCORE.right - SCORE.left)) * score.totalBeats, 0, score.totalBeats);
    return id == null ? null : { id, beat: tx < SCORE.left ? -1 : beat };
  }

  // ------------------------------------------------------------ Pointer

  canvas.addEventListener("contextmenu", (e) => e.preventDefault());
  canvas.addEventListener("pointerdown", (e) => {
    if (!view || drag) return;
    const { x, y } = local(e);
    canvas.setPointerCapture(e.pointerId);
    const p = project();
    const key = e.button === 0 ? pick(hits, x, y) : null;
    if (key && p) {
      const st = stageNow(p);
      const tr = p.tracks.find((t) => t.id === keyTrack(key));
      const start = key === "listener" || key === "yaw" ? st.listener : tr ? placeOf(tr) : null;
      if (start) {
        const hit = onPlane(rayAt(view, x, y), start.y);
        const sc = toScreen(view, v3(start.x, start.y, start.z))?.scale ?? 40;
        drag = { kind: "object", key, x0: x, y0: y, moved: false, start, grab: hit ? sub(v3(start.x, start.y, start.z), hit) : v3(0, 0, 0), scale0: sc, send: gesture(), overTray: false };
        return;
      }
    }
    const row = e.button === 0 && !e.shiftKey ? scoreAt(x, y) : null;
    drag = { kind: "camera", mode: e.button === 0 && !e.shiftKey ? "orbit" : "pan", x, y, x0: x, y0: y, moved: false, row };
  });

  canvas.addEventListener("pointermove", (e) => {
    const { x, y } = local(e);
    if (!drag) {
      const k = view ? pick(hits, x, y) : null;
      const row = !k ? scoreAt(x, y) : null;
      canvas.style.cursor = k ? "grab" : row ? "pointer" : "";
      if (k !== hover) {
        hover = k;
        schedule();
      }
      return;
    }
    if (!drag.moved && Math.hypot(x - drag.x0, y - drag.y0) < 4) return;
    drag.moved = true;
    if (drag.kind === "camera") {
      if (cs.follow) cs = { ...cs, cam: camera(project()), follow: false };
      cs = { ...cs, preset: null, cam: drag.mode === "orbit" ? orbit(cs.cam, -(x - drag.x), y - drag.y) : view ? pan(cs.cam, view, x - drag.x, y - drag.y) : cs.cam };
      drag.x = x;
      drag.y = y;
      update();
      return;
    }
    moveObject(drag, x, y, e);
  });

  function moveObject(d: Extract<Drag, { kind: "object" }>, x: number, y: number, e: PointerEvent) {
    const p = project();
    if (!p || !view) return;
    canvas.style.cursor = "grabbing";
    const st = stageNow(p);
    if (d.key === "yaw") {
      const at = onPlane(rayAt(view, x, y), st.listener.y);
      if (!at) return;
      turned = Math.round(yawToward(st.listener, at));
      d.send.send({ type: "batch", label: t("Turn the listener"), commands: [{ type: "setProject", patch: { stage: { ...baseStage(p), listener: st.listener, yaw: turned } } }] });
      schedule();
      return;
    }
    const cur = moved.get(d.key) ?? d.start;
    let next: Place;
    if (e.shiftKey) {
      next = clampPlace({ x: cur.x, y: d.start.y + (d.y0 - y) / d.scale0, z: cur.z });
    } else {
      const at = onPlane(rayAt(view, x, y), d.start.y);
      if (!at) return;
      next = clampPlace({ x: at.x + d.grab.x, y: cur.y, z: at.z + d.grab.z });
    }
    const id = keyTrack(d.key);
    if (id != null && !tray.classList.contains("dragging")) {
      tray.classList.add("dragging");
      tray.hidden = false;
    }
    d.overTray = id != null && overTray(e);
    tray.classList.toggle("drop", d.overTray);
    if (d.overTray) return;
    moved.set(d.key, next);
    if (id != null) d.send.send({ type: "setTrack", trackId: id, patch: { place: next } });
    else d.send.send({ type: "batch", label: t("Move the listener"), commands: [{ type: "setProject", patch: { stage: { ...baseStage(p), listener: next, yaw: st.yaw } } }] });
    schedule();
  }

  const finish = async (e: PointerEvent) => {
    const d = drag;
    if (!d) return;
    drag = null;
    if (canvas.hasPointerCapture(e.pointerId)) canvas.releasePointerCapture(e.pointerId);
    canvas.style.cursor = "";
    if (d.kind === "camera") {
      if (d.moved) saveCam();
      else if (d.row && e.type === "pointerup") {
        selection.value = { trackId: d.row.id, clipId: null };
        if (d.row.beat >= 0) seekBeats(d.row.beat);
      }
      return;
    }
    tray.classList.remove("drop", "dragging");
    const id = keyTrack(d.key);
    if (!d.moved) {
      // a click: the player on or off, and its track ready to edit
      const tr = id != null ? project()?.tracks.find((x) => x.id === id) : undefined;
      if (tr && e.type === "pointerup") {
        selection.value = { trackId: tr.id, clipId: null };
        void run({ type: "setTrack", trackId: tr.id, patch: { mute: !tr.mute } });
      }
      return;
    }
    if (d.overTray && id != null && e.type === "pointerup") d.send.send({ type: "setTrack", trackId: id, patch: { place: null } });
    await d.send.idle();
    moved.delete(d.key);
    turned = null;
    update();
  };
  canvas.addEventListener("pointerup", (e) => void finish(e));
  canvas.addEventListener("pointercancel", (e) => void finish(e));
  canvas.addEventListener("pointerleave", () => {
    if (!drag && hover) {
      hover = null;
      schedule();
    }
  });
  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    if (cs.follow) cs = { ...cs, cam: camera(project()), follow: false };
    const steps = clamp(e.deltaY / 100, -3, 3) || Math.sign(e.deltaY);
    cs = { ...cs, preset: null, cam: zoom(cs.cam, steps) };
    saveCam();
    update();
  };
  // A blocking wheel listener only while the room is shown: registered on the canvas of a
  // hidden panel, it kept the desktop app's WebView from handing Ctrl+wheel to other panels
  // (the library's note roll no longer zoomed).
  let wheelOn = false;
  effect(() => {
    const on = visiblePanels.value.has("raum");
    if (on === wheelOn) return;
    wheelOn = on;
    if (on) canvas.addEventListener("wheel", onWheel, { passive: false });
    else canvas.removeEventListener("wheel", onWheel);
  });

  // a track from the bar below dragged into the room
  function chip(tr: Track): HTMLElement {
    const c = h("button", { class: "chip room-chip", "data-track-id": String(tr.id), title: t("Drag into the room – a click gives it a free seat") }, h("span", { class: "dot", style: `background:${tr.color}` }), tr.name);
    let d: { x0: number; y0: number; moved: boolean; at: Place | null; y: number } | null = null;
    c.addEventListener("pointerdown", (e) => {
      c.setPointerCapture(e.pointerId);
      // as high as its seat would be (a seated player, the organ's pipes …)
      const p = project();
      const seat = p ? seatCommands(p, [tr], true)[0] : undefined;
      const y = seat?.type === "setTrack" ? (seat.patch.place?.y ?? 1.2) : 1.2;
      d = { x0: e.clientX, y0: e.clientY, moved: false, at: null, y };
    });
    c.addEventListener("pointermove", (e) => {
      if (!d || (!d.moved && Math.hypot(e.clientX - d.x0, e.clientY - d.y0) < 4)) return;
      d.moved = true;
      const r = canvas.getBoundingClientRect();
      const inside = e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
      const at = inside && view ? onPlane(rayAt(view, e.clientX - r.left, e.clientY - r.top), d.y) : null;
      d.at = at ? clampPlace({ x: at.x, y: d.y, z: at.z }) : null;
      if (d.at) moved.set(trackKey(tr.id), d.at);
      else moved.delete(trackKey(tr.id));
      schedule();
    });
    const end = async (e: PointerEvent) => {
      if (!d) return;
      const { moved: dragged, at } = d;
      d = null;
      const p = project();
      if (!p || e.type !== "pointerup") {
        moved.delete(trackKey(tr.id));
        schedule();
        return;
      }
      if (!dragged) await run({ type: "batch", label: t("Seat in the room"), commands: seatCommands(p, [tr], true) });
      else if (at) await run({ type: "setTrack", trackId: tr.id, patch: { place: at } });
      moved.delete(trackKey(tr.id));
      update();
    };
    c.addEventListener("pointerup", (e) => void end(e));
    c.addEventListener("pointercancel", (e) => void end(e));
    return c;
  }

  // ------------------------------------------------------------ Drawing

  function draw() {
    raf = 0;
    if (!visible()) return;
    const { ctx, w, h: H } = fitCanvas(canvas);
    if (w < 20 || H < 20) return;
    const p = project();
    const snap = snapshot.peek();
    const st = stageNow(p);
    const on = roomOn(p);
    if (cs.frame && !cs.follow) {
      cs = { ...cs, cam: frame(cs.cam, framed(p, st), w, H, 0.09), frame: false };
      saveCam();
    }
    const v = makeView(camera(p), w, H);
    view = v;
    const selId = selection.peek()?.trackId ?? null;
    if (snap !== texFor || selId !== texSel) {
      score = drawScore(tex, p, selId);
      texFor = snap;
      texSel = selId;
    }
    const at = new Map<string, Pt>();
    const newHits: Hit<Key>[] = [];

    // background, floor, grid, the rows of the orchestra, the hall's edges
    const bg = ctx.createLinearGradient(0, 0, 0, H);
    bg.addColorStop(0, "#121621");
    bg.addColorStop(1, "#0a0c11");
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, w, H);
    const floor = projectPolygon(v, [v3(-HALL.x, 0, HALL.zFront), v3(HALL.x, 0, HALL.zFront), v3(HALL.x, 0, HALL.zBack), v3(-HALL.x, 0, HALL.zBack)]);
    if (floor) {
      ctx.fillStyle = on ? "#161c28" : "#14171f";
      poly(ctx, floor);
      ctx.fill();
    }
    const line = (a: Vec3, b: Vec3) => {
      const s = projectSegment(v, a, b);
      if (!s) return;
      ctx.moveTo(s[0].x, s[0].y);
      ctx.lineTo(s[1].x, s[1].y);
    };
    ctx.lineWidth = 1;
    ctx.strokeStyle = "rgba(255,255,255,.05)";
    ctx.beginPath();
    for (let x = -HALL.x; x <= HALL.x; x += 2) line(v3(x, 0, HALL.zFront), v3(x, 0, HALL.zBack));
    for (let z = HALL.zFront; z <= HALL.zBack; z += 2) line(v3(-HALL.x, 0, z), v3(HALL.x, 0, z));
    ctx.stroke();
    ctx.strokeStyle = "rgba(255,255,255,.07)";
    ctx.beginPath();
    for (const [x, z] of [[-HALL.x, HALL.zFront], [HALL.x, HALL.zFront], [HALL.x, HALL.zBack], [-HALL.x, HALL.zBack]] as const) line(v3(x, 0, z), v3(x, HALL.height, z));
    line(v3(-HALL.x, HALL.height, HALL.zBack), v3(HALL.x, HALL.height, HALL.zBack));
    line(v3(-HALL.x, HALL.height, HALL.zBack), v3(-HALL.x, HALL.height, HALL.zFront));
    line(v3(HALL.x, HALL.height, HALL.zBack), v3(HALL.x, HALL.height, HALL.zFront));
    ctx.stroke();
    ctx.setLineDash([4, 6]);
    ctx.strokeStyle = "rgba(255,180,84,.13)";
    ctx.beginPath();
    for (const r of [3.5, 6, 8.5, 11]) {
      for (let a = -80; a < 80; a += 5) {
        const [a0, a1] = [(a * Math.PI) / 180, ((a + 5) * Math.PI) / 180];
        line(v3(r * Math.sin(a0), 0, r * Math.cos(a0)), v3(r * Math.sin(a1), 0, r * Math.cos(a1)));
      }
    }
    ctx.stroke();
    ctx.setLineDash([]);

    // where the listener faces: a faint wedge on the floor
    const ax = headAxes(st.yaw);
    const l = v3(st.listener.x, st.listener.y, st.listener.z);
    const foot = v3(l.x, 0.01, l.z);
    const wedge = [foot];
    for (let a = -60; a <= 60; a += 10) {
      const r = (a * Math.PI) / 180;
      wedge.push(add(foot, add(scale(ax.forward, 3.2 * Math.cos(r)), scale(ax.right, 3.2 * Math.sin(r)))));
    }
    const wp = projectPolygon(v, wedge);
    if (wp) {
      ctx.fillStyle = on ? "rgba(110,231,216,.08)" : "rgba(110,231,216,.04)";
      poly(ctx, wp);
      ctx.fill();
    }

    // shadows and stems of the players and the head
    const players = (p?.tracks ?? []).flatMap((tr) => {
      const pl = placeOf(tr);
      return pl ? [{ tr, pos: v3(pl.x, pl.y, pl.z) }] : [];
    });
    const shadow = (c: Vec3, r: number) => {
      const s = projectPolygon(v, circle(v3(c.x, 0.005, c.z), r, 16));
      if (!s) return;
      poly(ctx, s);
      ctx.fill();
    };
    ctx.fillStyle = "rgba(0,0,0,.35)";
    for (const { pos } of players) shadow(pos, BODY * 0.9);
    shadow(l, HEAD * 1.1);
    ctx.lineWidth = 1.5;
    for (const { tr, pos } of players) {
      ctx.strokeStyle = shade(tr.color, 0, 0.3);
      ctx.beginPath();
      line(v3(pos.x, 0, pos.z), pos);
      ctx.stroke();
    }

    // the knob's circle around the head
    const eye = v.eye;
    const headHidden = Math.hypot(eye.x - l.x, eye.y - l.y, eye.z - l.z) < 0.7;
    if (!headHidden) {
      const ring = projectPolygon(v, circle(l, YAW_REACH, 36));
      if (ring) {
        ctx.setLineDash([3, 5]);
        ctx.strokeStyle = "rgba(110,231,216,.3)";
        poly(ctx, ring);
        ctx.stroke();
        ctx.setLineDash([]);
      }
    }

    // the objects, far ones first
    const bpm = p?.tempoBpm ?? 120;
    const st0 = status.peek();
    const beat = (st0.positionSecs * bpm) / 60;
    const items: Array<{ depth: number; paint: () => void }> = [];
    const depthOf = (q: Vec3) => dot(sub(q, eye), v.f);

    items.push({ depth: depthOf(v3(0, PODIUM.height / 2, 0)), paint: () => box(ctx, v, v3(-PODIUM.half, 0, -PODIUM.half), v3(PODIUM.half, PODIUM.height, PODIUM.half)) });
    items.push({
      depth: depthOf(deskAt(0, 0)),
      paint: () => {
        ctx.strokeStyle = "#3b4252";
        ctx.lineWidth = 3;
        ctx.beginPath();
        line(v3(0, 0, deskAt(0, -1).z), deskAt(0, -1));
        ctx.stroke();
        const front = dot(sub(eye, deskAt(0, 0)), deskNormal()) > 0;
        const face = projectPolygon(v, [deskAt(-1, -1), deskAt(1, -1), deskAt(1, 1), deskAt(-1, 1)]);
        if (!face) return;
        if (!front || !textured(ctx, v)) {
          ctx.fillStyle = front ? "#d9d2c0" : "#262b37";
          poly(ctx, face);
          ctx.fill();
        }
        ctx.strokeStyle = front ? "#5a5242" : "#3b4252";
        ctx.lineWidth = 1.5;
        poly(ctx, face);
        ctx.stroke();
        if (!front || !score.rows.length) return;
        // the playhead across the score, and the middle of each row (for tests)
        const u = (scoreX(clamp(beat, 0, score.totalBeats), score.totalBeats) / TEX_W) * 2 - 1;
        const [wt, wb] = [1 - (2 * SCORE.top) / TEX_H, 1 - (2 * SCORE.bottom) / TEX_H];
        const ph = projectSegment(v, deskAt(u, wt), deskAt(u, wb));
        if (ph) {
          ctx.strokeStyle = "#e0533d";
          ctx.lineWidth = 2;
          ctx.beginPath();
          ctx.moveTo(ph[0].x, ph[0].y);
          ctx.lineTo(ph[1].x, ph[1].y);
          ctx.stroke();
        }
        score.rows.forEach((id, i) => {
          const ty = SCORE.top + (i + 0.5) * score.rowH;
          const q = toScreen(v, deskAt((((SCORE.left + SCORE.right) / 2) / TEX_W) * 2 - 1, 1 - (2 * ty) / TEX_H));
          if (q) at.set(`row:${id}`, { x: q.x, y: q.y });
        });
      },
    });

    const labels: Array<() => void> = [];
    const deskFace = projectPolygon(v, [deskAt(-1, -1), deskAt(1, -1), deskAt(1, 1), deskAt(-1, 1)]);
    const deskDepth = depthOf(deskAt(0, 0));
    for (const { tr, pos } of players) {
      const pr = toScreen(v, pos);
      if (!pr) continue;
      const behindDesk = !!deskFace && pr.depth > deskDepth && inside(deskFace, pr.x, pr.y);
      const key = trackKey(tr.id);
      const R = clamp(BODY * pr.scale, 9, 64);
      const heard = p ? audible(p, tr) : true;
      const act = st0.playing && heard ? sounding(tr, beat, bpm) : 0;
      const sel = tr.id === selId;
      if (!behindDesk) {
        newHits.push({ key, x: pr.x, y: pr.y, r: R, depth: pr.depth });
        at.set(key, { x: pr.x, y: pr.y });
      }
      items.push({
        depth: pr.depth,
        paint: () => {
          ctx.save();
          if (!heard) ctx.globalAlpha = 0.45;
          if (act > 0) {
            ctx.shadowColor = tr.color;
            ctx.shadowBlur = 6 + 22 * act;
          }
          const g = ctx.createRadialGradient(pr.x - R * 0.35, pr.y - R * 0.4, R * 0.1, pr.x, pr.y, R);
          const col = heard ? tr.color : "#7b8394";
          g.addColorStop(0, shade(col, 255, 0.55));
          g.addColorStop(0.55, col);
          g.addColorStop(1, shade(col, 0, 0.5));
          ctx.fillStyle = g;
          ctx.beginPath();
          ctx.arc(pr.x, pr.y, R, 0, 2 * Math.PI);
          ctx.fill();
          ctx.shadowBlur = 0;
          if (!heard) {
            // muted: struck through
            ctx.strokeStyle = "rgba(15,17,22,.8)";
            ctx.lineWidth = Math.max(2, R * 0.16);
            ctx.beginPath();
            ctx.moveTo(pr.x - R * 0.55, pr.y + R * 0.55);
            ctx.lineTo(pr.x + R * 0.55, pr.y - R * 0.55);
            ctx.stroke();
          }
          ctx.restore();
          if (sel || hover === key) {
            ctx.strokeStyle = sel ? ACCENT : "rgba(255,255,255,.85)";
            ctx.lineWidth = sel ? 2.5 : 1.5;
            ctx.beginPath();
            ctx.arc(pr.x, pr.y, R + (sel ? 4 : 2), 0, 2 * Math.PI);
            ctx.stroke();
          }
          label(ctx, tr.name, pr.x, pr.y + R + 13, sel ? ACCENT : heard ? "#e6e9ef" : "#8a93a6");
        },
      });
    }

    if (!headHidden) {
      const hp = toScreen(v, l);
      if (hp) {
        const R = clamp(HEAD * hp.scale, 10, 46);
        newHits.push({ key: "listener", x: hp.x, y: hp.y, r: R, depth: hp.depth });
        at.set("listener", { x: hp.x, y: hp.y });
        items.push({ depth: hp.depth, paint: () => head(ctx, v, l, st.yaw, hp.x, hp.y, R, hover === "listener") });
        labels.push(() => label(ctx, t("Listener"), hp.x, hp.y + R + 13, TEAL));
        const kp = toScreen(v, add(l, scale(ax.forward, YAW_REACH)));
        if (kp) {
          newHits.push({ key: "yaw", x: kp.x, y: kp.y, r: 8, depth: kp.depth - 0.01 });
          at.set("yaw", { x: kp.x, y: kp.y });
          labels.push(() => {
            ctx.strokeStyle = "rgba(110,231,216,.55)";
            ctx.lineWidth = 1.5;
            ctx.beginPath();
            ctx.moveTo(hp.x, hp.y);
            ctx.lineTo(kp.x, kp.y);
            ctx.stroke();
            ctx.fillStyle = hover === "yaw" ? "#ffffff" : TEAL;
            ctx.beginPath();
            ctx.arc(kp.x, kp.y, 6.5, 0, 2 * Math.PI);
            ctx.fill();
            ctx.strokeStyle = "#0d0f14";
            ctx.lineWidth = 1.5;
            ctx.stroke();
          });
        }
      }
    }

    items.sort((a, b) => b.depth - a.depth).forEach((it) => it.paint());
    labels.forEach((f) => f());
    hits = newHits;
    drawn = { canvas, at };
    canvas.dataset.hover = hover ?? "";
    describe(p, st, on, selId);
    if (st0.playing && visible()) schedule();
  }

  /** The score on the desk's face, in small pieces so the perspective holds; false if part of it is behind the eye. */
  function textured(ctx: CanvasRenderingContext2D, v: View): boolean {
    const NX = 8;
    const NY = 4;
    const grid: Pt[][] = [];
    for (let j = 0; j <= NY; j++) {
      const row: Pt[] = [];
      for (let i = 0; i <= NX; i++) {
        const q = toScreen(v, deskAt(-1 + (2 * i) / NX, 1 - (2 * j) / NY));
        if (!q) return false;
        row.push(q);
      }
      grid.push(row);
    }
    const tri = (src: [Pt, Pt, Pt], dst: [Pt, Pt, Pt]) => {
      const m = affine(src, dst);
      if (!m) return;
      const cx = (dst[0].x + dst[1].x + dst[2].x) / 3;
      const cy = (dst[0].y + dst[1].y + dst[2].y) / 3;
      ctx.save();
      ctx.beginPath();
      dst.forEach((q, k) => {
        // a hair bigger, so no seams show between the pieces
        const d = Math.hypot(q.x - cx, q.y - cy) || 1;
        const [x, y] = [q.x + ((q.x - cx) / d) * 0.7, q.y + ((q.y - cy) / d) * 0.7];
        if (k) ctx.lineTo(x, y);
        else ctx.moveTo(x, y);
      });
      ctx.closePath();
      ctx.clip();
      ctx.transform(...m);
      const xs = src.map((s) => s.x);
      const ys = src.map((s) => s.y);
      const x0 = Math.max(0, Math.min(...xs) - 2);
      const y0 = Math.max(0, Math.min(...ys) - 2);
      const x1 = Math.min(TEX_W, Math.max(...xs) + 2);
      const y1 = Math.min(TEX_H, Math.max(...ys) + 2);
      ctx.drawImage(tex, x0, y0, x1 - x0, y1 - y0, x0, y0, x1 - x0, y1 - y0);
      ctx.restore();
    };
    for (let j = 0; j < NY; j++) {
      for (let i = 0; i < NX; i++) {
        const [sx0, sx1, sy0, sy1] = [(i * TEX_W) / NX, ((i + 1) * TEX_W) / NX, (j * TEX_H) / NY, ((j + 1) * TEX_H) / NY];
        const [a, b, c, d] = [grid[j]![i]!, grid[j]![i + 1]!, grid[j + 1]![i + 1]!, grid[j + 1]![i]!];
        tri([{ x: sx0, y: sy0 }, { x: sx1, y: sy0 }, { x: sx1, y: sy1 }], [a, b, c]);
        tri([{ x: sx0, y: sy0 }, { x: sx1, y: sy1 }, { x: sx0, y: sy1 }], [a, c, d]);
      }
    }
    return true;
  }

  /** The line under the room: what the pointer is on (or the selected track) and how it sounds from there. */
  function describe(p: Project | null, st: Stage, on: boolean, selId: number | null) {
    const focus: Key | null = hover ?? (drag?.kind === "object" ? drag.key : null) ?? (selId != null ? trackKey(selId) : null);
    let text = t("Drag to move · Shift+drag: height · click: on/off and select · drag the room: turn the view, right button: shift it · wheel: zoom");
    if (focus === "listener" || focus === "yaw") {
      text = t("Listener · {dist} m from the podium · facing {deg}°", { dist: Math.hypot(st.listener.x, st.listener.z).toFixed(1), deg: Math.round(st.yaw) });
    } else if (focus && p) {
      const tr = p.tracks.find((x) => x.id === keyTrack(focus));
      const mix = snapshot.peek()?.stageMix?.find((s) => s.trackId === tr?.id);
      if (tr && !placeOf(tr)) text = t("{name}: not in the room – it sounds with its own pan", { name: tr.name });
      else if (tr && !on) text = t("{name}: room sound is off – it sounds with its own pan", { name: tr.name });
      else if (tr && mix) {
        text = t("{name} · {dist} m · {pan} · {db} · room {room} % · ears {itd} ms apart", {
          name: tr.name,
          dist: mix.distance.toFixed(1),
          pan: fmtPan(mix.pan),
          db: fmtDb(mix.gainDb),
          room: Math.round(mix.far * 100),
          itd: Math.abs(mix.itdSecs * 1000).toFixed(2),
        });
      }
    }
    if (info.textContent !== text) info.textContent = text;
    canvas.dataset.info = text;
  }

  // ------------------------------------------------------------ State

  function update() {
    const p = project();
    const on = roomOn(p);
    sw.classList.toggle("on", on);
    sw.setAttribute("aria-checked", String(on));
    camBtns.forEach((b) => b.classList.toggle("on", b.dataset.cam === cs.preset));
    seatBtn.disabled = !p?.tracks.length || !p.stage;
    const sel = p?.tracks.find((x) => x.id === selection.peek()?.trackId);
    editBtn.disabled = !sel;
    off.hidden = on;
    offText.textContent = p?.stage
      ? t("Room sound is off – the tracks sound with their own pan.")
      : t("Switch on room sound: the tracks take their seats like an orchestra, and where they sit decides how they sound.");
    const rest = p?.stage ? p.tracks.filter((x) => !x.place) : [];
    const key = rest.map((x) => `${x.id}:${x.name}:${x.color}`).join("|");
    if (key !== chipsFor) {
      chipsFor = key;
      chips.replaceChildren(...rest.map(chip));
    }
    tray.hidden = !rest.length && !tray.classList.contains("dragging");
    schedule();
  }

  new ResizeObserver(() => schedule()).observe(canvas);
  effect(() => {
    if (visiblePanels.value.has("raum")) schedule();
  });
  let wasPlaying = false;
  effect(() => {
    const s = status.value;
    if ((s.playing || wasPlaying) && visible()) schedule();
    wasPlaying = s.playing;
  });

  update();
  return { el, update };
}

// ---------------------------------------------------------------- Shapes

function poly(ctx: CanvasRenderingContext2D, pts: readonly Pt[]): void {
  ctx.beginPath();
  pts.forEach((q, i) => (i ? ctx.lineTo(q.x, q.y) : ctx.moveTo(q.x, q.y)));
  ctx.closePath();
}

/** A name with a dark halo, so it reads on any background. */
function label(ctx: CanvasRenderingContext2D, text: string, x: number, y: number, color: string): void {
  ctx.font = "600 11px system-ui, sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.lineWidth = 3;
  ctx.strokeStyle = "rgba(10,12,17,.85)";
  ctx.strokeText(text, x, y);
  ctx.fillStyle = color;
  ctx.fillText(text, x, y);
  ctx.textAlign = "left";
  ctx.textBaseline = "alphabetic";
}

/** An upright box between two corners; only the faces towards the eye. */
function box(ctx: CanvasRenderingContext2D, v: View, lo: Vec3, hi: Vec3): void {
  const c = (x: number, y: number, z: number) => v3(x ? hi.x : lo.x, y ? hi.y : lo.y, z ? hi.z : lo.z);
  const faces: Array<{ n: Vec3; pts: Vec3[]; fill: string }> = [
    { n: v3(0, 1, 0), pts: [c(0, 1, 0), c(1, 1, 0), c(1, 1, 1), c(0, 1, 1)], fill: "#323a4b" },
    { n: v3(0, 0, -1), pts: [c(0, 0, 0), c(1, 0, 0), c(1, 1, 0), c(0, 1, 0)], fill: "#252b38" },
    { n: v3(0, 0, 1), pts: [c(0, 0, 1), c(1, 0, 1), c(1, 1, 1), c(0, 1, 1)], fill: "#252b38" },
    { n: v3(-1, 0, 0), pts: [c(0, 0, 0), c(0, 0, 1), c(0, 1, 1), c(0, 1, 0)], fill: "#1e2430" },
    { n: v3(1, 0, 0), pts: [c(1, 0, 0), c(1, 0, 1), c(1, 1, 1), c(1, 1, 0)], fill: "#1e2430" },
  ];
  const mid = scale(add(lo, hi), 0.5);
  for (const f of faces) {
    const fc = add(mid, v3(f.n.x * (hi.x - lo.x) * 0.5, f.n.y * (hi.y - lo.y) * 0.5, f.n.z * (hi.z - lo.z) * 0.5));
    if (dot(f.n, sub(v.eye, fc)) <= 0) continue;
    const s = projectPolygon(v, f.pts);
    if (!s) continue;
    ctx.fillStyle = f.fill;
    poly(ctx, s);
    ctx.fill();
    ctx.strokeStyle = "rgba(255,255,255,.08)";
    ctx.lineWidth = 1;
    ctx.stroke();
  }
}

/** The listener: a head with a microphone capsule at each ear and the nose showing where it faces. */
function head(ctx: CanvasRenderingContext2D, v: View, l: Vec3, yaw: number, x: number, y: number, R: number, hot: boolean): void {
  const ax = headAxes(yaw);
  const parts: Array<{ depth: number; paint: () => void }> = [];
  const depth = (q: Vec3) => dot(sub(q, v.eye), v.f);
  for (const side of [-1, 1]) {
    const q = add(l, scale(ax.right, side * HEAD * 0.98));
    const s = toScreen(v, q);
    if (!s) continue;
    const r = Math.max(3, R * 0.3);
    parts.push({
      depth: depth(q),
      paint: () => {
        ctx.fillStyle = "#1d2a33";
        ctx.beginPath();
        ctx.arc(s.x, s.y, r, 0, 2 * Math.PI);
        ctx.fill();
        ctx.strokeStyle = TEAL;
        ctx.lineWidth = 1.5;
        ctx.stroke();
        ctx.fillStyle = TEAL;
        ctx.beginPath();
        ctx.arc(s.x, s.y, r * 0.4, 0, 2 * Math.PI);
        ctx.fill();
      },
    });
  }
  const nq = add(l, scale(ax.forward, HEAD * 1.05));
  const ns = toScreen(v, nq);
  if (ns) {
    parts.push({
      depth: depth(nq),
      paint: () => {
        ctx.fillStyle = "#c9b49b";
        ctx.beginPath();
        ctx.arc(ns.x, ns.y, Math.max(2.5, R * 0.22), 0, 2 * Math.PI);
        ctx.fill();
      },
    });
  }
  parts.push({
    depth: depth(l),
    paint: () => {
      const g = ctx.createRadialGradient(x - R * 0.35, y - R * 0.4, R * 0.1, x, y, R);
      g.addColorStop(0, "#f6e8d6");
      g.addColorStop(0.6, "#d8bfa2");
      g.addColorStop(1, "#8d735a");
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(x, y, R, 0, 2 * Math.PI);
      ctx.fill();
      if (hot) {
        ctx.strokeStyle = "rgba(255,255,255,.85)";
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(x, y, R + 2, 0, 2 * Math.PI);
        ctx.stroke();
      }
    },
  });
  parts.sort((a, b) => b.depth - a.depth).forEach((p) => p.paint());
}
