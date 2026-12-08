// Distortion: the first stage of a track's sound shaping (core: klang-dsp distortion.rs).
// Kind (off or one of six), presets that sound like something right away and four
// controls – drive, tone, mix and a shape that means something different per kind.
// Reusable: the Sound window shows it per track; any other window (the Harmony Studio,
// say) hangs it in with its own `set` – a change is a SetTrack, one undo step.

import { h, setRange } from "../dom.js";
import { t } from "../i18n.js";
import type { DistortionPreset, DistortionSpec } from "../types.js";

/** Instrument params of the distortion (core: sound.rs DIST_*). */
export const DIST = { art: "verzerrer.art", drive: "verzerrer.drive", ton: "verzerrer.ton", mix: "verzerrer.mix", form: "verzerrer.form" } as const;

export interface Distortion {
  art: number;
  drive: number;
  ton: number;
  mix: number;
  form: number;
}

/** The distortion in an instrument's params (missing: off, drive ½, tone ½, mix 1, shape ½ – as the core reads them). */
export function distortionOf(params: Record<string, number> | undefined): Distortion {
  const v = (k: string, d: number) => {
    const x = params?.[k];
    return typeof x === "number" && Number.isFinite(x) ? Math.min(1, Math.max(0, x)) : d;
  };
  const art = params?.[DIST.art];
  return {
    art: typeof art === "number" && Number.isFinite(art) ? Math.round(Math.min(6, Math.max(0, art))) : 0,
    drive: v(DIST.drive, 0.5),
    ton: v(DIST.ton, 0.5),
    mix: v(DIST.mix, 1),
    form: v(DIST.form, 0.5),
  };
}

/** The params a preset sets. */
export function presetParams(p: DistortionPreset): Record<string, number> {
  return { [DIST.art]: p.art, [DIST.drive]: p.drive, [DIST.ton]: p.ton, [DIST.mix]: p.mix, [DIST.form]: p.form };
}

/** The preset the distortion stands on (all five values), if any. */
export function presetOf(spec: DistortionSpec, d: Distortion): DistortionPreset | null {
  const near = (a: number, b: number) => Math.abs(a - b) < 0.005;
  return spec.presets.find((p) => p.art === d.art && near(p.drive, d.drive) && near(p.ton, d.ton) && near(p.mix, d.mix) && near(p.form, d.form)) ?? null;
}

/** "Tube · Warm glow", "Fuzz" or "off" – for a collapsed heading. */
export function distortionLabel(spec: DistortionSpec, d: Distortion): string {
  const kind = spec.kinds.find((k) => k.art === d.art);
  if (!kind || d.mix <= 0.001) return t("off");
  const p = presetOf(spec, d);
  return p ? `${kind.name} · ${t(p.name)}` : kind.name;
}

export interface DistortionBox {
  el: HTMLElement;
  /** Shows the distortion in these params (the track's color for the sliders). */
  update(params: Record<string, number> | undefined, color?: string): void;
}

export interface DistortionHooks {
  /** Changes the params; `merge`: into the undo step before (while a slider is dragged). */
  set(params: Record<string, number>, merge: boolean): unknown;
  /** After a kind, preset or released slider: e.g. play a short preview. */
  changed?(): void;
}

export function distortionBox(spec: DistortionSpec, hooks: DistortionHooks): DistortionBox {
  let cur = distortionOf(undefined);
  const after = (r: unknown) => {
    void Promise.resolve(r).then((ok) => {
      if (ok !== false) hooks.changed?.();
    });
  };

  // Kind: off or one of six. A kind from elsewhere starts at its first preset – it sounds right away.
  const kindBtns = [{ art: 0, name: t("off"), description: t("No distortion – the sound stays as it is") }, ...spec.kinds].map((k) => {
    const b = h("button", { class: "seg-btn", title: k.description }, k.name);
    b.dataset.art = String(k.art);
    b.addEventListener("click", () => {
      if (k.art === cur.art && (k.art === 0 || cur.mix > 0.001)) return;
      const first = spec.presets.find((p) => p.art === k.art);
      after(hooks.set(k.art === 0 ? { [DIST.art]: 0 } : first ? presetParams(first) : { [DIST.art]: k.art, [DIST.mix]: Math.max(cur.mix, 0.5) }, false));
    });
    return b;
  });

  // Presets, grouped by kind in the order of the kinds
  const chips = spec.presets.map((p) => {
    const kind = spec.kinds.find((k) => k.art === p.art);
    const b = h("button", { class: "btn small dist-preset", title: `${kind ? `${kind.name}: ` : ""}${p.description}` }, t(p.name));
    b.dataset.preset = p.name;
    b.dataset.art = String(p.art);
    b.addEventListener("click", () => after(hooks.set(presetParams(p), false)));
    return { p, b };
  });

  // Controls: drive and shape are named per kind, tone and mix stay
  type Ctl = { key: keyof Distortion; input: HTMLInputElement; label: HTMLElement; val: HTMLElement; lo: HTMLElement; hi: HTMLElement; row: HTMLElement };
  const ctl = (key: Exclude<keyof Distortion, "art">, cls: string): Ctl => {
    const input = h("input", { type: "range", min: 0, max: 1, step: 0.01 }) as HTMLInputElement;
    const label = h("span");
    const val = h("b");
    const lo = h("span");
    const hi = h("span");
    let merging = false;
    input.addEventListener("pointerdown", () => (merging = false));
    input.addEventListener("input", () => {
      hooks.set({ [DIST[key]]: Number(input.value) }, merging);
      merging = true;
    });
    input.addEventListener("change", () => {
      merging = false;
      hooks.changed?.();
    });
    input.addEventListener("keydown", (e) => e.stopPropagation());
    const row = h("div", { class: `slider ${cls}` }, h("label", {}, label, val), input, h("div", { class: "scale" }, lo, hi));
    return { key, input, label, val, lo, hi, row };
  };
  const ctls = [ctl("drive", "dist-drive"), ctl("ton", "dist-tone"), ctl("mix", "dist-mix"), ctl("form", "dist-form")];

  const kinds = h("div", { class: "seg mini dist-kinds" }, ...kindBtns);
  const presets = h("div", { class: "dist-presets" }, ...chips.map((c) => c.b));
  const about = h("div", { class: "hint dist-about" });
  const el = h("div", { class: "dist" }, kinds, presets, h("div", { class: "sliders dist-ctl" }, ...ctls.map((c) => c.row)), about);

  return {
    el,
    update(params, color) {
      cur = distortionOf(params);
      const kind = spec.kinds.find((k) => k.art === cur.art) ?? null;
      const on = !!kind && cur.mix > 0.001;
      for (const b of kindBtns) b.classList.toggle("on", Number(b.dataset.art) === (on ? cur.art : 0));
      const at = presetOf(spec, cur);
      for (const { p, b } of chips) {
        b.classList.toggle("on", p === at);
        // the presets of the chosen kind first, the others a little quieter
        b.classList.toggle("other", on && p.art !== cur.art);
      }
      const names: Record<Exclude<keyof Distortion, "art">, [string, string, string]> = {
        drive: [kind?.drive ?? t("Drive"), ...(kind?.driveWords ?? [t("gentle"), t("hot")])],
        ton: [t("Tone"), ...(kind?.toneWords ?? [t("dark"), t("bright")])],
        mix: [t("Mix"), t("dry"), t("wet")],
        form: [kind?.form ?? t("Shape"), ...(kind?.formWords ?? ["", ""])],
      };
      const hints: Record<Exclude<keyof Distortion, "art">, string> = {
        drive: t("How hard the sound is driven into the distortion – the loudness stays the same"),
        ton: t("Darker or brighter after the distortion"),
        mix: t("How much of the distorted sound is blended in – at 0 the sound stays dry"),
        form: t("The character of the chosen kind"),
      };
      for (const c of ctls) {
        const [label, lo, hi] = names[c.key as Exclude<keyof Distortion, "art">];
        const v = cur[c.key];
        c.row.title = `${label}: ${hints[c.key as Exclude<keyof Distortion, "art">]}${lo && hi ? ` (${lo} … ${hi})` : ""}`;
        c.label.textContent = label;
        c.lo.textContent = lo;
        c.hi.textContent = hi;
        c.val.textContent = `${Math.round(v * 100)}`;
        if (color) c.input.style.setProperty("--c", color);
        setRange(c.input, v);
        c.input.disabled = !kind;
        c.row.classList.toggle("idle", !on);
      }
      about.textContent = kind ? kind.description : t("Pick a kind or a preset – the loudness stays the same, Mix blends it in.");
    },
  };
}
