// Geometry of the Room window (ui/src/roomgeo.ts): projection and the way back from the
// canvas into the room, cutting at the eye, the score's face on the desk, the texture
// transform, picking, the camera's limits and where an orchestra sits – straight from
// the build (ui/dist). How a place sounds is tested in Rust (klang_core::stage).
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  DESK, HALL, PODIUM_EARS, SEAT_GAP, affine, clampPlace, deskAt, deskCorners, deskNormal, deskPoint, dot, floorPoint, fmtDb, fmtPan,
  frame, headAxes, inside, makeView, normalizeYaw, orbit, pan, pick, presetCamera, project, projectPolygon, projectSegment, seatOrchestra, sub,
  unaffine, v3, yawToward, zoom,
} from "../../ui/dist/roomgeo.js";

const W = 800;
const H = 500;
const near = (a, b, eps = 1e-6) => Math.abs(a - b) <= eps;
const hall = () => makeView(presetCamera("hall"), W, H);

test("the camera's target lands in the middle of the canvas; right is right, up is up", () => {
  const cam = presetCamera("hall");
  const v = makeView(cam, W, H);
  const c = project(v, cam.target);
  assert.ok(near(c.x, W / 2) && near(c.y, H / 2), `centre ${c.x},${c.y}`);
  assert.ok(near(c.depth, cam.dist, 1e-9));
  const right = project(v, v3(cam.target.x + 1, cam.target.y, cam.target.z));
  assert.ok(right.x > c.x, "x to the right");
  const up = project(v, v3(cam.target.x, cam.target.y + 1, cam.target.z));
  assert.ok(up.y < c.y, "y upwards");
  // farther away, smaller
  const far = project(v, v3(cam.target.x, cam.target.y, cam.target.z + 10));
  assert.ok(far.scale < c.scale);
});

test("behind the eye nothing is drawn; a line through the eye's plane is cut, not lost", () => {
  const v = hall();
  const behind = sub(v.eye, v.f);
  assert.equal(project(v, behind), null);
  const front = v3(0, 0, 5);
  const seg = projectSegment(v, behind, front);
  assert.ok(seg, "the part in front stays");
  assert.ok(seg.every((p) => Number.isFinite(p.x) && Number.isFinite(p.y)));
  assert.equal(projectSegment(v, behind, sub(behind, v.f)), null, "all of it behind");
  // a polygon around the eye keeps its front part, with the cut corners
  const poly = projectPolygon(v, [v3(-5, 0, -30), v3(5, 0, -30), v3(5, 0, 10), v3(-5, 0, 10)]);
  assert.ok(poly && poly.length >= 4, "cut floor still a polygon");
});

test("the point under the pointer: floorPoint undoes the projection (to the centimetre)", () => {
  const v = hall();
  for (const p of [v3(3.5, 1.1, 6), v3(-7.2, 0, 2.4), v3(0, 4, 11)]) {
    const s = project(v, p);
    const back = floorPoint(v, s.x, s.y, p.y);
    assert.ok(near(back.x, p.x, 0.006) && near(back.z, p.z, 0.006) && back.y === p.y, `${JSON.stringify(back)} ≈ ${JSON.stringify(p)}`);
  }
  // above the horizon the floor is never reached
  assert.equal(floorPoint(v, W / 2, -2000, 0), null);
});

test("places stay in the hall and are rounded to centimetres", () => {
  assert.deepEqual(clampPlace({ x: 99, y: -3, z: -99 }), { x: HALL.x, y: 0, z: HALL.zFront });
  assert.deepEqual(clampPlace({ x: -99, y: 99, z: 99 }), { x: -HALL.x, y: HALL.height, z: HALL.zBack });
  assert.deepEqual(clampPlace({ x: 1.23456, y: 0.987, z: -2.001 }), { x: 1.23, y: 0.99, z: -2 });
});

test("the desk: its face looks at the conductor, deskPoint undoes deskAt, the corners are its edges", () => {
  const n = deskNormal();
  assert.ok(dot(n, sub(v3(PODIUM_EARS.x, PODIUM_EARS.y, PODIUM_EARS.z), DESK.center)) > 0, "facing the podium");
  assert.ok(dot(n, sub(v3(0, 1.5, 8), DESK.center)) < 0, "its back to the orchestra");
  const [bl, br, tr, tl] = deskCorners();
  assert.deepEqual([bl, br, tr, tl], [deskAt(-1, -1), deskAt(1, -1), deskAt(1, 1), deskAt(-1, 1)]);
  assert.ok(near(br.x - bl.x, DESK.width, 1e-9) && tl.y > bl.y && tl.z > bl.z, "tilted away at the top");
  for (const cam of [presetCamera("hall"), presetCamera("conductor")]) {
    const v = makeView(cam, W, H);
    for (const [u, w] of [[0, 0], [0.3, -0.4], [-0.9, 0.8]]) {
      const s = project(v, deskAt(u, w));
      const q = deskPoint(v, s.x, s.y);
      assert.ok(q && near(q.u, u, 1e-6) && near(q.w, w, 1e-6), `${u},${w} → ${JSON.stringify(q)}`);
    }
    // beside the desk: nothing
    const out = project(v, deskAt(1.3, 0));
    assert.equal(deskPoint(v, out.x, out.y), null);
  }
});

test("affine: the transform takes a texture's triangle onto the canvas; unaffine goes back", () => {
  const src = [{ x: 0, y: 0 }, { x: 128, y: 0 }, { x: 128, y: 64 }];
  const dst = [{ x: 10, y: 20 }, { x: 90, y: 35 }, { x: 70, y: 100 }];
  const m = affine(src, dst);
  const apply = ([a, b, c, d, e, f], p) => ({ x: a * p.x + c * p.y + e, y: b * p.x + d * p.y + f });
  src.forEach((p, i) => {
    const q = apply(m, p);
    assert.ok(near(q.x, dst[i].x, 1e-9) && near(q.y, dst[i].y, 1e-9));
    const back = unaffine(m, dst[i].x, dst[i].y);
    assert.ok(near(back.x, p.x, 1e-9) && near(back.y, p.y, 1e-9));
  });
  assert.notEqual(affine(src, [{ x: 0, y: 0 }, { x: 1, y: 1 }, { x: 2, y: 2 }]), null, "a flat target is still a (degenerate) transform");
  assert.equal(affine([{ x: 0, y: 0 }, { x: 1, y: 1 }, { x: 2, y: 2 }], dst), null, "a flat source has none");
  assert.equal(inside(dst, 60, 50), true);
  assert.equal(inside(dst, 5, 5), false);
});

test("pick: the nearest object under the pointer wins, with a little slop", () => {
  const items = [
    { key: "far", x: 100, y: 100, r: 20, depth: 12 },
    { key: "near", x: 110, y: 100, r: 10, depth: 4 },
  ];
  assert.equal(pick(items, 112, 100), "near");
  assert.equal(pick(items, 85, 100), "far");
  assert.equal(pick(items, 100, 123), "far", "inside its slop");
  assert.equal(pick(items, 300, 300), null);
});

test("the head: yaw towards a point, its axes, degrees kept in (−180, 180]", () => {
  assert.equal(yawToward({ x: 0, y: 0, z: 0 }, { x: 5, y: 0, z: 0 }), 90);
  assert.equal(yawToward({ x: 0, y: 0, z: 0 }, { x: 0, y: 0, z: -5 }), 180);
  assert.equal(yawToward({ x: 1, y: 0, z: 1 }, { x: 0, y: 0, z: 2 }), -45);
  const ax = headAxes(90);
  assert.ok(near(ax.forward.x, 1) && near(ax.forward.z, 0) && near(ax.right.z, -1), "facing +x, right is −z");
  const a0 = headAxes(0);
  assert.ok(near(a0.right.x, 1), "facing the orchestra, right is +x");
  assert.equal(normalizeYaw(270), -90);
  assert.equal(normalizeYaw(-180), 180);
  assert.equal(normalizeYaw(540), 180);
});

test("the camera: orbit keeps the pitch between the floor and straight down, zoom and pan stay in bounds", () => {
  let cam = presetCamera("hall");
  cam = orbit(cam, 0, -1000);
  assert.equal(cam.pitch, 5);
  cam = orbit(cam, 0, 1000);
  assert.equal(cam.pitch, 89);
  assert.equal(orbit(presetCamera("hall"), 600, 0).yaw, normalizeYaw(180));
  assert.equal(zoom(presetCamera("hall"), -100).dist, 2.5);
  assert.equal(zoom(presetCamera("hall"), 100).dist, 60);
  const v = hall();
  const moved = pan(presetCamera("hall"), v, -1e6, 0);
  assert.equal(moved.target.x, HALL.x, "panned to the wall, not through it");
  // the podium view sits at the listener's eyes and turns with it
  const c = presetCamera("conductor", { on: true, listener: { x: 2, y: 1.7, z: -1 }, yaw: 90 });
  const eye = makeView(c, W, H).eye;
  assert.ok(Math.hypot(eye.x - 2, eye.y - 1.85, eye.z + 1) < 1e-6, `eye ${JSON.stringify(eye)}`);
  assert.equal(c.yaw, 90);
});

test("frame: the view pulls back just so far that everything shows inside the margins", () => {
  const pts = [v3(-6, 1, 4), v3(6, 1, 4), v3(0, 1.5, 11), v3(0, 1.7, 0)];
  const inMargins = (cam, m) => {
    const v = makeView(cam, W, H);
    return pts.every((p) => {
      const q = project(v, p);
      return q && q.x >= W * m - 1e-6 && q.x <= W * (1 - m) + 1e-6 && q.y >= H * m - 1e-6 && q.y <= H * (1 - m) + 1e-6;
    });
  };
  for (const preset of ["hall", "above"]) {
    const cam = frame(presetCamera(preset), pts, W, H, 0.1);
    assert.ok(inMargins(cam, 0.1), `${preset}: all inside`);
    assert.ok(!inMargins({ ...cam, dist: cam.dist * 0.97 }, 0.1), `${preset}: not farther than needed`);
    assert.equal(cam.yaw, presetCamera(preset).yaw, "direction kept");
    assert.ok(near(cam.target.x, 0, 1e-9) && near(cam.target.z, 5.5, 1e-9), "aimed at the middle of the plan");
  }
  assert.deepEqual(frame(presetCamera("hall"), [], W, H), presetCamera("hall"), "nothing to frame: unchanged");
});

test("seating: rows by instrument, front to back; neighbours keep their distance", () => {
  const tracks = [
    { id: 1, kind: "audio" },
    { id: 2, kind: "pluck" },
    { id: 3, kind: "woodwind" },
    { id: 4, kind: "brass" },
    { id: 5, kind: "drums" },
    { id: 6, kind: "pluck" },
    { id: 7, kind: "organ" },
  ];
  const seats = seatOrchestra(tracks);
  const r = (id) => Math.hypot(seats.get(id).x, seats.get(id).z);
  assert.equal(seats.size, tracks.length);
  assert.ok(r(1) < r(3) && r(3) < r(4) && r(4) < r(5), "audio < woodwind < brass < drums");
  assert.ok(seats.get(7).y > 3, "the organ's pipes up high");
  for (const s of seats.values()) assert.ok(s.z > 0, "all in front of the podium");
  const all = [...seats.values()];
  for (let i = 0; i < all.length; i++) {
    for (let j = i + 1; j < all.length; j++) assert.ok(Math.hypot(all[i].x - all[j].x, all[i].z - all[j].z) >= SEAT_GAP - 0.02, `seats ${i} and ${j} too close`);
  }
  // three in a row spread symmetrically, in track order from left to right
  const row = seatOrchestra([{ id: 1, kind: "pluck" }, { id: 2, kind: "pluck" }, { id: 3, kind: "pluck" }]);
  assert.ok(row.get(1).x < 0 && near(row.get(2).x, 0, 0.01) && row.get(3).x > 0);
  assert.ok(near(row.get(1).x, -row.get(3).x, 0.011));
  // a full row continues behind it
  const many = seatOrchestra(Array.from({ length: 30 }, (_, i) => ({ id: i + 1, kind: "drums" })));
  const radii = new Set([...many.values()].map((s) => Math.round(Math.hypot(s.x, s.z))));
  assert.ok(radii.size >= 2, "more than one row");
});

test("seating around taken places: a free seat nearest the middle of its row", () => {
  const taken = [{ x: 0, y: 1.1, z: 3.5 }];
  const seats = seatOrchestra([{ id: 9, kind: "pluck" }, { id: 10, kind: "pluck" }], taken);
  const [a, b] = [seats.get(9), seats.get(10)];
  for (const s of [a, b]) assert.ok(Math.hypot(s.x - taken[0].x, s.z - taken[0].z) >= SEAT_GAP, "not on the taken seat");
  assert.ok(Math.hypot(a.x - b.x, a.z - b.z) >= SEAT_GAP, "not on each other");
  assert.ok(Math.sign(a.x) !== Math.sign(b.x), "one right, one left of the middle");
});

test("words for the mix: dB with a real minus sign, pan as in the track headers", () => {
  assert.equal(fmtDb(-4.24), "−4.2 dB");
  assert.equal(fmtDb(2.06), "+2.1 dB");
  assert.equal(fmtDb(0.01), "±0.0 dB");
  assert.equal(fmtPan(0), "C");
  assert.equal(fmtPan(-0.354), "L 35");
  assert.equal(fmtPan(0.8), "R 80");
});
