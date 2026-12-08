//! Distortion – the first stage of a track's sound shaping ([`crate::live::FxChain`]),
//! right after the instrument. Six kinds, each with a character of its own and four
//! controls: drive, tone, mix and one more (`form`) whose meaning depends on the kind.
//!
//! * **Tube** – warm saturation; `form` makes the curve lopsided (even partials, glow).
//! * **Fuzz** – hard and woolly, with a tone stack that scoops the mids (dark ↔ bright);
//!   `form` blends in the octave above (rectified, like an octave fuzz).
//! * **Wavefolder** – folds the wave back on itself: glassy, bell-like partials that
//!   grow with the drive; `form` shifts the folds (even partials, hollower).
//! * **Bitcrusher** – fewer bits (drive) and a lower sample rate (`form`): grainy lo-fi.
//! * **Filter sweep** – saturation into a resonant filter that wanders slowly up and
//!   down around the tone (`form` = speed): pads that breathe.
//! * **Shimmer** – saturation with an octave above that climbs on in a feedback loop
//!   (`form` = amount): a glowing halo above chords.
//!
//! **Aliasing:** tube, fuzz, wavefolder and the saturation of sweep and shimmer run at
//! four times the sample rate (two half-band stages, polyphase IIR after Laurent de
//! Soras' HIIR). The dry signal goes the same way up and down, so mixing dry and wet
//! makes no comb filter. The bitcrusher's aliasing is its sound.
//!
//! **Level:** after the drive the wet signal is brought back to the level of the dry
//! one – turning the drive up changes the sound, not the loudness. First by a gain
//! measured on a test chord whenever the controls change, then by following both
//! levels (100 ms): a distortion squashes quiet playing up to the level of loud playing,
//! the follower gives the quiet notes, fades and the ends of chords back their level.
//!
//! **Bypass:** kind off or mix 0 leaves the signal untouched, sample for sample.
//! Switching on, off or to another kind fades over 10 ms; the controls glide (20 ms).
//! Nothing allocates after [`Stage::new`].

use crate::synth::Biquad;
use std::f32::consts::PI;

/// Number of kinds (`art` 1…KINDS; 0 = off).
pub const KINDS: u8 = 6;

/// The kinds of distortion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Tube = 1,
    Fuzz = 2,
    Fold = 3,
    Crush = 4,
    Sweep = 5,
    Shimmer = 6,
}

impl Kind {
    pub fn from_art(art: u8) -> Option<Kind> {
        Some(match art {
            1 => Kind::Tube,
            2 => Kind::Fuzz,
            3 => Kind::Fold,
            4 => Kind::Crush,
            5 => Kind::Sweep,
            6 => Kind::Shimmer,
            _ => return None,
        })
    }

    /// Runs at four times the sample rate.
    fn oversampled(self) -> bool {
        self != Kind::Crush
    }
}

/// The controls of the distortion, all 0…1 except `art`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Distortion {
    /// 0 = off, 1 tube, 2 fuzz, 3 wavefolder, 4 bitcrusher, 5 filter sweep, 6 shimmer.
    pub art: u8,
    pub drive: f32,
    /// Dark ↔ bright (sweep: where the filter wanders).
    pub ton: f32,
    /// Dry ↔ wet.
    pub mix: f32,
    /// Asymmetry, octave, fold shift, sample rate, speed or shimmer – see the module.
    pub form: f32,
}

impl Distortion {
    /// Numbers for the wire (see `klang_engine::wire`).
    pub const LEN: usize = 5;

    pub fn kind(&self) -> Option<Kind> {
        Kind::from_art(self.art)
    }

    /// Whether it changes the sound at all.
    pub fn on(&self) -> bool {
        self.kind().is_some() && self.mix > 1e-3
    }

    pub fn encode(&self) -> [f64; Self::LEN] {
        [self.art as f64, self.drive as f64, self.ton as f64, self.mix as f64, self.form as f64]
    }

    pub fn decode(d: &[f64]) -> Option<Distortion> {
        let v = d.get(..Self::LEN)?;
        Some(Distortion { art: v[0].clamp(0.0, KINDS as f64) as u8, drive: v[1] as f32, ton: v[2] as f32, mix: v[3] as f32, form: v[4] as f32 })
    }

    fn clamped(&self) -> Distortion {
        let c = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        Distortion { art: self.art, drive: c(self.drive), ton: c(self.ton), mix: c(self.mix), form: c(self.form) }
    }
}

// ---------------------------------------------------------------- Half-band filters

/// Polyphase IIR half-band filter: two chains of first-order allpasses (coefficients
/// alternate between them), after Laurent de Soras' HIIR. Up: one sample in, two out;
/// down: two in, one out.
#[derive(Clone, Copy)]
struct HalfBand<const N: usize> {
    c: [f32; N],
    x: [f32; N],
    y: [f32; N],
}

impl<const N: usize> HalfBand<N> {
    fn new(transition: f64) -> Self {
        Self { c: halfband_coefs::<N>(transition), x: [0.0; N], y: [0.0; N] }
    }

    #[inline]
    fn stage(&mut self, a: f32, b: f32) -> (f32, f32) {
        let (mut s0, mut s1) = (a, b);
        let mut i = 0;
        while i + 1 < N {
            let t0 = (s0 - self.y[i]) * self.c[i] + self.x[i];
            let t1 = (s1 - self.y[i + 1]) * self.c[i + 1] + self.x[i + 1];
            (self.x[i], self.x[i + 1], self.y[i], self.y[i + 1]) = (s0, s1, t0, t1);
            (s0, s1) = (t0, t1);
            i += 2;
        }
        if N % 2 == 1 {
            let t0 = (s0 - self.y[N - 1]) * self.c[N - 1] + self.x[N - 1];
            (self.x[N - 1], self.y[N - 1]) = (s0, t0);
            s0 = t0;
        }
        (s0, s1)
    }

    /// One sample at the low rate → two at the high rate.
    #[inline]
    fn up(&mut self, x: f32) -> [f32; 2] {
        let (a, b) = self.stage(x, x);
        [a, b]
    }

    /// Two samples at the high rate → one at the low rate.
    #[inline]
    fn down(&mut self, s: [f32; 2]) -> f32 {
        let (a, b) = self.stage(s[1], s[0]);
        0.5 * (a + b)
    }

    fn clear(&mut self) {
        self.x = [0.0; N];
        self.y = [0.0; N];
    }
}

/// Allpass coefficients of a half-band filter with `N` coefficients and the given
/// transition band (relative to the high sample rate) – HIIR's design by elliptic
/// functions.
fn halfband_coefs<const N: usize>(transition: f64) -> [f32; N] {
    use std::f64::consts::PI;
    let mut k = ((1.0 - transition * 2.0) * PI / 4.0).tan();
    k *= k;
    let kksqrt = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - kksqrt) / (1.0 + kksqrt);
    let e4 = e * e * e * e;
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (N * 2 + 1) as f64;
    let mut out = [0f32; N];
    for (index, c) in out.iter_mut().enumerate() {
        let c_ = (index + 1) as f64;
        let mut num = 0.0;
        for i in 0..40 {
            let i = i as f64;
            let sign = if (i as i32) % 2 == 0 { 1.0 } else { -1.0 };
            num += q.powf(i * (i + 1.0)) * ((i * 2.0 + 1.0) * c_ * PI / order).sin() * sign;
        }
        let mut den = 0.0;
        for i in 1..40 {
            let i = i as f64;
            let sign = if (i as i32) % 2 == 1 { -1.0 } else { 1.0 };
            den += q.powf(i * i) * (i * 2.0 * c_ * PI / order).cos() * sign;
        }
        let ww = num * q.powf(0.25) / (den + 0.5);
        let wwsq = ww * ww;
        let x = ((1.0 - wwsq * k) * (1.0 - wwsq / k)).sqrt() / (1.0 + wwsq);
        *c = ((1.0 - x) / (1.0 + x)) as f32;
    }
    out
}

/// Low rate ↔ twice ↔ four times: 10 coefficients for the first stage (passband up
/// to 0.45 of the low rate), 4 for the second (its input holds nothing above a quarter).
type Stage1 = HalfBand<10>;
type Stage2 = HalfBand<4>;
const T1: f64 = 0.025;
const T2: f64 = 0.24;

#[derive(Clone, Copy)]
struct Over {
    up1: Stage1,
    up2: Stage2,
    dn2: Stage2,
    dn1: Stage1,
}

impl Over {
    fn new() -> Self {
        let (s1, s2) = (Stage1::new(T1), Stage2::new(T2));
        Self { up1: s1, up2: s2, dn2: s2, dn1: s1 }
    }

    #[inline]
    fn up(&mut self, x: f32) -> [f32; 4] {
        let [a, b] = self.up1.up(x);
        let [a0, a1] = self.up2.up(a);
        let [b0, b1] = self.up2.up(b);
        [a0, a1, b0, b1]
    }

    #[inline]
    fn down(&mut self, s: [f32; 4]) -> f32 {
        let a = self.dn2.down([s[0], s[1]]);
        let b = self.dn2.down([s[2], s[3]]);
        self.dn1.down([a, b])
    }

    fn clear(&mut self) {
        self.up1.clear();
        self.up2.clear();
        self.dn2.clear();
        self.dn1.clear();
    }
}

// ---------------------------------------------------------------- Curves

/// tanh, rational (Padé) and clipped at ±3 where it meets ±1 with slope 0.
#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Hard knee with round corners: 1.5x − 0.5x³ inside ±1, flat outside.
#[inline]
fn knee(x: f32) -> f32 {
    let x = x.clamp(-1.0, 1.0);
    1.5 * x - 0.5 * x * x * x
}

#[inline]
fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

/// What the controls mean for the curves and filters (recomputed when they move).
#[derive(Clone, Copy)]
struct Derived {
    kind: Kind,
    gain: f32,
    /// Tube: bias; fold: phase shift.
    bias: f32,
    /// Value of the curve at 0 (taken away again).
    zero: f32,
    /// Fuzz: share of the octave.
    oct: f32,
    /// One-pole high-pass before the curve (at the rate it runs at).
    pre: f32,
    /// Post filters (coefficients; their state lives in [`Core`]).
    f: [Biquad; 3],
    /// Fuzz: dark ↔ bright between the tone stack's low- and high-pass.
    blend: f32,
    /// Filter `f[0]` in use (a low-pass near Nyquist is left out).
    lp: bool,
    /// Bitcrusher: quantization step, sample-and-hold rate (per sample).
    step: f32,
    rate: f32,
    /// Sweep: center frequency (Hz), shimmer: amount, feedback and the low-pass in its loop.
    center: f32,
    amount: f32,
    feedback: f32,
    fb_lp: f32,
    /// Sweep speed (Hz).
    speed: f32,
}

impl Derived {
    fn new(kind: Kind, d: &Distortion, sr: f32) -> Derived {
        let (drive, ton, form) = (d.drive, d.ton, d.form);
        let os = if kind.oversampled() { 4.0 } else { 1.0 };
        let hp = |hz: f32| (-2.0 * PI * hz / (sr * os)).exp();
        let lp = |hz: f32, q: f32| Biquad::lowpass(hz.min(sr * 0.45), q, sr);
        let none = Biquad::lowpass(1000.0, 0.7, sr);
        let mut v = Derived {
            kind,
            gain: 1.0,
            bias: 0.0,
            zero: 0.0,
            oct: 0.0,
            pre: hp(30.0),
            f: [none; 3],
            blend: 0.0,
            lp: true,
            step: 0.0,
            rate: 1.0,
            center: 1000.0,
            amount: 0.0,
            feedback: 0.0,
            fb_lp: 0.5,
            speed: 0.1,
        };
        match kind {
            Kind::Tube => {
                v.gain = db(2.0 + 30.0 * drive);
                v.bias = 0.9 * form;
                v.zero = soft(v.bias);
                v.pre = hp(40.0);
                v.f[0] = lp(2500.0 * 2f32.powf(2.7 * ton), 0.6);
            }
            Kind::Fuzz => {
                v.gain = db(14.0 + 30.0 * drive);
                v.oct = form;
                v.pre = hp(140.0);
                // tone stack: the mids are scooped where both meet
                v.f = [Biquad::lowpass(750.0, 0.55, sr), Biquad::highpass(1100.0, 0.55, sr), lp(7500.0, 0.7)];
                v.blend = ton;
            }
            Kind::Fold => {
                v.gain = 1.4 * 2f32.powf(3.4 * drive);
                v.bias = 0.42 * PI * form;
                v.zero = (v.bias).sin();
                v.f[0] = lp(2200.0 * 2f32.powf(3.2 * ton), 0.6);
            }
            Kind::Crush => {
                let bits = 12.0 - 9.5 * drive;
                v.step = 0.5 * 2f32.powf(1.0 - bits);
                v.rate = 2f32.powf(-5.0 * form);
                let hz = 1200.0 * 2f32.powf(4.4 * ton);
                v.lp = hz < sr * 0.45;
                v.f[0] = lp(hz, 0.7);
            }
            Kind::Sweep => {
                v.gain = db(1.0 + 22.0 * drive);
                v.pre = hp(40.0);
                v.center = (280.0 * 2f32.powf(4.2 * ton)).min(sr * 0.2);
                v.speed = 0.04 * 2f32.powf(5.6 * form);
            }
            Kind::Shimmer => {
                v.gain = db(1.0 + 18.0 * drive);
                v.pre = hp(40.0);
                v.f[0] = lp(2800.0 * 2f32.powf(2.2 * ton), 0.6);
                v.amount = 0.2 + 0.8 * form;
                v.feedback = 0.2 + 0.52 * form;
                v.fb_lp = 1.0 - (-2.0 * PI * (2500.0 * 2f32.powf(2.2 * ton)).min(sr * 0.4) / sr).exp();
            }
        }
        v
    }

    /// The curve at the high rate.
    #[inline]
    fn curve(&self, x: f32) -> f32 {
        match self.kind {
            Kind::Tube => soft(self.gain * x + self.bias) - self.zero,
            Kind::Fuzz => {
                let s = soft(0.35 * self.gain * x);
                // the octave: rectified (centered on what a full wave leaves on average),
                // half of the fundamental stays
                let b = s + self.oct * (1.6 * (s.abs() - 0.62) - 0.5 * s);
                knee(2.2 * b)
            }
            Kind::Fold => (PI * 0.5 * self.gain * x + self.bias).sin() - self.zero,
            Kind::Sweep | Kind::Shimmer => soft(self.gain * x),
            Kind::Crush => x,
        }
    }
}

// ---------------------------------------------------------------- Core

/// The small part of the running state (no buffers): filters, oversampling, phases.
#[derive(Clone, Copy)]
struct Core {
    over: Over,
    /// The dry signal's way down (the same delay as the wet one).
    dry_dn2: Stage2,
    dry_dn1: Stage1,
    pre_x: f32,
    pre_y: f32,
    f: [Biquad; 3],
    dc_x: f32,
    dc_y: f32,
    /// Bitcrusher: held value and phase.
    held: f32,
    hold_ph: f32,
    /// Sweep: state of the filter.
    ic1: f32,
    ic2: f32,
}

impl Core {
    fn new() -> Self {
        let none = Biquad::lowpass(1000.0, 0.7, 48_000.0);
        let over = Over::new();
        Self { over, dry_dn2: over.dn2, dry_dn1: over.dn1, pre_x: 0.0, pre_y: 0.0, f: [none; 3], dc_x: 0.0, dc_y: 0.0, held: 0.0, hold_ph: 1.0, ic1: 0.0, ic2: 0.0 }
    }

    fn clear(&mut self) {
        self.over.clear();
        self.dry_dn2.clear();
        self.dry_dn1.clear();
        (self.pre_x, self.pre_y, self.dc_x, self.dc_y, self.held, self.hold_ph, self.ic1, self.ic2) = (0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        for f in &mut self.f {
            f.clear();
        }
    }

    fn retune(&mut self, d: &Derived) {
        for (f, c) in self.f.iter_mut().zip(&d.f) {
            f.set_coeffs(c);
        }
    }

    /// One sample: (dry, wet) – the dry one delayed like the wet one; the wet one with
    /// its post filters, not yet brought to level. `g` = filter coefficient of the sweep.
    #[inline]
    fn run(&mut self, x: f32, d: &Derived, g: f32, dc: f32) -> (f32, f32) {
        let (dry, wet) = if d.kind.oversampled() {
            let u = self.over.up(x);
            let mut w = [0f32; 4];
            for (o, &s) in w.iter_mut().zip(&u) {
                let h = d.pre * (self.pre_y + s - self.pre_x);
                (self.pre_x, self.pre_y) = (s, h);
                *o = d.curve(h);
            }
            let a = self.dry_dn2.down([u[0], u[1]]);
            let b = self.dry_dn2.down([u[2], u[3]]);
            let dry = self.dry_dn1.down([a, b]);
            let wet = self.over.down(w);
            // the asymmetric curves leave an offset
            let y = wet - self.dc_x + dc * self.dc_y;
            (self.dc_x, self.dc_y) = (wet, y);
            (dry, y)
        } else {
            self.hold_ph += d.rate;
            if self.hold_ph >= 1.0 {
                self.hold_ph -= 1.0;
                self.held = (x / d.step).round() * d.step;
            }
            (x, self.held)
        };
        let y = match d.kind {
            Kind::Fuzz => {
                let lo = self.f[0].process(wet);
                let hi = self.f[1].process(wet);
                self.f[2].process(lo + (hi - lo) * d.blend)
            }
            Kind::Sweep => {
                // state-variable filter (topology-preserving): low-pass with its resonance
                const K: f32 = 0.42;
                let a1 = 1.0 / (1.0 + g * (g + K));
                let (a2, a3) = (g * a1, g * g * a1);
                let v3 = wet - self.ic2;
                let v1 = a1 * self.ic1 + a2 * v3;
                let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
                (self.ic1, self.ic2) = (2.0 * v1 - self.ic1, 2.0 * v2 - self.ic2);
                v2 + 0.7 * v1
            }
            _ if d.lp => self.f[0].process(wet),
            _ => wet,
        };
        (dry, y)
    }
}

/// Filter coefficient of the sweep's state-variable filter at `hz`.
#[inline]
fn svf_g(hz: f32, sr: f32) -> f32 {
    (PI * hz.min(sr * 0.45) / sr).tan()
}

/// Level of the test chord (RMS) the wet signal is matched to: about what an instrument
/// track delivers.
const REF_RMS: f32 = 0.12;

/// The test chord: three tones (2, 3 and 4 periods per [`CAL`] samples – at 48 kHz
/// about 190, 280 and 375 Hz) with two overtones each, at [`REF_RMS`]. Every partial
/// fits a whole number of times into the window, so measuring needs no window function.
const CAL: usize = 512;
const CAL_PARTIALS: [(f32, f32); 9] = [(2.0, 1.0), (4.0, 0.25), (6.0, 0.11), (3.0, 1.0), (6.0, 0.25), (9.0, 0.11), (4.0, 1.0), (8.0, 0.25), (12.0, 0.11)];

/// Gain that brings the wet signal (with these controls) to the level of the dry one,
/// measured on the test chord.
fn makeup(d: &Derived, sr: f32) -> f32 {
    let mut core = Core::new();
    core.retune(d);
    let g = svf_g(d.center, sr);
    let dc = 1.0 - 2.0 * PI * 8.0 / sr;
    let power: f32 = CAL_PARTIALS.iter().map(|(_, a)| a * a * 0.5).sum();
    let scale = REF_RMS / power.sqrt();
    let w = 2.0 * PI / CAL as f32;
    let (mut sum, mut sq) = (0.0f32, 0.0f32);
    let mut out = [0f32; CAL];
    for i in 0..2 * CAL {
        let t = w * (i % CAL) as f32;
        let x = scale * CAL_PARTIALS.iter().enumerate().map(|(k, &(f, a))| a * (f * t + k as f32).sin()).sum::<f32>();
        let (_, y) = core.run(x, d, g, dc);
        if i >= CAL {
            out[i - CAL] = y;
            sum += y;
        }
    }
    let mean = sum / CAL as f32;
    for y in out {
        sq += (y - mean) * (y - mean);
    }
    let rms = (sq / CAL as f32).sqrt();
    if rms > 1e-6 { (REF_RMS / rms).clamp(0.05, 8.0) } else { 1.0 }
}

// ---------------------------------------------------------------- Stage

/// Shimmer: grain length and the delay in front of it (seconds); diffusion allpasses.
const GRAIN: f32 = 0.046;
const PRE_DELAY: f32 = 0.06;
const DIFFUSE: [f32; 2] = [0.0071, 0.0113];
/// Fades and glides (seconds).
const FADE: f32 = 0.01;
const GLIDE: f32 = 0.02;
/// The level follower: time constant (seconds) and how far it may correct (±12 dB).
const FOLLOW: f32 = 0.1;
const FOLLOW_MAX: f32 = 4.0;
/// Controls are turned into curves and filters every this many samples.
const TICK: u32 = 16;

/// The distortion as a running stage: mono in, mono out.
pub struct Stage {
    sr: f32,
    /// What [`Stage::set`] asked for.
    want: Distortion,
    want_on: bool,
    /// The kind that runs (`None`: bypassed) and how far it is faded in.
    active: Option<Kind>,
    env: f32,
    /// No sound since the start: a new setting takes effect at once.
    fresh: bool,
    /// Gliding controls and gain.
    now: Distortion,
    gain: f32,
    gain_want: f32,
    derived: Derived,
    /// The controls `derived` was made from.
    derived_for: Distortion,
    tick: u32,
    core: Core,
    sweep_ph: f64,
    sweep_g: f32,
    dc: f32,
    glide: f32,
    fade: f32,
    /// Level follower: mean squares of the dry and of the wet signal, coefficient.
    level_dry: f32,
    level_wet: f32,
    follow: f32,
    /// Samples since the time origin (the sweep's phase depends on it).
    time: u64,
    /// Shimmer: ring buffer, write slot, grain phase, last output, its filters.
    ring: Box<[f32]>,
    w: usize,
    grain_ph: f32,
    last: f32,
    fb_lp: f32,
    fb_hp: (f32, f32),
    /// Diffusion allpasses: buffers and slots.
    ap: [Box<[f32]>; 2],
    ap_i: [usize; 2],
}

impl Stage {
    pub fn new(sr: f32) -> Self {
        // -0.0 (silence) instead of zeros: the memory is committed now, not in the audio thread
        let ring = vec![-0.0f32; ((PRE_DELAY + GRAIN) * sr) as usize + 8].into_boxed_slice();
        let ap = DIFFUSE.map(|s| vec![-0.0f32; ((s * sr) as usize).max(1)].into_boxed_slice());
        let off = Distortion::default();
        Self {
            sr,
            want: off,
            want_on: false,
            active: None,
            env: 0.0,
            fresh: true,
            now: off,
            gain: 1.0,
            gain_want: 1.0,
            derived: Derived::new(Kind::Tube, &off, sr),
            derived_for: off,
            tick: 0,
            core: Core::new(),
            sweep_ph: 0.0,
            sweep_g: 0.0,
            dc: 1.0 - 2.0 * PI * 8.0 / sr,
            glide: 1.0 - (-1.0 / (GLIDE * sr)).exp(),
            fade: 1.0 / (FADE * sr),
            level_dry: 0.0,
            level_wet: 0.0,
            follow: 1.0 - (-1.0 / (FOLLOW * sr)).exp(),
            time: 0,
            ring,
            w: 0,
            grain_ph: 0.0,
            last: 0.0,
            fb_lp: 0.0,
            fb_hp: (0.0, 0.0),
            ap,
            ap_i: [0; 2],
        }
    }

    /// Starts over with silence; `time` = samples since the common time origin.
    pub fn reset(&mut self, time: u64) {
        self.time = time;
        self.active = None;
        self.env = 0.0;
        self.fresh = true;
        self.want = Distortion::default();
        self.want_on = false;
        self.clear();
    }

    fn clear(&mut self) {
        self.core.clear();
        (self.level_dry, self.level_wet) = (0.0, 0.0);
        self.ring.fill(0.0);
        for a in &mut self.ap {
            a.fill(0.0);
        }
        (self.w, self.grain_ph, self.last, self.fb_lp, self.fb_hp, self.ap_i) = (0, 0.0, 0.0, 0.0, (0.0, 0.0), [0; 2]);
    }

    /// `n` samples of silence without computing them (see `FxChain::skip`).
    pub fn skip(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.time += n as u64;
        self.sweep_ph = (self.sweep_ph + self.derived.speed as f64 * n as f64 / self.sr as f64).fract();
        // what rang in the filters and the shimmer is long gone; the next setting starts at once
        self.clear();
        self.fresh = true;
        if !self.want_on {
            (self.active, self.env) = (None, 0.0);
        }
    }

    /// How long it rings on after the input fell silent (seconds).
    pub fn tail_secs(&self) -> f32 {
        let shimmer = |k: Option<Kind>| k == Some(Kind::Shimmer);
        if shimmer(self.active) || (self.want_on && shimmer(self.want.kind())) { 2.5 } else { 0.02 }
    }

    /// Whether it changes the sound (or is still fading out).
    pub fn busy(&self) -> bool {
        self.want_on || self.active.is_some()
    }

    /// Sets the controls. Before the first sound (or after a pause) they apply at once,
    /// otherwise they glide; another kind fades over.
    pub fn set(&mut self, d: &Distortion) {
        let d = d.clamped();
        self.want = d;
        self.want_on = d.on();
        let Some(kind) = d.kind().filter(|_| self.want_on) else {
            if self.fresh {
                (self.active, self.env) = (None, 0.0);
            }
            return;
        };
        self.gain_want = makeup(&Derived::new(kind, &d, self.sr), self.sr);
        if self.fresh || self.active.is_none() {
            self.start(kind, if self.fresh { 1.0 } else { 0.0 });
        }
    }

    /// Lets `kind` run with the wanted controls from now on (fade from `env`).
    fn start(&mut self, kind: Kind, env: f32) {
        self.active = Some(kind);
        self.env = env;
        self.now = self.want;
        self.gain = self.gain_want;
        self.derived = Derived::new(kind, &self.now, self.sr);
        self.derived_for = self.now;
        self.clear();
        self.core.retune(&self.derived);
        self.sweep_ph = (self.derived.speed as f64 * self.time as f64 / self.sr as f64).fract();
        self.sweep_g = svf_g(self.derived.center, self.sr);
        self.tick = 0;
    }

    /// One sample.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.fresh = false;
        self.time += 1;
        let Some(kind) = self.active else {
            if !self.want_on {
                return x;
            }
            // switched on (or over to another kind): fade in from here
            let k = self.want.kind().unwrap_or(Kind::Tube);
            self.start(k, 0.0);
            return self.run(x, k);
        };
        self.run(x, kind)
    }

    #[inline]
    fn run(&mut self, x: f32, kind: Kind) -> f32 {
        let x = if x.is_finite() { x.clamp(-8.0, 8.0) } else { 0.0 };
        // fade: in while this kind is wanted, out otherwise (then bypassed)
        if self.want_on && self.want.kind() == Some(kind) {
            self.env = (self.env + self.fade).min(1.0);
        } else {
            self.env -= self.fade;
            if self.env <= 0.0 {
                (self.active, self.env) = (None, 0.0);
                return x;
            }
        }
        // the controls glide
        let k = self.glide;
        let (n, w) = (&mut self.now, &self.want);
        if self.want.kind() == Some(kind) {
            n.drive += (w.drive - n.drive) * k;
            n.ton += (w.ton - n.ton) * k;
            n.form += (w.form - n.form) * k;
            n.mix += (w.mix - n.mix) * k;
            self.gain += (self.gain_want - self.gain) * k;
        }
        if self.tick == 0 {
            // only when the controls moved (beyond what can be heard)
            let (a, b) = (&self.now, &self.derived_for);
            let moved = (a.drive - b.drive).abs() + (a.ton - b.ton).abs() + (a.form - b.form).abs() > 1e-4;
            if moved {
                self.derived = Derived::new(kind, &self.now, self.sr);
                self.derived_for = self.now;
                if kind != Kind::Sweep {
                    self.core.retune(&self.derived);
                }
            }
            if kind == Kind::Sweep {
                let lfo = (std::f64::consts::TAU * self.sweep_ph).sin() as f32;
                self.sweep_g = svf_g(self.derived.center * 2f32.powf(1.6 * lfo), self.sr);
            }
        }
        self.tick = (self.tick + 1) % TICK;
        self.sweep_ph = (self.sweep_ph + self.derived.speed as f64 / self.sr as f64).fract();
        let d = self.derived;
        let (dry, wet) = self.core.run(x, &d, self.sweep_g, self.dc);
        // to the level of the dry signal: the measured gain, then the follower
        let mut wet = wet * self.gain;
        self.level_dry += (dry * dry - self.level_dry) * self.follow;
        self.level_wet += (wet * wet - self.level_wet) * self.follow;
        wet *= ((self.level_dry + 1e-9) / (self.level_wet + 1e-9)).sqrt().clamp(1.0 / FOLLOW_MAX, FOLLOW_MAX);
        if kind == Kind::Shimmer {
            // after the follower: the halo rings on when the chord has ended
            wet += d.amount * self.shimmer(wet, &d);
        }
        let mix = self.now.mix;
        let y = dry + (wet - dry) * mix;
        let out = x + (y - x) * self.env;
        if out.is_finite() { out } else { 0.0 }
    }

    /// Shimmer: an octave above (two grains read at twice the speed, Hann windows that
    /// add up to one), smeared by two allpasses and fed back through a band-pass – each
    /// round another octave.
    #[inline]
    fn shimmer(&mut self, s: f32, d: &Derived) -> f32 {
        let sr = self.sr;
        let cap = self.ring.len();
        // feedback: without lows (no rumble climbing up) and softly limited
        let fb_in = self.last;
        self.fb_lp += (fb_in - self.fb_lp) * d.fb_lp;
        let (hx, hy) = self.fb_hp;
        let hp = 0.97 * (hy + self.fb_lp - hx);
        self.fb_hp = (self.fb_lp, if hp.abs() < 1e-20 { 0.0 } else { hp });
        self.ring[self.w] = s + d.feedback * soft(hp);
        let grain = GRAIN * sr;
        let pre = PRE_DELAY * sr;
        let tap = |ring: &[f32], w: usize, delay: f32| -> f32 {
            let back = delay.floor();
            let f = delay - back;
            let i0 = (w + cap - back as usize) % cap;
            let i1 = (i0 + cap - 1) % cap;
            ring[i0] + (ring[i1] - ring[i0]) * f
        };
        let ph = self.grain_ph;
        let pb = (ph + 0.5).fract();
        let wa = (PI * ph).sin();
        let wa = wa * wa;
        let p = tap(&self.ring, self.w, pre + grain * (1.0 - ph)) * wa + tap(&self.ring, self.w, pre + grain * (1.0 - pb)) * (1.0 - wa);
        self.grain_ph = (ph + 1.0 / grain).fract();
        self.w = (self.w + 1) % cap;
        // diffusion
        let mut v = p;
        for (k, a) in self.ap.iter_mut().enumerate() {
            let i = self.ap_i[k];
            let delayed = a[i];
            let u = v + 0.55 * delayed;
            a[i] = u;
            v = delayed - 0.55 * u;
            self.ap_i[k] = (i + 1) % a.len();
        }
        self.last = v;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::sine;

    const SR: f32 = 48_000.0;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// Strength of a partial (DFT at one frequency).
    fn amp(x: &[f32], f: f32, sr: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let w = 2.0 * std::f64::consts::PI * f as f64 * i as f64 / sr as f64;
            re += *v as f64 * w.cos();
            im -= *v as f64 * w.sin();
        }
        ((re * re + im * im).sqrt() * 2.0 / x.len() as f64) as f32
    }

    fn run(d: Distortion, x: &[f32]) -> Vec<f32> {
        let mut s = Stage::new(SR);
        s.set(&d);
        x.iter().map(|&v| s.process(v)).collect()
    }

    fn kind(art: u8, drive: f32) -> Distortion {
        Distortion { art, drive, ton: 0.5, mix: 1.0, form: 0.5 }
    }

    /// A chord as it comes from an instrument: three tones with a few partials each.
    fn chord(secs: f32, rms_want: f32) -> Vec<f32> {
        let n = (secs * SR) as usize;
        let mut x = vec![0f32; n];
        for (k, f) in [220.0f32, 277.2, 329.6].iter().enumerate() {
            for h in 1..6 {
                let a = 1.0 / (h * h) as f32;
                for (i, v) in x.iter_mut().enumerate() {
                    *v += a * (2.0 * PI * f * h as f32 * i as f32 / SR + k as f32).sin();
                }
            }
        }
        let r = rms(&x);
        x.iter().map(|v| v * rms_want / r).collect()
    }

    #[test]
    fn the_half_band_stages_pass_the_audio_band_and_stop_the_images() {
        // up and down again: flat up to 20 kHz
        for f in [100.0, 1000.0, 10_000.0, 20_000.0] {
            let x = sine(f, 0.2, SR, 0.5);
            let mut o = Over::new();
            let y: Vec<f32> = x
                .iter()
                .map(|&v| {
                    let u = o.up(v);
                    o.down(u)
                })
                .collect();
            let (a, b) = (amp(&x[2000..], f, SR), amp(&y[2000..], f, SR));
            assert!((20.0 * (b / a).log10()).abs() < 0.2, "{f} Hz: {a} → {b}");
        }
        // up: the image of a 15 kHz tone (at 4× the rate) stays far below it
        let sr4 = 4.0 * SR;
        let x = sine(15_000.0, 0.1, SR, 0.5);
        let mut o = Over::new();
        let up: Vec<f32> = x.iter().flat_map(|&v| o.up(v)).collect();
        let tone = amp(&up[4000..], 15_000.0, sr4);
        for image in [SR - 15_000.0, SR + 15_000.0, 2.0 * SR - 15_000.0] {
            let im = amp(&up[4000..], image, sr4);
            assert!(20.0 * (im / tone).log10() < -70.0, "image at {image}: {} dB", 20.0 * (im / tone).log10());
        }
        // down: a tone above the low rate's Nyquist does not come back as a mirror
        let hi = sine(30_000.0, 0.1, sr4, 0.5);
        let mut o = Over::new();
        let y: Vec<f32> = hi.chunks_exact(4).map(|c| o.down([c[0], c[1], c[2], c[3]])).collect();
        let mirror = amp(&y[1000..], SR - 30_000.0, SR);
        assert!(20.0 * (mirror / 0.5).log10() < -70.0, "mirror: {} dB", 20.0 * (mirror / 0.5).log10());
    }

    #[test]
    fn off_and_mix_zero_leave_the_signal_untouched() {
        let x = chord(0.3, 0.15);
        for art in 0..=KINDS {
            let d = Distortion { art, drive: 0.8, ton: 0.3, mix: 0.0, form: 0.7 };
            assert_eq!(run(d, &x), x, "kind {art}, mix 0");
        }
        assert_eq!(run(Distortion { art: 0, drive: 1.0, ton: 1.0, mix: 1.0, form: 1.0 }, &x), x, "off");
        assert_eq!(run(Distortion { art: 9, drive: 1.0, ton: 1.0, mix: 1.0, form: 1.0 }, &x), x, "unknown kind");
    }

    #[test]
    fn the_drive_changes_the_sound_not_the_loudness() {
        let x = chord(1.0, REF_RMS);
        let r0 = rms(&x[9600..]);
        for art in 1..=KINDS {
            let mut levels = Vec::new();
            for drive in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let y = run(kind(art, drive), &x);
                let r = rms(&y[9600..]);
                levels.push(20.0 * (r / r0).log10());
            }
            let (lo, hi) = (levels.iter().cloned().fold(f32::MAX, f32::min), levels.iter().cloned().fold(f32::MIN, f32::max));
            // shimmer adds its octave on top: up to a few dB more
            let allowed = if art == Kind::Shimmer as u8 { (-2.5, 4.5) } else { (-2.5, 2.5) };
            assert!(lo > allowed.0 && hi < allowed.1, "kind {art}: {levels:?} dB");
        }
        // quieter and louder playing keeps its level (the follower), nothing explodes
        for art in 1..=KINDS {
            for (level, (lo, hi)) in [(0.03, (-15.0, -9.0)), (0.4, (7.5, 13.5))] {
                let x = chord(0.6, level);
                let y = run(kind(art, 0.7), &x);
                let g = 20.0 * (rms(&y[9600..]) / REF_RMS).log10();
                assert!(g > lo && g < hi, "kind {art} at {level}: {g} dB");
            }
        }
    }

    #[test]
    fn nothing_explodes() {
        let mut seed = 1u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let loud: Vec<f32> = (0..48_000).map(|i| if i % 4800 < 2400 { 4.0 * noise() } else { 0.0 }).collect();
        let square: Vec<f32> = (0..48_000).map(|i| if (i / 50) % 2 == 0 { 1.0 } else { -1.0 }).collect();
        let mut odd = vec![0f32; 4800];
        odd[10] = f32::NAN;
        odd[20] = f32::INFINITY;
        odd[30] = 1e30;
        for art in 1..=KINDS {
            for (drive, ton, form) in [(1.0, 1.0, 1.0), (1.0, 0.0, 0.0), (0.0, 0.5, 1.0)] {
                let d = Distortion { art, drive, ton, mix: 1.0, form };
                for x in [&loud, &square, &odd] {
                    let y = run(d, x);
                    assert!(y.iter().all(|v| v.is_finite() && v.abs() < 12.0), "kind {art}: {:?}", y.iter().cloned().fold(0.0f32, |a, b| a.max(b.abs())));
                }
                // after the noise: it falls silent again (no feedback runs away)
                let mut s = Stage::new(SR);
                s.set(&d);
                for &v in &loud {
                    s.process(v);
                }
                let tail: Vec<f32> = (0..(4.0 * SR) as usize).map(|_| s.process(0.0)).collect();
                assert!(rms(&tail[tail.len() - 4800..]) < 1e-4, "kind {art} rings on");
            }
        }
    }

    /// Share of the output (dB) that lies between the partials of `f` (aliasing).
    fn alias_db(y: &[f32], f: f32) -> f32 {
        let total = rms(y).powi(2) * 2.0;
        let mut harmonic = 0.0;
        let mut h = 1;
        while f * h as f32 <= SR * 0.5 {
            harmonic += amp(y, f * h as f32, SR).powi(2);
            h += 1;
        }
        10.0 * ((total - harmonic).max(1e-12) / total).log10()
    }

    #[test]
    fn aliasing_stays_low() {
        // a high note, driven hard: its partials beyond Nyquist would fold back between them
        let f = 2_440.0; // 0.2 s hold a whole number of periods (and of every alias)
        let x = sine(f, 0.35, SR, 0.3);
        for art in [Kind::Tube, Kind::Fuzz, Kind::Fold] {
            let y = run(Distortion { art: art as u8, drive: 0.8, ton: 1.0, mix: 1.0, form: 0.3 }, &x);
            let a = alias_db(&y[4800..(4800 + 9600)], f);
            assert!(a < -45.0, "{art:?}: {a} dB between the partials");
            // without oversampling it would be much more
            let d = Derived::new(art, &Distortion { art: art as u8, drive: 0.8, ton: 1.0, mix: 1.0, form: 0.3 }, SR);
            let naive: Vec<f32> = x.iter().map(|&v| d.curve(v)).collect();
            let n = alias_db(&naive[4800..(4800 + 9600)], f);
            assert!(a < n - 15.0, "{art:?}: {a} dB, naive {n} dB");
        }
    }

    #[test]
    fn each_kind_has_its_character() {
        let f = 200.0;
        let x = sine(f, 1.0, SR, 0.2);
        let part = |y: &[f32], h: f32| amp(&y[9600..38_400], f * h, SR);
        // tube: lopsided → second partial
        let sym = run(Distortion { art: 1, drive: 0.6, ton: 1.0, mix: 1.0, form: 0.0 }, &x);
        let lop = run(Distortion { art: 1, drive: 0.6, ton: 1.0, mix: 1.0, form: 1.0 }, &x);
        assert!(part(&lop, 2.0) > 5.0 * part(&sym, 2.0) + 1e-4, "tube: even partials");
        assert!(part(&sym, 3.0) > 0.02 * part(&sym, 1.0), "tube: odd partials");
        // fuzz: the octave grows with `form`
        let plain = run(Distortion { art: 2, drive: 0.7, ton: 0.5, mix: 1.0, form: 0.0 }, &x);
        let octave = run(Distortion { art: 2, drive: 0.7, ton: 0.5, mix: 1.0, form: 1.0 }, &x);
        assert!(part(&octave, 2.0) > 3.0 * part(&plain, 2.0), "fuzz: octave");
        // wavefolder: more drive, more high partials
        let low = run(Distortion { art: 3, drive: 0.1, ton: 1.0, mix: 1.0, form: 0.0 }, &x);
        let high = run(Distortion { art: 3, drive: 0.9, ton: 1.0, mix: 1.0, form: 0.0 }, &x);
        let upper = |y: &[f32]| (5..12).map(|h| part(y, h as f32)).sum::<f32>() / part(y, 1.0);
        assert!(upper(&high) > 3.0 * upper(&low), "folds: {} → {}", upper(&low), upper(&high));
        // bitcrusher: few levels, held steps
        let crushed = run(Distortion { art: 4, drive: 1.0, ton: 1.0, mix: 1.0, form: 0.8 }, &x);
        let mut levels: Vec<i32> = crushed[9600..].iter().map(|v| (v * 1e4) as i32).collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(levels.len() < 40, "bitcrusher: {} levels", levels.len());
        // filter sweep: the brightness wanders
        let pad = chord(6.0, REF_RMS);
        let swept = run(Distortion { art: 5, drive: 0.4, ton: 0.5, mix: 1.0, form: 0.6 }, &pad);
        let bright: Vec<f32> = swept[4800..].chunks(4800).map(|c| (amp(c, 1385.0, SR) + amp(c, 1648.0, SR)) / (amp(c, 220.0, SR) + 1e-6)).collect();
        let (lo, hi) = (bright.iter().cloned().fold(f32::MAX, f32::min), bright.iter().cloned().fold(0.0f32, f32::max));
        assert!(hi > 3.0 * lo, "sweep: {lo} … {hi}");
        // shimmer: an octave above, more with more `form` (grains spread it into a band
        // around the octave, so the band is measured)
        let a = run(Distortion { art: 6, drive: 0.2, ton: 0.5, mix: 1.0, form: 0.0 }, &x);
        let b = run(Distortion { art: 6, drive: 0.2, ton: 0.5, mix: 1.0, form: 1.0 }, &x);
        let band = |y: &[f32], c: f32| -> f32 {
            let w = &y[9600..38_400];
            let step = SR / w.len() as f32;
            (0..=72).map(|k| amp(w, c - 60.0 + k as f32 * step, SR).powi(2)).sum::<f32>().sqrt()
        };
        let (oa, ob, fund) = (band(&a, 2.0 * f), band(&b, 2.0 * f), band(&b, f));
        assert!(ob > 2.0 * oa && ob > 0.2 * fund, "shimmer: octave {oa} → {ob}, fundamental {fund}");
    }

    #[test]
    fn changes_while_playing_glide_and_fade() {
        let x = chord(1.2, REF_RMS);
        let mut s = Stage::new(SR);
        s.set(&kind(1, 0.3));
        let switches = [12_000, 24_000, 36_000, 48_000];
        let mut y = Vec::new();
        for (i, &v) in x.iter().enumerate() {
            match i {
                12_000 => s.set(&kind(2, 0.9)),
                24_000 => s.set(&Distortion { mix: 0.4, ..kind(2, 0.2) }),
                36_000 => s.set(&kind(0, 0.0)),
                48_000 => s.set(&kind(6, 0.5)),
                _ => {}
            }
            y.push(s.process(v));
        }
        // around a switch no step is much larger than the steps of the settings before and after
        let steps = |a: usize, b: usize| y[a..b].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        for &at in &switches {
            let around = steps(at - 10, at + 2000);
            let settled = steps(at - 6000, at - 10).max(steps(at + 3000, at + 9000));
            assert!(around < 1.5 * settled, "switch at {at}: {around} vs {settled}");
        }
        // after switching off, bypassed exactly
        assert_eq!(&y[37_000..47_000], &x[37_000..47_000]);
        assert!(s.busy());
    }

    #[test]
    fn the_sweep_stands_where_time_puts_it() {
        // a stage that starts later (from the same time origin) sweeps in step
        let pad = chord(2.0, REF_RMS);
        let d = Distortion { art: 5, drive: 0.4, ton: 0.5, mix: 1.0, form: 0.8 };
        let mut a = Stage::new(SR);
        a.set(&d);
        let ya: Vec<f32> = pad.iter().map(|&v| a.process(v)).collect();
        let mut b = Stage::new(SR);
        b.reset(48_000);
        b.set(&d);
        let yb: Vec<f32> = pad[48_000..].iter().map(|&v| b.process(v)).collect();
        let late = &ya[48_000 + 24_000..];
        let diff = late.iter().zip(&yb[24_000..]).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
        assert!(diff < 0.05 * rms(late) * 4.0, "{diff}");
    }
}
