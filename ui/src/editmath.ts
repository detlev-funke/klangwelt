// Pure calculation helpers of the timeline (without DOM) – also directly testable in Node.

import { language, plural, t } from "./i18n.js";

/** Rounds to a grid; grid 0 = free. */
export const snapTo = (v: number, grid: number): number => (grid ? Math.round(v / grid) * grid : v);

/** Distance in beats, readable: "+1 bar 2 beats", "−0.5 beats", "±0". */
export function fmtShift(beats: number, bpb: number): string {
  if (Math.abs(beats) < 1e-6) return "±0";
  const sign = beats > 0 ? "+" : "−";
  const a = Math.abs(beats);
  const bars = Math.floor(a / bpb + 1e-9);
  const rest = Math.round((a - bars * bpb) * 1000) / 1000;
  const parts: string[] = [];
  if (bars) parts.push(plural(bars, "{n} bar", "{n} bars"));
  if (rest > 1e-6) parts.push(plural(rest, "{n} beat", "{n} beats", { n: rest.toLocaleString(language()) }));
  return `${sign}${parts.join(" ")}`;
}

/** Grid for time ranges in the ruler: beats, whole bars when zoomed out; free = 0. */
export function rangeGrid(pxPerBeat: number, beatsPerBar: number, free: boolean): number {
  if (free) return 0;
  return pxPerBeat >= 24 ? 1 : beatsPerBar;
}

/**
 * Incremental editing of a beat: what an edit changed in one bar – notes added or removed –
 * goes on into the following bars that had the same there before, up to the first bar that
 * differs (a variation of its own) or that the edit changed itself. So every bar is the one
 * before plus its differences. Positions are relative to the clip; a note is "the same" by
 * pitch and place in its bar. `length`: the clip's length, `bar`: beats per bar.
 */
export function carryToFollowingBars<N extends { pitch: number; startBeats: number }>(orig: readonly N[], next: readonly N[], length: number, bar: number): N[] {
  const unit = Math.max(1e-6, bar);
  const slot = (n: N): [number, string] => {
    const b = Math.floor(n.startBeats / unit + 1e-6);
    return [b, `${n.pitch}@${Math.round((n.startBeats - b * unit) * 1000)}`];
  };
  const index = (list: readonly N[]) => {
    const m = new Map<string, N>();
    for (const n of list) {
      const [b, key] = slot(n);
      m.set(`${b}|${key}`, n);
    }
    return m;
  };
  const before = index(orig);
  const after = index(next);
  const bars = Math.max(1, Math.ceil(length / unit - 1e-6));
  const changed = [...new Set([...before.keys(), ...after.keys()])].filter((k) => before.has(k) !== after.has(k));
  const touched = new Set(changed);
  const add: N[] = [];
  const drop = new Set<N>();
  for (const k of changed) {
    const cut = k.indexOf("|");
    const b = Number(k.slice(0, cut));
    const key = k.slice(cut + 1);
    const was = before.has(k);
    const now = after.get(k);
    for (let j = b + 1; j < bars; j++) {
      const kj = `${j}|${key}`;
      if (touched.has(kj) || before.has(kj) !== was) break;
      if (now) add.push({ ...now, startBeats: now.startBeats + (j - b) * unit });
      else drop.add(after.get(kj)!);
    }
  }
  if (!add.length && !drop.size) return [...next];
  return [...next.filter((n) => !drop.has(n)), ...add].sort((a, b) => a.startBeats - b.startBeats || a.pitch - b.pitch);
}

/**
 * Play range with a new start: the stop stays when it lies after it, otherwise it goes to
 * the end of the piece (`end`, beats) – or one bar later when the start is already past that.
 */
export function rangeWithStart(range: readonly [number, number] | null, beat: number, end: number, beatsPerBar: number): [number, number] {
  const a = Math.max(0, beat);
  if (range && range[1] > a + 1e-9) return [a, range[1]];
  const bar = Math.max(1, beatsPerBar);
  const stop = Math.ceil(end / bar - 1e-9) * bar;
  return [a, stop > a + 1e-9 ? stop : a + bar];
}

/** Play range with a new stop: the start stays when it lies before it, otherwise it is the beginning. */
export function rangeWithStop(range: readonly [number, number] | null, beat: number, beatsPerBar: number): [number, number] {
  const z = Math.max(0, beat);
  if (range && range[0] < z - 1e-9) return [range[0], z];
  return z > 1e-9 ? [0, z] : [0, Math.max(1, beatsPerBar)];
}

/**
 * Range a note clip needs for these notes – relative to its
 * start, in whole bars: `lo` ≤ 0 (how far it must grow to the left,
 * at most to the project start), `hi` ≥ the previous length.
 */
export function clipSpan(
  notes: ReadonlyArray<{ startBeats: number; lengthBeats: number }>,
  lengthBeats: number,
  beatsPerBar: number,
  clipStart: number,
): { lo: number; hi: number } {
  const bpb = Math.max(1, beatsPerBar);
  const minStart = Math.min(0, ...notes.map((n) => n.startBeats));
  const lo = minStart < -1e-9 ? -Math.min(clipStart, Math.ceil(-minStart / bpb - 1e-9) * bpb) : 0;
  const maxEnd = Math.max(0, ...notes.map((n) => n.startBeats + n.lengthBeats));
  const needed = Math.ceil((maxEnd - lo) / bpb - 1e-9) * bpb;
  return { lo, hi: lo + Math.max(lengthBeats - lo, needed) };
}

/** Bar.beat of a position (1-based), fractions with a comma: "3.1", "2.2,5". */
export function barBeat(beats: number, beatsPerBar: number): string {
  const bpb = Math.max(1, beatsPerBar);
  const bar = Math.floor(beats / bpb + 1e-9);
  const beat = Math.round((beats - bar * bpb + 1) * 1000) / 1000;
  return `${bar + 1}.${beat.toLocaleString(language())}`;
}

/** Time range, readable: whole bars as "Bar 2" / "bars 2–3", otherwise "bars 1.3 – 2.2". */
export function rangeLabel(start: number, end: number, beatsPerBar: number): string {
  const bpb = Math.max(1, beatsPerBar);
  const whole = (b: number) => Math.abs(b / bpb - Math.round(b / bpb)) < 1e-9;
  if (whole(start) && whole(end)) {
    const a = Math.round(start / bpb) + 1;
    const z = Math.round(end / bpb);
    return z <= a ? t("Bar {bar}", { bar: a }) : t("bars {from}–{to}", { from: a, to: z });
  }
  return t("bars {from} – {to}", { from: barBeat(start, bpb), to: barBeat(end, bpb) });
}

/** Grid (in beats) as a note value: "1/8"; beat unit from the time signature (4 = quarter). */
export function gridLabel(grid: number, beatUnit: number): string {
  const d = beatUnit / grid;
  if (d >= 1 && Math.abs(d - Math.round(d)) < 1e-6) return `1/${Math.round(d)}`;
  return plural(grid, "{n} beat", "{n} beats", { n: grid.toLocaleString(language()) });
}

/** Grid of a note value 1/`d` in beats (4/4: 1/4 = 1, 1/8 = 0.5; 6/8: 1/8 = 1). */
export function gridOf(d: number, beatUnit: number): number {
  return beatUnit / d;
}

/** Geometry of the timeline's horizontal scrollbar (see `hScroll`). */
export interface HScroll {
  /** Beats the bar spans: the piece plus some room, at least up to the end of the view. */
  totalBeats: number;
  /** Largest scroll position the bar reaches (beats). */
  maxBeats: number;
  /** Thumb: left edge and width (pixels in the bar). */
  thumbX: number;
  thumbW: number;
  /** Beats per pixel of thumb movement (0: the thumb fills the bar). */
  beatsPerPx: number;
}

/**
 * Horizontal scrollbar of the timeline: the bar stands for the piece (up to the end of its
 * last clip, rounded up to bars) plus room after it (two bars or a quarter of the view), and
 * always reaches the current view – so scrolling further to the right never jumps the thumb.
 */
export function hScroll(endBeats: number, beatsPerBar: number, scrollBeats: number, viewBeats: number, trackPx: number, minThumb = 24): HScroll {
  const bpb = Math.max(1, beatsPerBar);
  const view = Math.max(1e-9, viewBeats);
  const at = Math.max(0, scrollBeats);
  const content = Math.ceil(Math.max(0, endBeats) / bpb - 1e-9) * bpb + Math.max(2 * bpb, view * 0.25);
  const totalBeats = Math.max(content, at + view);
  const maxBeats = Math.max(0, totalBeats - view);
  const px = Math.max(0, trackPx);
  const thumbW = Math.min(px, Math.max(Math.min(minThumb, px), (px * view) / totalBeats));
  const free = px - thumbW;
  const thumbX = maxBeats > 0 ? (free * Math.min(at, maxBeats)) / maxBeats : 0;
  return { totalBeats, maxBeats, thumbX, thumbW, beatsPerPx: free > 0 ? maxBeats / free : 0 };
}
