// Geometry of the Room window (components/room.ts): a camera looking into the room
// (metres, x right, y up, z forward from the conductor's podium – as klang_core::stage),
// the projection onto the canvas, finding the point on the floor under the pointer,
// picking the nearest object, and where an orchestra sits by default.
// Pure functions without the DOM – tested in Node (tests/unit/roomgeo.test.mjs).

import type { InstrumentKind, Place, Stage } from "./types.js";

export interface Vec3 {
  x: number;
  y: number;
  z: number;
}

export const v3 = (x: number, y: number, z: number): Vec3 => ({ x, y, z });
export const add = (a: Vec3, b: Vec3): Vec3 => v3(a.x + b.x, a.y + b.y, a.z + b.z);
export const sub = (a: Vec3, b: Vec3): Vec3 => v3(a.x - b.x, a.y - b.y, a.z - b.z);
export const scale = (a: Vec3, s: number): Vec3 => v3(a.x * s, a.y * s, a.z * s);
export const dot = (a: Vec3, b: Vec3): number => a.x * b.x + a.y * b.y + a.z * b.z;
export const cross = (a: Vec3, b: Vec3): Vec3 => v3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x);
export const length = (a: Vec3): number => Math.hypot(a.x, a.y, a.z);
export const normalize = (a: Vec3): Vec3 => scale(a, 1 / (length(a) || 1));
const rad = (deg: number) => (deg * Math.PI) / 180;
const deg = (r: number) => (r * 180) / Math.PI;
const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/** The part of the room drawn and reachable by dragging (metres): the hall around the stage. */
export const HALL = { x: 16, zFront: -12, zBack: 16, height: 8 } as const;
/** The listener's ears on the podium (as klang_core::stage::PODIUM_EARS). */
export const PODIUM_EARS: Place = { x: 0, y: 1.7, z: 0 };
/** The room as set up the first time: on, the listener on the podium looking at the orchestra. */
export const DEFAULT_STAGE: Stage = { on: true, listener: PODIUM_EARS, yaw: 0 };
/** The eyes sit this much above the ears (metres). */
export const EYES_ABOVE_EARS = 0.15;
/** The conductor's desk with the score: centre, width and height of its tilted face (metres). */
export const DESK = { center: v3(0, 1.05, 1.4), width: 2.2, height: 1.1, tilt: 50 } as const;

/**
 * An orbit camera: it looks at `target` from `dist` metres away, from the direction `yaw`
 * (degrees clockwise seen from above; 0 = from behind the podium towards the orchestra)
 * and `pitch` degrees above the floor; `fov` is the vertical opening angle in degrees.
 */
export interface Camera {
  target: Vec3;
  yaw: number;
  pitch: number;
  dist: number;
  fov: number;
}

export type CameraPreset = "hall" | "conductor" | "above";

/** The camera's starting points: over the conductor's shoulder, at the desk, straight from above. */
export function presetCamera(p: CameraPreset, stage: Stage = DEFAULT_STAGE): Camera {
  if (p === "conductor") {
    // the listener's eyes (a hand above its ears), looking along its yaw down at the desk – the orchestra above it
    const l = stage.listener;
    const cam = { target: v3(0, 0, 0), yaw: stage.yaw, pitch: 24, dist: 4, fov: 62 };
    return { ...cam, target: add(v3(l.x, l.y + EYES_ABOVE_EARS, l.z), scale(cameraForward(cam), cam.dist)) };
  }
  if (p === "above") return { target: v3(0, 0, 4), yaw: 0, pitch: 89, dist: 30, fov: 50 };
  return { target: v3(0, 0.6, 5), yaw: 0, pitch: 50, dist: 17, fov: 50 };
}

/** What the camera needs to project: its eye, axes and focal length in pixels. */
export interface View {
  eye: Vec3;
  /** Forward, right and up of the image. */
  f: Vec3;
  r: Vec3;
  u: Vec3;
  focal: number;
  cx: number;
  cy: number;
  w: number;
  h: number;
}

/** Nearer than this to the eye is cut off (metres). */
export const NEAR = 0.15;
/** Lines and polygons are cut a hair in front of it, so the cut points still project. */
const CUT = NEAR * 1.01;
const UP = v3(0, 1, 0);

export function cameraForward(cam: Camera): Vec3 {
  const p = rad(clamp(cam.pitch, -89.5, 89.5));
  return v3(Math.sin(rad(cam.yaw)) * Math.cos(p), -Math.sin(p), Math.cos(rad(cam.yaw)) * Math.cos(p));
}

export function makeView(cam: Camera, w: number, h: number): View {
  const f = cameraForward(cam);
  const eye = sub(cam.target, scale(f, cam.dist));
  const r = normalize(cross(UP, f));
  const u = cross(f, r);
  return { eye, f, r, u, focal: h / 2 / Math.tan(rad(cam.fov) / 2), cx: w / 2, cy: h / 2, w, h };
}

/** A point of the room on the canvas: position, depth (metres along the view) and pixels per metre there. */
export interface Projected {
  x: number;
  y: number;
  depth: number;
  scale: number;
}

/** `null` behind the camera (or too close to it). */
export function project(v: View, p: Vec3): Projected | null {
  const d = sub(p, v.eye);
  const z = dot(d, v.f);
  if (z < NEAR) return null;
  const s = v.focal / z;
  return { x: v.cx + dot(d, v.r) * s, y: v.cy - dot(d, v.u) * s, depth: z, scale: s };
}

/** A line of the room on the canvas, cut at the near plane; `null` if all of it lies behind. */
export function projectSegment(v: View, a: Vec3, b: Vec3): [Projected, Projected] | null {
  const za = dot(sub(a, v.eye), v.f);
  const zb = dot(sub(b, v.eye), v.f);
  if (za < CUT && zb < CUT) return null;
  const pa = za < CUT ? cutAt(a, b, za, zb) : a;
  const pb = zb < CUT ? cutAt(b, a, zb, za) : b;
  const ra = project(v, pa);
  const rb = project(v, pb);
  return ra && rb ? [ra, rb] : null;
}

/** The point between `p` and `q` (depths `zp`, `zq`) at the cutting depth. */
const cutAt = (p: Vec3, q: Vec3, zp: number, zq: number) => add(p, scale(sub(q, p), (CUT - zp) / (zq - zp)));

/** A flat polygon of the room on the canvas, cut at the near plane; `null` if (almost) all of it lies behind. */
export function projectPolygon(v: View, pts: readonly Vec3[]): Projected[] | null {
  const kept: Vec3[] = [];
  const depth = (p: Vec3) => dot(sub(p, v.eye), v.f);
  pts.forEach((a, i) => {
    const b = pts[(i + 1) % pts.length]!;
    const [za, zb] = [depth(a), depth(b)];
    if (za >= CUT) kept.push(a);
    if (za >= CUT !== zb >= CUT) kept.push(cutAt(a, b, za, zb));
  });
  if (kept.length < 3) return null;
  const out = kept.map((p) => project(v, p));
  return out.every((p) => p) ? (out as Projected[]) : null;
}

/** A point on the canvas. */
export interface Pt {
  x: number;
  y: number;
}

/**
 * The canvas transform (as `setTransform(a, b, c, d, e, f)`) that takes the triangle `src`
 * (e.g. corners of an image) onto `dst`; `null` for a flat triangle.
 */
export function affine(src: readonly [Pt, Pt, Pt], dst: readonly [Pt, Pt, Pt]): [number, number, number, number, number, number] | null {
  const [s0, s1, s2] = src;
  const [d0, d1, d2] = dst;
  const [u1, v1, u2, v2] = [s1.x - s0.x, s1.y - s0.y, s2.x - s0.x, s2.y - s0.y];
  const [x1, y1, x2, y2] = [d1.x - d0.x, d1.y - d0.y, d2.x - d0.x, d2.y - d0.y];
  const det = u1 * v2 - u2 * v1;
  if (Math.abs(det) < 1e-12) return null;
  const a = (x1 * v2 - x2 * v1) / det;
  const c = (x2 * u1 - x1 * u2) / det;
  const b = (y1 * v2 - y2 * v1) / det;
  const d = (y2 * u1 - y1 * u2) / det;
  return [a, b, c, d, d0.x - a * s0.x - c * s0.y, d0.y - b * s0.x - d * s0.y];
}

/** Where a canvas point lies before the transform `m` (from {@link affine}); `null` if it can't be undone. */
export function unaffine(m: readonly number[], x: number, y: number): Pt | null {
  const [a, b, c, d, e, f] = m as [number, number, number, number, number, number];
  const det = a * d - b * c;
  if (Math.abs(det) < 1e-12) return null;
  const [px, py] = [x - e, y - f];
  return { x: (d * px - c * py) / det, y: (a * py - b * px) / det };
}

/** Is the point inside the polygon (even–odd rule)? */
export function inside(poly: readonly Pt[], x: number, y: number): boolean {
  let hit = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [a, b] = [poly[i]!, poly[j]!];
    if (a.y > y !== b.y > y && x < ((b.x - a.x) * (y - a.y)) / (b.y - a.y) + a.x) hit = !hit;
  }
  return hit;
}

/** The ray from the eye through a canvas point. */
export function rayAt(v: View, sx: number, sy: number): { o: Vec3; d: Vec3 } {
  const d = add(v.f, add(scale(v.r, (sx - v.cx) / v.focal), scale(v.u, (v.cy - sy) / v.focal)));
  return { o: v.eye, d: normalize(d) };
}

/** Up along the desk's tilted face. */
const deskUp = () => v3(0, Math.sin(rad(DESK.tilt)), Math.cos(rad(DESK.tilt)));

/** The point of the desk's face at (`u`, `w`), both −1 … 1: `u` to the right, `w` up the face. */
export function deskAt(u: number, w: number): Vec3 {
  return add(DESK.center, add(v3((u * DESK.width) / 2, 0, 0), scale(deskUp(), (w * DESK.height) / 2)));
}

/** The normal of the desk's face – towards the conductor (up and back). */
export function deskNormal(): Vec3 {
  const up = deskUp();
  return v3(0, up.z, -up.y);
}

/** The corners of the desk's face (bottom left, bottom right, top right, top left) – the score lies on it. */
export function deskCorners(): [Vec3, Vec3, Vec3, Vec3] {
  return [deskAt(-1, -1), deskAt(1, -1), deskAt(1, 1), deskAt(-1, 1)];
}

/** Where the ray through a canvas point meets the desk's face, as (`u`, `w`) like {@link deskAt}; `null` beside it. */
export function deskPoint(v: View, sx: number, sy: number): { u: number; w: number } | null {
  const ray = rayAt(v, sx, sy);
  const n = deskNormal();
  const den = dot(ray.d, n);
  if (Math.abs(den) < 1e-9) return null;
  const t = dot(sub(DESK.center, ray.o), n) / den;
  if (t <= 0) return null;
  const q = sub(add(ray.o, scale(ray.d, t)), DESK.center);
  const u = q.x / (DESK.width / 2);
  const w = dot(q, deskUp()) / (DESK.height / 2);
  return Math.abs(u) <= 1 && Math.abs(w) <= 1 ? { u, w } : null;
}

/** Where a ray meets the horizontal plane at height `y`; `null` if it never does (ahead of the eye). */
export function onPlane(ray: { o: Vec3; d: Vec3 }, y: number): Vec3 | null {
  if (Math.abs(ray.d.y) < 1e-9) return null;
  const t = (y - ray.o.y) / ray.d.y;
  return t > 0 ? add(ray.o, scale(ray.d, t)) : null;
}

/** The point at height `y` under a canvas point, kept inside the hall – where a dragged object goes. */
export function floorPoint(v: View, sx: number, sy: number, y: number): Place | null {
  const p = onPlane(rayAt(v, sx, sy), y);
  return p ? clampPlace({ x: p.x, y, z: p.z }) : null;
}

/** Inside the hall, rounded to centimetres. */
export function clampPlace(p: Place): Place {
  const cm = (v: number) => Math.round(v * 100) / 100;
  return { x: cm(clamp(p.x, -HALL.x, HALL.x)), y: cm(clamp(p.y, 0, HALL.height)), z: cm(clamp(p.z, HALL.zFront, HALL.zBack)) };
}

/** Degrees in (−180, 180]. */
export function normalizeYaw(d: number): number {
  const r = ((((d + 180) % 360) + 360) % 360) - 180;
  return r === -180 ? 180 : r;
}

/** The yaw that turns a head at `from` towards `to` (seen from above). */
export function yawToward(from: Place, to: Place): number {
  return normalizeYaw(deg(Math.atan2(to.x - from.x, to.z - from.z)));
}

/** Where a head at `l` looking along `yaw` has its right and forward on the floor. */
export function headAxes(yaw: number): { forward: Vec3; right: Vec3 } {
  const s = Math.sin(rad(yaw));
  const c = Math.cos(rad(yaw));
  return { forward: v3(s, 0, c), right: v3(c, 0, -s) };
}

/** Something drawn that can be hit: its key, place on the canvas, radius in pixels and depth. */
export interface Hit<K> {
  key: K;
  x: number;
  y: number;
  r: number;
  depth: number;
}

/** The nearest object under the canvas point (`slop` pixels of tolerance), or null. */
export function pick<K>(items: readonly Hit<K>[], sx: number, sy: number, slop = 4): K | null {
  let best: Hit<K> | null = null;
  for (const it of items) {
    if (Math.hypot(sx - it.x, sy - it.y) > it.r + slop) continue;
    if (!best || it.depth < best.depth) best = it;
  }
  return best ? best.key : null;
}

/**
 * The camera moved and pulled back just so far that all `pts` show on a canvas of
 * `w` × `h` pixels with `margin` (share of each side) to spare: aimed at the middle of
 * their floor plan, its direction and height kept.
 */
export function frame(cam: Camera, pts: readonly Vec3[], w: number, h: number, margin = 0.1): Camera {
  if (!pts.length || w <= 0 || h <= 0) return cam;
  const xs = pts.map((p) => p.x);
  const zs = pts.map((p) => p.z);
  const target = v3((Math.min(...xs) + Math.max(...xs)) / 2, cam.target.y, (Math.min(...zs) + Math.max(...zs)) / 2);
  const fits = (dist: number) => {
    const v = makeView({ ...cam, target, dist }, w, h);
    return pts.every((p) => {
      const q = project(v, p);
      return !!q && q.x >= w * margin && q.x <= w * (1 - margin) && q.y >= h * margin && q.y <= h * (1 - margin);
    });
  };
  let [lo, hi] = [2.5, 60];
  if (fits(lo)) return { ...cam, target, dist: lo };
  if (!fits(hi)) return { ...cam, target, dist: hi };
  for (let i = 0; i < 32; i++) {
    const mid = (lo + hi) / 2;
    if (fits(mid)) hi = mid;
    else lo = mid;
  }
  return { ...cam, target, dist: hi };
}

/** Turns the orbit camera: drag on the empty room (pixels → degrees), pitch between floor level and straight down. */
export function orbit(cam: Camera, dx: number, dy: number): Camera {
  return { ...cam, yaw: normalizeYaw(cam.yaw + dx * 0.3), pitch: clamp(cam.pitch + dy * 0.25, 5, 89) };
}

/** Zooms the camera (wheel steps; > 0 = farther away). */
export function zoom(cam: Camera, steps: number): Camera {
  return { ...cam, dist: clamp(cam.dist * Math.pow(1.12, steps), 2.5, 60) };
}

/** Moves the camera's target along the floor (pixels on the canvas of the view `v`). */
export function pan(cam: Camera, v: View, dx: number, dy: number): Camera {
  const perPx = cam.dist / v.focal;
  const right = normalize(v3(v.r.x, 0, v.r.z));
  const fwd = normalize(v3(v.f.x, 0, v.f.z));
  const moved = add(cam.target, add(scale(right, -dx * perPx), scale(fwd, dy * perPx)));
  return { ...cam, target: v3(clamp(moved.x, -HALL.x, HALL.x), cam.target.y, clamp(moved.z, HALL.zFront, HALL.zBack)) };
}

// ---------------------------------------------------------------- Seating an orchestra

/** What decides a track's seat: a recording ("audio") or its instrument. */
export type SeatKind = "audio" | InstrumentKind;

export interface Seatable {
  id: number;
  kind: SeatKind;
}

/** Rows in front of the podium as in an orchestra: radius (metres) and who sits there. */
const ROWS: { radius: number; kinds: SeatKind[] }[] = [
  { radius: 3.5, kinds: ["audio", "pluck", "harpsichord"] },
  { radius: 6, kinds: ["woodwind", "synth"] },
  { radius: 8.5, kinds: ["brass", "bass", "organ"] },
  { radius: 11, kinds: ["drums"] },
];
/** Height of the sound (metres): seated players; the organ's pipes up high, brass on risers. */
const HEIGHT: Record<SeatKind, number> = { audio: 1.6, pluck: 1.1, harpsichord: 1.0, woodwind: 1.2, synth: 1.2, brass: 1.5, bass: 1.1, organ: 4, drums: 1.0 };
/** Seats keep at least this far apart (metres). */
export const SEAT_GAP = 1.4;
/** A row spreads over at most this angle each side of the middle (degrees). */
const SPREAD = 70;
/** Angle between neighbours when a row has few seats (degrees). */
const STEP = 35;
/** An overfull row continues this much farther back. */
const ROW_STEP = 2.2;

function rowOf(kind: SeatKind): number {
  const i = ROWS.findIndex((r) => r.kinds.includes(kind));
  return i < 0 ? 1 : i;
}

function seatAt(radius: number, angle: number, kind: SeatKind): Place {
  return clampPlace({ x: radius * Math.sin(rad(angle)), y: HEIGHT[kind] ?? 1.2, z: radius * Math.cos(rad(angle)) });
}

const far = (p: Place, others: readonly Place[]) => others.every((o) => Math.hypot(p.x - o.x, p.z - o.z) >= SEAT_GAP);

/**
 * Seats for `tracks`. Without `taken` places, every row spreads its tracks evenly from
 * left to right in track order (a full row continues behind it); with `taken`, each
 * track gets the free seat of its row nearest the middle (alternating right and left).
 */
export function seatOrchestra(tracks: readonly Seatable[], taken: readonly Place[] = []): Map<number, Place> {
  const out = new Map<number, Place>();
  if (!taken.length) {
    const rows = ROWS.map(() => [] as Seatable[]);
    for (const t of tracks) rows[rowOf(t.kind)]!.push(t);
    rows.forEach((members, i) => {
      let radius = ROWS[i]!.radius;
      let rest = members;
      while (rest.length) {
        // the smallest angle between neighbours that keeps the gap, and how many fit on this arc
        const least = deg(2 * Math.asin(Math.min(1, SEAT_GAP / (2 * radius))));
        const fit = Math.floor((2 * SPREAD) / least) + 1;
        const here = rest.slice(0, fit);
        rest = rest.slice(fit);
        const step = here.length > 1 ? Math.max(least, Math.min(STEP, (2 * SPREAD) / (here.length - 1))) : 0;
        here.forEach((t, k) => out.set(t.id, seatAt(radius, (k - (here.length - 1) / 2) * step, t.kind)));
        radius += ROW_STEP;
      }
    });
    return out;
  }
  const used: Place[] = [...taken];
  for (const t of tracks) {
    const row = ROWS[rowOf(t.kind)]!;
    let seat: Place | null = null;
    for (let radius = row.radius; !seat && radius <= row.radius + 4 * ROW_STEP; radius += ROW_STEP) {
      for (let k = 0; !seat && k * 10 <= SPREAD; k++) {
        for (const a of k ? [k * 10, -k * 10] : [0]) {
          const p = seatAt(radius, a, t.kind);
          if (far(p, used)) {
            seat = p;
            break;
          }
        }
      }
    }
    seat ??= seatAt(row.radius, 0, t.kind);
    used.push(seat);
    out.set(t.id, seat);
  }
  return out;
}

// ---------------------------------------------------------------- Words for the mix

/** "−4.2 dB" (one decimal, a real minus sign). */
export function fmtDb(db: number): string {
  const v = Math.round(db * 10) / 10;
  return `${v > 0 ? "+" : v < 0 ? "−" : "±"}${Math.abs(v).toFixed(1)} dB`;
}

/** "L 35" / "C" / "R 80" as the pan of the track headers. */
export function fmtPan(p: number): string {
  if (Math.abs(p) < 0.01) return "C";
  return `${p < 0 ? "L" : "R"} ${Math.round(Math.abs(p) * 100)}`;
}
