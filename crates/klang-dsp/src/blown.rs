//! A blown instrument from what has been measured on real ones – brass and woodwinds.
//!
//! **The tone.** A sum of partials from one phase (the first two in step; all of them in step
//! is one pulse per period – a buzz). Their amplitudes follow what recordings show – measured with
//! `blown_lab` on about 900 notes at pp, mf and ff, and in line with the literature (Luce &
//! Clark 1967, Risset & Mathews 1969, Fletcher & Tarnopolsky 1999, Horner & Beauchamp 1995,
//! Dannenberg & Derenyi 1998):
//! * all notes of an instrument share **one envelope** over the frequency (a trumpet: weak
//!   lows, a peak near 1.3 kHz; an oboe or a bassoon: their formants) – the instrument's
//!   [`Voicing`];
//! * above the envelope's knee the partials fall in a straight line of **decibels per
//!   kilohertz**, and how steep depends on how loud the note is and how high (a trumpet:
//!   softly 15 dB per kHz, blown hard 5; an octave up a sixth less) – a saxophone's upper
//!   partials all stand back by the same amount instead, above the body of its tone (a shelf,
//!   [`crate::voicing::above`]);
//! * the spectrum follows the loudness **of the moment** – it opens in the attack (the lows
//!   first), follows every swell and closes at the end;
//! * a clarinet's even partials are missing down low, a flute's fundamental stands out;
//! * the recordings are close and on the axis: as a room gives the instrument back, its lows
//!   are fuller and its highs milder ([`Voicing::warm`]);
//! * no two notes have quite the same colour (a few dB up or down per partial), and every
//!   cycle is a little different from the last (a grain on the tone itself, which is all
//!   the noise brass has up high); a flute has its breath beside the tone;
//! * a reed buzzes: a saxophone's upper partials make one pulse per period, and no pulse
//!   falls quite where the last one did – its roughness sits on that pulse, the body of
//!   the tone below stands still.
//!
//! **The player.** The loudness has the shape players give a note: a fast rise (an accent
//! overshoots), long notes bloom, tongued ones taper, the last one of a phrase fades. The
//! pitch starts off and settles; pitch, loudness and brightness never stand still. How the
//! notes follow one another decides how they begin and end ([`Phrase`]): the first note of
//! a phrase is tongued out of silence, a note right after another one is tongued softly
//! without a gap, notes that overlap are slurred.
//!
//! **The tube** (brass). The partials do not go straight out: they pass a delay line as long
//! as the instrument is for that note (the valves and the mode the lips pick), with the bell
//! at its end, which throws the lows back and lets the highs out. Held, the tube changes
//! nothing (the partials sit on its resonances and it is taken out of their levels again);
//! but everything that moves gets its shape from it: the attack builds up round trip by
//! round trip, a slur flips from one resonance to the next with a dip in between, a note
//! that ends rings out.
//!
//! No allocation: the partials are fixed arrays, the tube lives in an arena slot.

use crate::notes::midi_to_hz;
use crate::synth::{NoteSpec, Rng};
use crate::voicing::Voicing;
use std::f32::consts::PI;

/// Most partials a note has (fewer up high: none above 0.45 × the sample rate).
const PARTIALS: usize = 64;
/// Samples between two steps of the slow things (loudness, pitch, partial amplitudes).
const CTRL: usize = 16;
/// Longest time a note sounds after its end (seconds).
pub const RELEASE: f32 = 0.4;
/// The first partials in the period: the lows leave the bell this much later than the highs
/// (seconds), and where that ends (Hz).
const SPREAD_SECS: f32 = 0.0011;
const SPREAD_HZ: f32 = 1000.0;
/// Loudness (RMS) of a held note in the middle of the instrument at full velocity.
const LOUD: f32 = 0.33;
/// How much softer a note is per unit of velocity (dB).
const SOFTER_DB: f32 = 14.0;
/// The grain of a tone: how much its cycles differ (share of the tone, for a middle note at mf).
/// Recordings show about 0.013 between the partials; that is heard as noise, so less of it.
const GRAIN: f32 = 0.0055;
/// While a note is softer than it is held (its attack, its end), the fall above the knee grows:
/// per dB by this share of what lies between the softest and the hardest note, per dB of velocity.
const TILT_PER_DB: f32 = 0.73;
/// A reed's buzz: no pulse falls quite where the last one did. How far the partials above
/// the knee are early or late, all together (radians of the fundamental at mf, between
/// about f and e′ flat; measured on an alto saxophone: a quarter of a percent of the
/// period – less on lower and on higher notes, more when played softly).
const RASP: f32 = 0.0161;

/// No two notes of a real instrument have quite the same colour: partial `k` of the note
/// `midi` a little stronger or weaker (−1…1, always the same for the same note).
fn uneven(midi: f32, k: usize) -> f32 {
    let mut x = (midi.round() as i32 as u32).wrapping_mul(2_654_435_761) ^ (k as u32 + 1).wrapping_mul(0x9E37_79B9);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    x as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// How the instrument is played and set; all values 0…1 unless said otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// dark ↔ bright (0.5: as measured)
    pub bright: f32,
    /// round ↔ blaring: how much the tone opens up with loudness (0.6: as measured)
    pub blare: f32,
    /// soft ↔ hard tonguing (0.6: as measured)
    pub crisp: f32,
    /// breath beside the tone: a factor on the instrument's own (1: as measured)
    pub air: f32,
    /// none ↔ wide: vibrato that sets in after the attack
    pub vibrato: f32,
    /// open ↔ muted (brass): a mute in the bell – thin, nasal
    pub mute: f32,
    /// full ↔ hollow: the even partials taken away, as a clarinet's
    pub hollow: f32,
    /// how alive a held note is: wander of pitch, loudness and brightness, the grain
    /// (0.5: as measured)
    pub alive: f32,
}

impl Default for Touch {
    fn default() -> Self {
        Self { bright: 0.5, blare: 0.6, crisp: 0.6, air: 1.0, vibrato: 0.1, mute: 0.0, hollow: 0.0, alive: 0.5 }
    }
}

/// From a recording made close and on the axis to the instrument as a room gives it back
/// (dB at `hz`): the lows radiate all around and fill the room, the highs leave in a beam –
/// about 2 dB per octave, around 1 kHz.
fn room_db(hz: f32) -> f32 {
    (-1.9 * (hz.max(20.0) / 1000.0).log2()).clamp(-7.0, 7.0)
}

/// What a straight mute does to the partials at `hz` (dB): the lows stay in the bell, a
/// nasal peak near 2 kHz.
fn mute_db(hz: f32) -> f32 {
    let low = (1500.0 / hz.max(50.0)).log2().clamp(0.0, 2.2);
    let peak = (hz / 2200.0).log2();
    -9.0 * low + 5.0 * (-peak * peak / 0.45).exp()
}

/// What a note needs to know of its neighbours (times in seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phrase {
    /// From the end of the note before to this start (negative: they overlap); infinite = none.
    pub gap: f32,
    /// Pitch of the note before (MIDI).
    pub from: f32,
    /// From this start to the start of the note after; infinite = none.
    pub next: f32,
    /// Pitch of the note after (MIDI).
    pub to: f32,
}

impl Default for Phrase {
    fn default() -> Self {
        Self { gap: f32::INFINITY, from: 0.0, next: f32::INFINITY, to: 0.0 }
    }
}

/// Who follows whom: for notes given as (start, length, pitch) – in any unit, in any order –
/// the neighbours of each one. Each note is the predecessor of at most one other (so chords
/// lead voice by voice: the nearest end first, then the nearest pitch).
pub fn phrases(notes: &[(f32, f32, f32)]) -> Vec<Phrase> {
    const BACK: usize = 12;
    let mut out = vec![Phrase::default(); notes.len()];
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by(|&a, &b| notes[a].0.total_cmp(&notes[b].0));
    let mut taken = vec![false; notes.len()];
    for (j, &i) in order.iter().enumerate() {
        let (start, _, midi) = notes[i];
        let mut best: Option<(usize, f32, f32)> = None;
        for &c in order[j.saturating_sub(BACK)..j].iter() {
            let (s, l, m) = notes[c];
            if taken[c] || s > start - 1e-4 {
                continue;
            }
            let (far, step) = ((s + l - start).abs(), (m - midi).abs());
            if best.map_or(true, |(_, f, st)| far < f - 1e-4 || ((far - f).abs() <= 1e-4 && step < st)) {
                best = Some((c, far, step));
            }
        }
        if let Some((c, _, _)) = best {
            taken[c] = true;
            out[i].gap = start - (notes[c].0 + notes[c].1);
            out[i].from = notes[c].2;
            out[c].next = start - notes[c].0;
            out[c].to = midi;
        }
    }
    out
}

/// A slow random wander (noise smoothed twice), about −1…1.
#[derive(Clone, Copy)]
struct Wander {
    a: f32,
    b: f32,
    to: f32,
    k: f32,
    every: u32,
}

impl Wander {
    /// `tau`: how slow (seconds), `dt`: seconds per step.
    fn new(tau: f32, dt: f32) -> Wander {
        Wander { a: 0.0, b: 0.0, to: 0.0, k: 1.0 - (-dt / (0.5 * tau)).exp(), every: ((tau / dt) as u32).max(1) }
    }

    fn step(&mut self, n: u32, rng: &mut Rng) -> f32 {
        if n % self.every == 0 {
            self.to = 1.6 * rng.next();
        }
        self.a += (self.to - self.a) * self.k;
        self.b += (self.a - self.b) * self.k;
        self.b
    }
}

/// A complex number, for the response of the tube.
#[derive(Clone, Copy)]
struct Cx(f32, f32);

impl Cx {
    fn turn(w: f32) -> Cx {
        Cx(w.cos(), -w.sin())
    }
    fn mul(self, o: Cx) -> Cx {
        Cx(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn div(self, o: Cx) -> Cx {
        let d = o.0 * o.0 + o.1 * o.1;
        Cx((self.0 * o.0 + self.1 * o.1) / d, (self.1 * o.0 - self.0 * o.1) / d)
    }
    fn add(self, o: Cx) -> Cx {
        Cx(self.0 + o.0, self.1 + o.1)
    }
    fn scale(self, g: f32) -> Cx {
        Cx(self.0 * g, self.1 * g)
    }
    fn abs(self) -> f32 {
        self.0.hypot(self.1)
    }
}

/// The bell as the tube sees it: a low-pass (second order, flat) – what it throws back.
#[derive(Clone, Copy)]
struct Bell {
    b0: f32,
    b1: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Bell {
    fn new(hz: f32, sr: f32) -> Bell {
        let w0 = 2.0 * PI * hz.min(0.4 * sr) / sr;
        let alpha = w0.sin() / (2.0 * 0.707);
        let c = w0.cos();
        let a0 = 1.0 + alpha;
        Bell { b0: (1.0 - c) / 2.0 / a0, b1: (1.0 - c) / a0, a1: -2.0 * c / a0, a2: (1.0 - alpha) / a0, z1: 0.0, z2: 0.0 }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b0 * x - self.a2 * y;
        y
    }

    /// Its response at `w` (radians per sample).
    fn at(&self, w: f32) -> Cx {
        let (z1, z2) = (Cx::turn(w), Cx::turn(2.0 * w));
        let num = Cx(self.b0, 0.0).add(z1.scale(self.b1)).add(z2.scale(self.b0));
        let den = Cx(1.0, 0.0).add(z1.scale(self.a1)).add(z2.scale(self.a2));
        num.div(den)
    }

    /// Samples it holds a low wave back.
    fn delay(&self, w: f32) -> f32 {
        let h = self.at(w);
        -h.1.atan2(h.0) / w
    }
}

/// How a note begins.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    /// tongued out of silence
    Tongued,
    /// tongued softly, right after another note
    Legato,
    /// slurred from another pitch
    Slurred,
}

/// One blown note.
pub struct BlownVoice {
    note: NoteSpec,
    sr: f32,
    f0: f32,
    /// seconds the breath is on
    held: f32,
    len: usize,
    start: Start,
    /// loudness (RMS) of the held note
    loud: f32,
    /// the fast rise, how far it gets, the slower bloom after it, what is there at once (a slur)
    rise: f32,
    first: f32,
    bloom: f32,
    there: f32,
    /// accent: how far the loudness overshoots at the end of the rise
    over: f32,
    /// how the loudness goes on after the rise: it tapers by this much over `span` seconds
    sag: f32,
    span: f32,
    release: f32,
    /// the brightness follows the loudness a moment later (the lows speak first)
    follow: f32,
    follow_up: f32,
    follow_down: f32,
    /// how steeply the partials fall above the knee while the note is held (dB per kHz)
    tilt: f32,
    /// … and how much steeper per dB that it is softer at the moment; how much the brightness wanders
    per_db: f32,
    per_flux: f32,
    /// pitch: where it starts and how it gets there, a slur arriving, vibrato, wander
    settle: f32,
    settle_secs: f32,
    overshoot: f32,
    glide: f32,
    glide_secs: f32,
    vib: f32,
    vib_level: f32,
    vib_hz: f32,
    vib_phase: f32,
    drift: Wander,
    wobble: Wander,
    shimmer: Wander,
    flux: Wander,
    /// how much pitch, loudness and brightness wander
    wander: f32,
    shimmers: f32,
    /// every partial a little up and down by itself (dB now, where it is heading)
    sway: [f32; PARTIALS],
    sway_to: [f32; PARTIALS],
    sway_k: f32,
    sway_depth: f32,
    sway_every: u32,
    ticks: u32,
    /// the partials: the envelope at each one, kHz above the knee, the tube taken out of it,
    /// where in the period it peaks (the first two in step, the others each somewhere else)
    count: usize,
    phase: f32,
    inc: f32,
    inc_step: f32,
    env: [f32; PARTIALS],
    above: [f32; PARTIALS],
    undo: [f32; PARTIALS],
    turn_c: [f32; PARTIALS],
    turn_s: [f32; PARTIALS],
    amp: [f32; PARTIALS],
    step: [f32; PARTIALS],
    /// every cycle a little different: slow noise on the tone itself
    rng: Rng,
    grain: f32,
    grain_a: f32,
    grain_depth: f32,
    /// the buzz jitters in time: how far (radians of the fundamental per unit of grain; 0 =
    /// not at all), and how many partials below it stay steady
    rasp: f32,
    body: usize,
    /// breath beside the tone
    air: f32,
    air_now: f32,
    air_lo: [f32; 3],
    air_hi: f32,
    air_a: f32,
    air_b: f32,
    /// the tube: what the bell threw back, `back` samples ago (no tube: `throw` is 0)
    size: usize,
    w: usize,
    back: usize,
    frac: f32,
    throw: f32,
    bell: Bell,
    /// nothing below the notes leaves the instrument
    out_x1: f32,
    out_y1: f32,
    out_r: f32,
    /// first sample asked for (a note picked up in its middle fades in)
    begun: usize,
}

impl BlownVoice {
    /// Starts note `n` of the instrument `v`, played as `p` says (seed: its noise and
    /// wander); `ph`: its neighbours; `arena`: a slot of floats for the tube (cleared here
    /// as far as it is used).
    pub fn start(n: &NoteSpec, sr: f32, v: &Voicing, p: &Touch, ph: &Phrase, seed: u32, arena: &mut [f32]) -> BlownVoice {
        let c = |x: f32| x.clamp(0.0, 1.0);
        let crisp = c(p.crisp);
        let velocity = c(n.velocity);
        let f0 = midi_to_hz(n.midi).clamp(20.0, sr * 0.2);
        let dur = n.dur_secs.max(0.03);
        let mut rng = Rng(seed.wrapping_mul(2_654_435_761) | 1);
        let dt = CTRL as f32 / sr;

        // how it begins and ends
        let near = ph.gap < 0.045;
        let start = if !near {
            Start::Tongued
        } else if ph.gap < -0.012 && (ph.from - n.midi).abs() > 0.3 {
            Start::Slurred
        } else {
            Start::Legato
        };
        let after = ph.next - dur;
        let (held, release) = if ph.next.is_finite() && after < -0.012 && (ph.to - n.midi).abs() > 0.3 {
            // slurred into the next note: the breath goes on
            (ph.next.max(0.03), 0.005)
        } else if ph.next.is_finite() && after < 0.045 {
            // the tongue stops it just before the next one (it never gets silent in between)
            let d = dur.min(ph.next.max(0.03));
            ((d - 0.02).max(0.6 * d), 0.01)
        } else {
            // the last note of a phrase fades
            (dur, v.release * (1.0 + 0.67 * (1.0 - crisp)))
        };
        let vary = 1.0 + 0.15 * rng.next();
        let hard = crisp * (0.4 + 0.6 * velocity);
        // a long note blooms after the rise, a short one is there at once and tapers
        let long = ((held - 0.3) / 0.7).clamp(0.0, 1.0);
        let bloom = (0.2 * (1.1667 - 0.1667 * f0 / 261.6).clamp(0.5, 1.2)).min(0.33 * held).max(0.02) * vary;
        let (rise, first, there, over, settle, sag) = match start {
            Start::Tongued => ((v.rise + v.rise_soft * (1.0 - crisp)) * (1.15 - 0.3 * velocity) * vary, 0.95 - 0.25 * long * (1.0 - 0.5 * hard), 0.0, 0.6 * hard * hard, 1.0, 0.28 * (1.0 - 0.7 * long)),
            Start::Legato => ((1.2 * v.rise + 0.6 * v.rise_soft * (1.0 - crisp)) * vary, 0.97 - 0.15 * long, 0.0, 0.3 * hard * hard, 0.3, 0.2 * (1.0 - 0.7 * long)),
            Start::Slurred => (v.slur_rise * vary, 0.95, v.slur_there, 0.0, 0.0, 0.1),
        };

        // the tube for this note: the lips pick one of its resonances
        let throw = 0.95 * c(v.throw);
        let bell = Bell::new(v.bell_hz, sr);
        let room = arena.len();
        let (back, frac, size) = if throw > 0.02 {
            let mode = (f0 / v.pedal_hz - 0.03).ceil().max(2.0);
            let trip = (mode * sr / f0 - bell.delay(2.0 * PI * f0 / sr)).clamp(2.0, room.saturating_sub(3) as f32);
            // a ring just long enough for the round trip, empty at the start
            (trip as usize, trip.fract(), (trip as usize + 2).min(room))
        } else {
            (1, 0.0, 3.min(room))
        };
        arena[..size].fill(0.0);
        let out_r = (-2.0 * PI * (0.5 * f0).clamp(20.0, 150.0) / sr).exp();

        // the partials: the envelope at each one (a little uneven from note to note, a mute,
        // the even ones, the fundamental), and the tube and the output filter taken out
        // again, so that a held note sounds as measured
        let count = ((0.45 * sr / f0) as usize).clamp(1, PARTIALS);
        let (mut env, mut above, mut undo) = ([0.0f32; PARTIALS], [0.0f32; PARTIALS], [0.0f32; PARTIALS]);
        let (mut turn_c, mut turn_s) = ([1.0f32; PARTIALS], [0.0f32; PARTIALS]);
        let even = v.even_db * ((v.even_midi + 18.0 - n.midi) / 18.0).clamp(0.0, 1.0) - 18.0 * c(p.hollow);
        let lift = v.lift * ((n.midi - v.tilt_midi) / 12.0).clamp(0.0, 1.5);
        let lone = v.first_soft * (1.0 - velocity).powi(3) + v.first_high * ((n.midi - v.first_midi) / 12.0).clamp(0.0, 1.0);
        for k in 0..count {
            let f = f0 * (k + 1) as f32;
            let w = 2.0 * PI * f / sr;
            let tube = if throw > 0.02 {
                let lp = bell.at(w).scale(throw);
                let around = lp.mul(Cx(1.0 - frac, 0.0).add(Cx::turn(w).scale(frac))).mul(Cx::turn(w * back as f32));
                Cx(1.0 - lp.0, -lp.1).div(Cx(1.0 - around.0, -around.1)).abs()
            } else {
                1.0
            };
            let hp = Cx(1.0, 0.0).add(Cx::turn(w).scale(-1.0)).div(Cx(1.0, 0.0).add(Cx::turn(w).scale(-out_r))).abs();
            let mut db = v.envelope_db(f) + v.warm * room_db(f) + v.uneven_db * uneven(n.midi, k) + c(p.mute) * mute_db(f);
            if k == 0 {
                db += lone - lift;
            } else if k % 2 == 1 {
                db += even / (1.0 + (f / 900.0).powi(4));
            }
            env[k] = 10f32.powf(db / 20.0);
            above[k] = crate::voicing::above(f, f0, v.knee_hz, v.shelf, v.reach);
            undo[k] = 1.0 / (tube * hp).max(1e-3);
            let lag = -2.0 * PI * SPREAD_SECS * SPREAD_HZ * (f / SPREAD_HZ).atan() + if k >= 2 { v.scatter * PI * uneven(977.0, k) } else { 0.0 };
            (turn_s[k], turn_c[k]) = lag.sin_cos();
        }

        // how steeply the partials fall above the knee: by velocity (the blare decides how
        // much), by pitch, by the brightness that is set
        let blown = velocity * (0.4 + c(p.blare));
        let fall = if blown <= 1.0 { v.tilt_hard + (v.tilt_soft - v.tilt_hard) * (1.0 - blown).powf(v.tilt_curve) } else { v.tilt_hard * (1.0 - 0.5 * (blown - 1.0)) };
        let tilt = fall * v.tilt_octave.powf((n.midi - v.tilt_midi) / 12.0) * 2f32.powf(-1.6 * (c(p.bright) - 0.5) - 0.6 * n.brightness.clamp(-1.0, 1.0));
        let register = (v.higher_db * (n.midi - v.loud_midi) / 12.0).clamp(-5.0, 5.0);
        let alive = 2.0 * c(p.alive);
        // the grain: noise below about three quarters of the note's frequency, a good percent of the
        // tone – more on low notes and when blown hard (as measured between the partials)
        let grain_a = 1.0 - (-2.0 * PI * (0.75 * f0).clamp(60.0, 700.0) / sr).exp();
        BlownVoice {
            note: *n,
            sr,
            f0,
            held,
            len: ((held + RELEASE.min(8.0 * release + 0.04)) * sr) as usize,
            start,
            loud: LOUD * 10f32.powf((register - SOFTER_DB * (1.0 - velocity)) / 20.0) * (1.0 + 0.06 * rng.next()),
            rise: rise.max(0.004),
            first: (first + (1.0 - first) * (1.0 - v.bloom)).min(1.0),
            bloom,
            there,
            over,
            sag: sag * (1.0 + 0.2 * rng.next()),
            span: held.min(1.2),
            release,
            follow: match start { Start::Tongued => 0.0, Start::Legato => 0.5, Start::Slurred => 0.8 },
            follow_up: 1.0 - (-dt / ((1.8 * v.rise + 0.9 * v.rise_soft * (1.0 - crisp)) * v.lag).max(0.002)).exp(),
            follow_down: 1.0 - (-dt / 0.004).exp(),
            tilt: tilt.clamp(1.5, 60.0),
            per_db: TILT_PER_DB * (v.tilt_soft - v.tilt_hard) / SOFTER_DB,
            per_flux: 0.7 * (v.tilt_soft + v.tilt_hard) / 20.5,
            settle: -settle * (v.settle * (1.0 + 0.64 * (1.0 - crisp)) + v.settle_low * (v.low_midi - n.midi).clamp(0.0, 12.0)) * (1.0 + 0.35 * rng.next()) * (1.0 + v.settle_loud * (velocity * velocity - 0.38)).max(0.0),
            settle_secs: v.settle_secs.max(0.01),
            overshoot: v.overshoot,
            glide: if start == Start::Slurred { 100.0 * (ph.from - n.midi).clamp(-12.0, 12.0) } else { 0.0 },
            glide_secs: 0.004 + 0.012 * v.throw,
            vib: 80.0 * c(p.vibrato) * v.vib_depth * (1.0 + 0.2 * rng.next()),
            vib_level: v.vib_level * (4.0 * c(p.vibrato)).min(1.0),
            vib_hz: 5.4 + 0.3 * rng.next(),
            vib_phase: rng.next().abs() * 2.0 * PI,
            drift: Wander::new(0.3, dt),
            wobble: Wander::new(0.1, dt),
            shimmer: Wander::new(0.05, dt),
            flux: Wander::new(0.05, dt),
            wander: alive * v.wander,
            shimmers: alive * v.shimmer,
            sway: [0.0; PARTIALS],
            sway_to: [0.0; PARTIALS],
            sway_k: 1.0 - (-dt / v.sway_secs).exp(),
            sway_depth: 1.1 * alive * v.shimmer.min(1.5) * v.sway,
            sway_every: ((v.sway_secs / 0.04).round() as u32).max(1),
            ticks: 0,
            count,
            phase: 0.0,
            inc: f0 / sr,
            inc_step: 0.0,
            env,
            above,
            undo,
            turn_c,
            turn_s,
            amp: [0.0; PARTIALS],
            step: [0.0; PARTIALS],
            rng,
            grain: 0.0,
            grain_a,
            grain_depth: alive * v.grain * GRAIN * (293.0 / f0).sqrt().clamp(0.5, 1.2) * (0.75 + 0.6 * velocity * velocity) / (grain_a / (3.0 * (2.0 - grain_a))).sqrt(),
            rasp: if v.rasp > 0.01 { alive * v.rasp * RASP * (f0 / 200.0).powi(2).min(1.0) * (300.0 / f0).powf(1.3).min(1.0) * 10f32.powf(17.0 * (0.62 - velocity) / 20.0) / (grain_a / (3.0 * (2.0 - grain_a))).sqrt() } else { 0.0 },
            body: ((v.knee_hz / f0) as usize).clamp(1, count),
            air: 0.03 * v.air * p.air.clamp(0.0, 8.0) * LOUD * (0.5 + 0.5 * velocity),
            air_now: 0.0,
            air_lo: [0.0; 3],
            air_hi: 0.0,
            air_a: 1.0 - (-2.0 * PI * v.air_high_hz.min(0.4 * sr) / sr).exp(),
            air_b: 1.0 - (-2.0 * PI * v.air_low_hz / sr).exp(),
            size,
            w: 0,
            back,
            frac,
            throw,
            bell,
            out_x1: 0.0,
            out_y1: 0.0,
            out_r,
            begun: usize::MAX,
        }
    }

    /// Samples until the note has died away.
    pub fn len(&self) -> usize {
        self.len
    }

    /// The loudness `t` seconds into the note (1 = the held note): a fast rise (an accent
    /// overshoots), the bloom, then it tapers a little, and it stops at the end.
    fn level(&self, t: f32) -> f32 {
        let on = |t: f32| {
            let x = (t / self.rise).max(0.0);
            let fast = 1.0 - (1.0 + 3.9 * x) * (-3.9 * x).exp();
            let y = ((t - 0.5 * self.rise) / self.bloom).max(0.0);
            let slow = 1.0 - (1.0 + 4.7 * y) * (-4.7 * y).exp();
            let accent = self.over * x * (1.0 - x).exp();
            let sag = 1.0 - self.sag * ((t - self.rise) / self.span).clamp(0.0, 1.0);
            ((self.there + (1.0 - self.there) * fast) * (self.first + (1.0 - self.first) * slow) + accent) * sag
        };
        if t > self.held { on(self.held) * (-(t - self.held) / self.release).exp() } else { on(t) }
    }

    /// The slow things, every [`CTRL`] samples: loudness, pitch, where the partials go.
    fn control(&mut self, i: usize, first: bool) {
        let sr = self.sr;
        let t = i as f32 / sr;
        let n = self.ticks;
        self.ticks += 1;
        let shimmer = self.shimmers * self.shimmer.step(n, &mut self.rng);
        let flux = self.shimmers * self.flux.step(n, &mut self.rng);
        // one partial after the other gets a new place to wander to (each about every 85 ms;
        // a slower sway takes its turns further apart)
        let turn = ((n / self.sway_every) % 256) as usize;
        if n % self.sway_every == 0 && turn < self.count {
            self.sway_to[turn] = self.sway_depth * self.rng.next();
        }
        let mut wave = 0.0;
        if (self.vib > 0.0 || self.vib_level > 0.0) && t > 0.25 {
            let ramp = ((t - 0.25) / 0.5).min(1.0);
            wave = ramp * (2.0 * PI * self.vib_hz * t + self.vib_phase).sin();
        }
        let level = self.level(t) * (1.0 + 0.07 * shimmer) * (1.0 + self.vib_level * wave);

        // the lips (or the reed, the breath) find the note: off at first, then on pitch
        let u = (t / self.settle_secs).min(1.0);
        let find = (1.5 * PI * u.powf(1.3)).cos() * (1.0 - 0.5 * u);
        let mut cents = self.settle * if find > 0.0 { find } else { self.overshoot * find } + self.glide * (-t / self.glide_secs).exp();
        cents += self.wander * (2.8 * self.drift.step(n, &mut self.rng) + 2.8 * self.wobble.step(n, &mut self.rng)) + self.vib * wave;
        if self.note.modulated() {
            cents += 100.0 * self.note.pitch_offset(t);
        }
        let f = self.f0 * 2f32.powf(cents / 1200.0);
        let inc = f / sr;
        if first {
            self.inc = inc;
            self.inc_step = 0.0;
        } else {
            self.inc_step = (inc - self.inc) / CTRL as f32;
        }

        // the softer at this moment, the steeper the partials fall above the knee (the brightness
        // comes a moment after the loudness; it wanders, vibrato moves it a little); then all of
        // them together are made exactly as loud as the note is now
        let k = if level > self.follow { self.follow_up } else { self.follow_down };
        self.follow += (level - self.follow) * k;
        let softer = -20.0 * self.follow.clamp(1e-3, 4.0).log10();
        let tilt = (self.tilt + self.per_db * softer + self.per_flux * (flux - 0.7 * self.vib / 30.0 * wave)).clamp(1.5, 70.0);
        let top = ((0.47 * sr / f) as usize).min(self.count);
        let mut raw = [0.0f32; PARTIALS];
        let mut power = 0.0f32;
        for (k, r) in raw.iter_mut().enumerate().take(top) {
            self.sway[k] += (self.sway_to[k] - self.sway[k]) * self.sway_k;
            *r = self.env[k] * (-0.11513 * (tilt * self.above[k] - self.sway[k])).exp();
            power += *r * *r;
        }
        let gain = level.max(0.0) * self.loud / (0.5 * power).sqrt().max(1e-9);
        for k in 0..self.count {
            let to = raw[k] * gain * self.undo[k];
            self.step[k] = (to - self.amp[k]) / CTRL as f32;
        }
        self.air_now = self.air * level.clamp(0.0, 1.5);
    }

    /// Sample `i` of the note (from its start); `a`: the arena slot given to [`BlownVoice::start`].
    #[inline]
    pub fn sample(&mut self, i: usize, a: &mut [f32]) -> f32 {
        if self.begun == usize::MAX {
            self.begun = i;
            self.control(i, true);
        } else if i % CTRL == 0 {
            self.control(i, false);
        }
        self.inc += self.inc_step;
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        // all partials from one phase, each at its own place in the period: cos(kθ + φ) by repeated rotation
        let (s1, c1) = (2.0 * PI * self.phase).sin_cos();
        let (mut s, mut c) = (s1, c1);
        let mut flow = 0.0f32;
        if self.rasp == 0.0 {
            for k in 0..self.count {
                self.amp[k] += self.step[k];
                flow += self.amp[k] * (c * self.turn_c[k] - s * self.turn_s[k]);
                let c2 = c * c1 - s * s1;
                s = s * c1 + c * s1;
                c = c2;
            }
        } else {
            // a reed: the body of the tone stands still, the buzz above it comes a moment
            // early or late – all its partials together, so the pulse they make is whole
            for k in 0..self.body {
                self.amp[k] += self.step[k];
                flow += self.amp[k] * (c * self.turn_c[k] - s * self.turn_s[k]);
                let c2 = c * c1 - s * s1;
                s = s * c1 + c * s1;
                c = c2;
            }
            let e = self.rasp * self.grain;
            let (se, ce) = (e - e * e * e / 6.0, 1.0 - 0.5 * e * e + e * e * e * e / 24.0);
            let (s1, c1) = (s1 * ce + c1 * se, c1 * ce - s1 * se);
            let (sa, ca) = ((self.body + 1) as f32 * e).sin_cos();
            (s, c) = (s * ca + c * sa, c * ca - s * sa);
            for k in self.body..self.count {
                self.amp[k] += self.step[k];
                flow += self.amp[k] * (c * self.turn_c[k] - s * self.turn_s[k]);
                let c2 = c * c1 - s * s1;
                s = s * c1 + c * s1;
                c = c2;
            }
        }
        // no cycle is quite like the last: slow noise on the tone itself – it follows the
        // tone's own spectrum and is gone when the tone is
        let noise = self.rng.next();
        self.grain += self.grain_a * (noise - self.grain);
        flow *= 1.0 + self.grain_depth * self.grain;
        // and the breath beside the tone
        let mut air = self.rng.next();
        for z in self.air_lo.iter_mut() {
            *z += self.air_a * (air - *z);
            air = *z;
        }
        self.air_hi += self.air_b * (air - self.air_hi);
        flow += (air - self.air_hi) * self.air_now;

        // the tube: what the bell threw back a round trip ago joins the flow; the bell throws
        // the lows of that back again and lets the rest out
        let y = if self.throw > 0.02 {
            let p0 = (self.w + self.size - self.back) % self.size;
            let p1 = if p0 == 0 { self.size - 1 } else { p0 - 1 };
            let wave = flow + a[p0] * (1.0 - self.frac) + a[p1] * self.frac;
            let thrown = self.throw * self.bell.process(wave);
            a[self.w] = thrown;
            self.w = if self.w + 1 == self.size { 0 } else { self.w + 1 };
            wave - thrown
        } else {
            flow
        };
        let mut out = y - self.out_x1 + self.out_r * self.out_y1;
        self.out_x1 = y;
        self.out_y1 = out;

        let since = (i - self.begun) as f32 / (0.004 * self.sr);
        if since < 1.0 && (self.begun > 0 || self.start == Start::Slurred) {
            out *= since;
        }
        let left = self.len.saturating_sub(i) as f32 / (0.005 * self.sr);
        if left < 1.0 {
            out *= left;
        }
        if out.is_finite() { out.clamp(-1.5, 1.5) } else { 0.0 }
    }
}

/// Renders notes of the instrument `v`, played as `p` says (each note a voice, led by its
/// neighbours).
pub fn render(notes: &[NoteSpec], total_secs: f32, sr: f32, v: &Voicing, p: &Touch) -> Vec<f32> {
    let mut out = vec![0f32; ((total_secs.max(0.0) + RELEASE + 0.05) * sr) as usize];
    let around = phrases(&notes.iter().map(|n| (n.start_secs, n.dur_secs, n.midi)).collect::<Vec<_>>());
    let mut arena = vec![0f32; crate::live::arena_len(sr)];
    for (k, n) in notes.iter().enumerate() {
        let start = (n.start_secs.max(0.0) * sr) as usize;
        if start >= out.len() {
            continue;
        }
        let mut voice = BlownVoice::start(n, sr, v, p, &around[k], k as u32 * 7919 + 31, &mut arena);
        let len = voice.len().min(out.len() - start);
        for i in 0..len {
            out[start + i] += voice.sample(i, &mut arena);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voicing::TRUMPET;

    const SR: f32 = 48_000.0;

    /// Amplitudes of the first `n` partials of `f0` in `x` and their centroid (weighted by amplitude). Short Hann
    /// windows, the power averaged over them: a partial that wanders a few hertz still counts.
    fn partials(x: &[f32], f0: f32, n: usize) -> (f32, Vec<f32>) {
        let win = x.len().min(1024);
        let amp = |f: f32| {
            let (mut power, mut frames, mut at) = (0.0f64, 0, 0usize);
            while at + win <= x.len() {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, v) in x[at..at + win].iter().enumerate() {
                    let w = 0.5 - 0.5 * (2.0 * PI * i as f32 / win as f32).cos();
                    let ph = 2.0 * std::f64::consts::PI * f as f64 * i as f64 / SR as f64;
                    re += (w * v) as f64 * ph.cos();
                    im += (w * v) as f64 * ph.sin();
                }
                power += re * re + im * im;
                frames += 1;
                at += win / 2;
            }
            (4.0 * (power / frames.max(1) as f64).sqrt() / win as f64) as f32
        };
        let a: Vec<f32> = (1..=n).filter(|&k| k as f32 * f0 < 0.45 * SR).map(|k| amp(k as f32 * f0)).collect();
        let c = a.iter().enumerate().map(|(k, v)| (k + 1) as f32 * f0 * v).sum::<f32>() / a.iter().sum::<f32>().max(1e-12);
        (c, a)
    }

    fn held(midi: f32, vel: f32, p: &Touch) -> Vec<f32> {
        render(&[NoteSpec::new(0.0, 0.8, midi, vel)], 0.8, SR, &TRUMPET, p)
    }

    fn steady() -> Touch {
        Touch { vibrato: 0.0, ..Default::default() }
    }

    #[test]
    fn louder_is_brighter_and_the_attack_starts_dark() {
        let p = steady();
        let mut last = 0.0;
        for vel in [0.3, 0.6, 0.95] {
            let x = held(60.0, vel, &p);
            let (c, _) = partials(&x[(0.3 * SR) as usize..(0.7 * SR) as usize], midi_to_hz(60.0), 40);
            assert!(c > last * 1.1, "velocity {vel}: centroid {c} after {last}");
            last = c;
        }
        let x = held(60.0, 0.8, &p);
        let (early, _) = partials(&x[(0.004 * SR) as usize..(0.024 * SR) as usize], midi_to_hz(60.0), 40);
        let (late, _) = partials(&x[(0.3 * SR) as usize..(0.7 * SR) as usize], midi_to_hz(60.0), 40);
        assert!(early < late * 0.85, "attack {early} Hz, held {late} Hz");
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        let tail = &x[((0.8 + RELEASE) * SR) as usize..];
        assert!(tail.iter().all(|v| v.abs() < 1e-4), "silent afterwards");
    }

    #[test]
    fn a_reeds_buzz_is_a_pulse_that_never_falls_quite_where_the_last_one_did() {
        use crate::voicing::SAX;
        // a note with a whole number of samples per period, its pitch held still: what is
        // left of the highs (the difference of neighbours) when the period before is
        // taken away, and how much of a peak per period the highs make
        let period = 200usize;
        let midi = 69.0 + 12.0 * (SR / period as f32 / 440.0).log2();
        let still = Voicing { wander: 0.0, settle: 0.0, settle_low: 0.0, ..SAX };
        let highs = |v: &Voicing| -> Vec<f32> {
            let x = render(&[NoteSpec::new(0.0, 1.0, midi, 0.7)], 1.2, SR, v, &Touch { vibrato: 0.0, ..Touch::default() });
            let (a, e) = ((0.4 * SR) as usize, (0.8 * SR) as usize);
            (a..e).map(|i| x[i] - x[i - 1]).collect()
        };
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        let unlike = |h: &[f32]| rms(&(period..h.len()).map(|i| h[i] - h[i - period]).collect::<Vec<_>>()) / rms(h);
        let peak = |h: &[f32]| h.iter().fold(0.0f32, |m, v| m.max(v.abs())) / rms(h);
        let (reed, smooth, scattered) = (highs(&still), highs(&Voicing { rasp: 0.0, ..still }), highs(&Voicing { scatter: 1.0, ..still }));
        assert!(unlike(&reed) > 3.0 * unlike(&smooth), "the buzz jitters: {} against {}", unlike(&reed), unlike(&smooth));
        assert!(unlike(&reed) < 0.5, "and is still a tone: {}", unlike(&reed));
        assert!(peak(&reed) > 1.15 * peak(&scattered), "a pulse per period: {} against {}", peak(&reed), peak(&scattered));
        assert!(reed.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn neighbours_lead_voice_by_voice() {
        // a line over a held note, then a chord that moves on
        let n = [(0.0, 4.0, 48.0), (0.0, 1.0, 60.0), (1.0, 1.0, 62.0), (1.95, 1.0, 64.0), (4.0, 1.0, 60.0), (4.0, 1.0, 64.0), (5.0, 1.0, 59.0), (5.0, 1.0, 65.0)];
        let ph = phrases(&n);
        assert!(ph[1].gap.is_infinite() && (ph[1].next - 1.0).abs() < 1e-5 && ph[1].to == 62.0);
        assert!(ph[2].gap.abs() < 1e-5 && ph[2].from == 60.0);
        assert!((ph[3].gap + 0.05).abs() < 1e-5 && ph[3].from == 62.0, "an overlap is a slur");
        assert!(ph[6].from == 60.0 && ph[7].from == 64.0, "each chord note follows the nearest one: {:?} {:?}", ph[6], ph[7]);
        assert!(ph[0].next.is_finite() || ph[4].gap.is_finite() || ph[5].gap.is_finite());
    }

    /// Partials and centroid at three dynamics (cargo test --release -p klang-dsp trumpet_spectra -- --ignored --nocapture).
    #[test]
    #[ignore]
    fn trumpet_spectra() {
        let p = steady();
        for midi in [52.0, 58.0, 64.0, 70.0, 76.0, 82.0] {
            for vel in [0.25, 0.6, 1.0] {
                let x = held(midi, vel, &p);
                let (c, a) = partials(&x[(0.3 * SR) as usize..(0.7 * SR) as usize], midi_to_hz(midi), 40);
                let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                let rms = (x[(0.3 * SR) as usize..(0.7 * SR) as usize].iter().map(|v| v * v).sum::<f32>() / (0.4 * SR)).sqrt();
                let top = a.iter().fold(0.0f32, |m, v| m.max(*v));
                let hb = midi_to_hz(midi) * (a.iter().enumerate().map(|(k, v)| (k + 1) as f32 * v).sum::<f32>() / a.iter().sum::<f32>() - 1.0);
                eprintln!("TRP {midi:.0} v{vel}: c {c:5.0} hb {hb:5.0} pk {peak:.2} crest {:4.1} rms {:5.1} dB [{}]", 20.0 * (peak / rms).log10(), 20.0 * rms.log10(), a.iter().map(|d| format!("{:.0}", 20.0 * (d / top).log10())).collect::<Vec<_>>().join(" "));
            }
        }
    }

    /// Level of partial `k` of `f0` around sample `at` (Hann window of `win` samples).
    fn level_at(x: &[f32], f0: f32, k: usize, at: usize, win: usize) -> f32 {
        let a = at.saturating_sub(win / 2);
        let seg = &x[a.min(x.len())..(a + win).min(x.len())];
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in seg.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * PI * i as f32 / win as f32).cos();
            let ph = 2.0 * std::f64::consts::PI * (k as f32 * f0) as f64 * i as f64 / SR as f64;
            re += (w * v) as f64 * ph.cos();
            im += (w * v) as f64 * ph.sin();
        }
        (4.0 * (re * re + im * im).sqrt() / win as f64) as f32
    }

    /// Cents the fundamental is off between `from` and `to` seconds (phase of the demodulated fundamental).
    fn cents_off(x: &[f32], f0: f32, from: f32, to: f32) -> f32 {
        let win = (0.04 * SR) as usize;
        let hop = (0.01 * SR) as usize;
        let mut phases = Vec::new();
        let mut at = (from * SR) as usize;
        while at + win < ((to * SR) as usize).min(x.len()) {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for i in 0..win {
                let w = 0.5 - 0.5 * (2.0 * PI * i as f32 / win as f32).cos();
                let ph = 2.0 * std::f64::consts::PI * f0 as f64 * (at + i) as f64 / SR as f64;
                re += (w * x[at + i]) as f64 * ph.cos();
                im -= (w * x[at + i]) as f64 * ph.sin();
            }
            phases.push(im.atan2(re));
            at += hop;
        }
        // unwrap, then the mean slope
        let mut total = 0.0f64;
        for w in phases.windows(2) {
            let mut d = w[1] - w[0];
            while d > std::f64::consts::PI {
                d -= 2.0 * std::f64::consts::PI;
            }
            while d < -std::f64::consts::PI {
                d += 2.0 * std::f64::consts::PI;
            }
            total += d;
        }
        let hz = total / (2.0 * std::f64::consts::PI) / ((phases.len() - 1) as f64 * hop as f64 / SR as f64);
        (1200.0 * ((f0 as f64 + hz) / f0 as f64).log2()) as f32
    }

    /// Sudden jumps of the highs (above 5 kHz): the loudest half-millisecond against the 4 ms
    /// before it, in dB, with its time – a click shows as a jump of far more than 20 dB.
    fn jumps(x: &[f32], top: usize) -> Vec<(f32, f32, f32)> {
        let a = (-2.0 * PI * 5000.0 / SR).exp();
        let mut h = x.to_vec();
        for _ in 0..2 {
            let (mut x1, mut y1) = (0.0f32, 0.0f32);
            for o in h.iter_mut() {
                let y = a * (y1 + *o - x1);
                x1 = *o;
                y1 = y;
                *o = y;
            }
        }
        let frame = (0.0005 * SR) as usize;
        let e: Vec<f32> = h.chunks(frame).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
        let floor = 1e-5f32;
        let mut found: Vec<(f32, f32, f32)> = Vec::new();
        for i in 8..e.len() {
            let before = e[i - 8..i].iter().fold(0.0f32, |m, v| m.max(*v)).max(floor);
            let db = 20.0 * (e[i].max(floor) / before).log10();
            if db > 6.0 {
                found.push((db, i as f32 * frame as f32 / SR, 20.0 * e[i].max(floor).log10()));
            }
        }
        found.sort_by(|a, b| (b.0 + 0.5 * b.2).total_cmp(&(a.0 + 0.5 * a.2)));
        found.truncate(top);
        found
    }

    /// Tuning, the attack partial by partial, jumps in the highs
    /// (cargo test --release -p klang-dsp trumpet_checks -- --ignored --nocapture).
    #[test]
    #[ignore]
    fn trumpet_checks() {
        let p = steady();
        let mut worst = 0.0f32;
        for midi in (52..=84).step_by(2) {
            for vel in [0.3, 0.7, 1.0] {
                let x = held(midi as f32, vel, &p);
                let c = cents_off(&x, midi_to_hz(midi as f32), 0.15, 0.75);
                worst = worst.max(c.abs());
                if c.abs() > 3.0 {
                    eprintln!("TUNE {midi} v{vel}: {c:+.1} cents");
                }
            }
        }
        eprintln!("TUNE worst {worst:.1} cents");
        for (midi, vel) in [(58.0, 0.7), (58.0, 1.0), (70.0, 0.7), (77.0, 0.9), (60.0, 0.35)] {
            let x = held(midi, vel, &p);
            let f0 = midi_to_hz(midi);
            let win = (0.012 * SR) as usize;
            let mut line = format!("ATTACK {midi:.0} v{vel}:");
            for k in [1usize, 2, 3, 5, 8, 12] {
                if k as f32 * f0 > 0.4 * SR {
                    continue;
                }
                let full = level_at(&x, f0, k, (0.4 * SR) as usize, (0.1 * SR) as usize).max(1e-9);
                let (mut t10, mut t50, mut t90) = (f32::NAN, f32::NAN, f32::NAN);
                let mut at = 0usize;
                while at < (0.25 * SR) as usize {
                    let l = level_at(&x, f0, k, at, win) / full;
                    let t = 1000.0 * at as f32 / SR;
                    if t10.is_nan() && l > 0.1 {
                        t10 = t;
                    }
                    if t50.is_nan() && l > 0.5 {
                        t50 = t;
                    }
                    if t90.is_nan() && l > 0.9 {
                        t90 = t;
                    }
                    at += (0.001 * SR) as usize;
                }
                line += &format!("  h{k} {t10:.0}/{t50:.0}/{t90:.0}");
            }
            eprintln!("{line}  ms (10/50/90 %)");
            let j = jumps(&x, 3);
            eprintln!("JUMPS {midi:.0} v{vel}: {}", j.iter().map(|(db, t, at)| format!("+{db:.0} dB to {at:.0} dB @{t:.4}")).collect::<Vec<_>>().join(", "));
        }
        // a slur, a tongued pair, a slur down
        for (name, notes) in [
            ("slur up", vec![NoteSpec::new(0.0, 0.53, 67.0, 0.7), NoteSpec::new(0.5, 0.5, 72.0, 0.7)]),
            ("slur down", vec![NoteSpec::new(0.0, 0.53, 72.0, 0.7), NoteSpec::new(0.5, 0.5, 71.0, 0.7)]),
            ("tongued", vec![NoteSpec::new(0.0, 0.5, 67.0, 0.7), NoteSpec::new(0.5, 0.5, 67.0, 0.7)]),
        ] {
            let x = render(&notes, 1.0, SR, &TRUMPET, &p);
            let frame = (0.004 * SR) as usize;
            let rms: Vec<f32> = x.chunks(frame).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
            let hold = rms[(0.3 * SR) as usize / frame];
            let line: Vec<String> = ((0.46 * SR) as usize / frame..(0.58 * SR) as usize / frame).map(|i| format!("{:.0}", 20.0 * (rms[i] / hold).max(1e-4).log10())).collect();
            eprintln!("JOIN {name}: {} dB (4 ms steps from 0.46 s)", line.join(" "));
            let j = jumps(&x, 3);
            eprintln!("JUMPS {name}: {}", j.iter().map(|(db, t, at)| format!("+{db:.0} dB to {at:.0} dB @{t:.4}")).collect::<Vec<_>>().join(", "));
        }
    }
}
