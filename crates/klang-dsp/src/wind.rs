//! Wind instruments: brass (trumpet, flugelhorn, trombone, horn, tuba) and
//! woodwinds (flute, clarinet, oboe, saxophone, bassoon).
//!
//! [`WindVoice`] is one note. It is the blown voice of [`crate::blown`], played from what
//! was measured on recordings of the instruments ([`crate::voicing`]); [`voiced`] turns the
//! controls ([`WindParams`]) into the instrument and the way it is played. The voice takes
//! its tube from an arena slot (no allocation in the audio thread) and clears it when it
//! starts; the live mixer and [`render_wind`] use it alike, so playback and export sound
//! the same sample for sample.
//!
//! Below that, the voices that were there before – kept to compare with by ear
//! ([`render_bore`]), nothing plays through them any more. They are physical models: each
//! note a bore (digital waveguide: a delay line with losses and a reflection) driven by
//! what excites it:
//! * **brass** – buzzing lips: a resonance tuned near the note opens and closes
//!   the air flow with the pressure difference between mouth and bore,
//! * **clarinet** – a reed on a cylindrical bore (odd partials),
//! * **saxophone, oboe, bassoon** – a pressure-controlled reed valve on a bore
//!   with all partials (the same valve as the lips, without their scoop),
//!   coloured by the instrument's formants (oboe high and nasal … bassoon low),
//! * **flute** – an air jet against an edge: a jet delay and a cubic jet.

use crate::bass::Svf;
use crate::blown::{phrases, BlownVoice, Phrase, Touch};
use crate::live::arena_len;
use crate::notes::midi_to_hz;
use crate::synth::{Biquad, NoteSpec, Rng};
use crate::voicing::{self, Voicing};
use std::f32::consts::PI;

/// Sound of a wind instrument; all values 0…1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindParams {
    /// Brass (buzzing lips) – otherwise woodwind (reed or air jet).
    pub brass: bool,
    /// dark ↔ bright: lip tension (brass), losses in the bore (woodwinds)
    pub helligkeit: f32,
    /// round ↔ blaring: how hard the player blows when playing loud
    pub schmettern: f32,
    /// full ↔ hollow: woodwinds from about 0.5 on: the clarinet's cylindrical bore
    pub hohl: f32,
    /// clean ↔ airy: breath noise; woodwinds from about 0.45 on: an air jet (flute)
    pub luft: f32,
    /// soft ↔ crisp: how fast the note speaks (and the lips' scoop)
    pub ansatz: f32,
    /// none ↔ wide: vibrato that sets in after the attack
    pub vibrato: f32,
    /// small ↔ large: losses and response (trumpet ↔ tuba, oboe ↔ bassoon)
    pub koerper: f32,
    /// open ↔ muted (brass): a mute in the bell – thin, nasal
    pub daempfer: f32,
}

impl Default for WindParams {
    fn default() -> Self {
        Self { brass: true, helligkeit: 0.45, schmettern: 0.55, hohl: 0.1, luft: 0.12, ansatz: 0.55, vibrato: 0.1, koerper: 0.25, daempfer: 0.0 }
    }
}

/// Longest time a note sounds after its end (seconds).
pub const RELEASE_MAX: f32 = crate::blown::RELEASE;

/// The lips' resonance: quality and gain for steady pressure.
const LIP_Q: f32 = 4.0;
const LIP_GAIN: f32 = 2.8;
/// The brass formants: quality and how much of each is added.
const BRASS_FORM_Q: f32 = 0.7;
const BRASS_FORM_G: (f32, f32) = (1.0, 1.0);
/// Longest shift of the brass's wave steepening (samples): the loudest crest arrives this much early.
const STEEP_MAX: f32 = 12.0;
/// How fast the steepening shift may change (samples per sample, below 1).
const STEEP_RATE: f32 = 0.35;
/// Length of the steepening line (a power of two, more than twice [`STEEP_MAX`]).
const STEEP_LEN: usize = 64;

/// Bore length factor that puts the flute on pitch (measured with `calibrate`).
const FLUTE_TUNE: f32 = 1.0128;
/// Highest note the flute's jet model plays (D6); above it a nearly pure tone.
const FLUTE_TOP: f32 = 86.5;

/// The way the bore is driven.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Model {
    Lips,
    Clarinet,
    Conical,
    Jet,
}

fn model_of(p: &WindParams) -> Model {
    if p.brass {
        Model::Lips
    } else if p.hohl >= 0.5 {
        Model::Clarinet
    } else if p.luft >= 0.45 {
        Model::Jet
    } else {
        Model::Conical
    }
}

/// A delay line in an arena slot (fractional delay, linear interpolation).
#[derive(Clone, Copy)]
struct Line {
    off: usize,
    size: usize,
    w: usize,
}

impl Line {
    fn new(off: usize, size: usize, arena: &mut [f32]) -> Line {
        arena[off..off + size].fill(0.0);
        Line { off, size, w: 0 }
    }

    /// Writes `input` and returns what was written `delay` samples before it.
    #[inline]
    fn tick(&mut self, a: &mut [f32], input: f32, delay: f32) -> f32 {
        a[self.off + self.w] = input;
        let d = delay.clamp(1.0, (self.size - 2) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let p0 = (self.w + self.size - i) % self.size;
        let p1 = if p0 == 0 { self.size - 1 } else { p0 - 1 };
        self.w = if self.w + 1 == self.size { 0 } else { self.w + 1 };
        a[self.off + p0] * (1.0 - f) + a[self.off + p1] * f
    }
}

/// Bore length factor that puts the valve (lips, reed) on pitch: it speaks above the bore's
/// mode, more so the lower the note (measured with `calibrate`: cents as a parabola).
/// `at_c4`: cents at middle C, `slope`: cents fewer per semitone up (brass is blown harder than
/// the reeds and needs a little more).
fn valve_tune(midi: f32, at_c4: f32, slope: f32) -> f32 {
    let d = midi - 60.0;
    2f32.powf((at_c4 - slope * d + 0.0345 * d * d) / 1200.0)
}

/// Phase delay (samples) of the loss filter y = (1 − c)·x + c·x₋₁ at low frequencies.
fn one_zero_delay(c: f32) -> f32 {
    c
}

/// Phase delay (samples) of a one-pole low-pass y = (1 − p)·x + p·y₋₁ at `hz`.
fn one_pole_delay(pole: f32, hz: f32, sr: f32) -> f32 {
    let w = 2.0 * PI * hz / sr;
    (pole * w.sin()).atan2(1.0 - pole * w.cos()) / w
}

/// One note of the waveguide voices (see the module).
struct BoreVoice {
    model: Model,
    note: NoteSpec,
    modulated: bool,
    sr: f32,
    held: f32,
    len: usize,
    attack: f32,
    release: f32,
    /// breath pressure at full level (the velocity decides how hard the player blows)
    pressure: f32,
    out_gain: f32,
    /// bore length in samples at the note's pitch (delay, without modulation)
    delay: f32,
    /// conical bore: the reed's place along it; jet: the jet delay's share
    split: f32,
    lines: [Line; 2],
    last: [f32; 2],
    /// loss filter (one-zero / one-pole) and DC blocker
    loss_c: f32,
    loss_x1: f32,
    loss_y1: f32,
    dc_x1: f32,
    dc_y1: f32,
    /// brass: the lips' resonance (tension × note) and its state
    lip_ratio: f32,
    lip_a1: f32,
    lip_a2: f32,
    lip_b0: f32,
    lip_y1: f32,
    lip_y2: f32,
    lip_hz: f32,
    reflect: f32,
    scoop: f32,
    scoop_t: f32,
    noise: f32,
    vib_depth: f32,
    vib_phase: f32,
    /// slow random drift of the pitch (cents) and its target
    drift: f32,
    drift_to: f32,
    mute: f32,
    mute_bp: Biquad,
    mute_hp: Biquad,
    /// bell: brass radiates its highs better than its lows (first-order high-pass mix)
    bell: f32,
    bell_x1: f32,
    /// pole of the bell's high-pass (the smaller the bell, the higher it radiates)
    bell_pole: f32,
    bell_y1: f32,
    rng: Rng,
    /// brass: what the bell radiates – small and bright (trumpet) … wide and dark (horn, tuba);
    /// it opens with loudness (the wave steepens in the bore: brassy when blown hard)
    radiate: bool,
    rad: Svf,
    rad2: Svf,
    rad_g: f32,
    rad_base: f32,
    rad_oct: f32,
    /// two formants of the instrument (reeds on a conical bore, brass) and how much of each
    formants: Option<(Biquad, Biquad)>,
    form_g: (f32, f32),
    /// flute above [`FLUTE_TOP`]: a nearly pure tone instead of the jet
    pure: bool,
    phase: f32,
    breath_bp: Biquad,
    /// the breath's turbulence: white noise low-passed (one pole)
    turb: f32,
    turb_a: f32,
    /// how much of it goes into the valve, the reed or the jet (the rest is air on the outside)
    inject: f32,
    /// brass: wave steepening on the way out – a short line read earlier the higher the pressure
    steep: [f32; STEEP_LEN],
    steep_w: usize,
    steep_k: f32,
    steep_s: f32,
    /// what leaves the instrument has no DC: a jet or a valve blown on shifts the mean (a thump)
    out_x1: f32,
    out_y1: f32,
    out_r: f32,
}

impl BoreVoice {
    /// Starts note `n` (seed: its noise and vibrato phase); `arena`: a slot of
    /// [`arena_len`] floats for the delay lines (cleared here).
    pub fn start(n: &NoteSpec, sr: f32, p: &WindParams, seed: u32, arena: &mut [f32]) -> BoreVoice {
        let c = |v: f32| v.clamp(0.0, 1.0);
        let (ansatz, koerper, hell, blow) = (c(p.ansatz), c(p.koerper), c(p.helligkeit), c(p.schmettern));
        let model = model_of(p);
        let held = n.dur_secs.max(0.03);
        let velocity = n.velocity.clamp(0.0, 1.0);
        let freq = midi_to_hz(n.midi).clamp(20.0, sr * 0.2);
        let cap = arena.len() / 2;
        let lines = [Line::new(0, cap, arena), Line::new(cap, cap, arena)];
        let mut rng = Rng(seed.wrapping_mul(2_654_435_761) | 1);
        let vib_phase = rng.next().abs() * 2.0 * PI;
        let brightness = n.brightness.clamp(-1.0, 1.0);
        // losses: brighter = less damping in the loop (the note's own brightness adds to it)
        let bright = (hell + 0.3 * brightness).clamp(0.0, 1.0);
        let (attack, release) = match model {
            Model::Lips => (0.025 + 0.07 * (1.0 - ansatz) + 0.04 * koerper, 0.06 + 0.12 * koerper),
            Model::Jet => (0.03 + 0.06 * (1.0 - ansatz), 0.06),
            _ => (0.018 + 0.06 * (1.0 - ansatz) + 0.03 * koerper, 0.05 + 0.08 * koerper),
        };
        let mut v = BoreVoice {
            model,
            note: *n,
            modulated: n.modulated(),
            sr,
            held,
            len: ((held + release.min(RELEASE_MAX)) * sr) as usize,
            attack,
            release: release.min(RELEASE_MAX),
            pressure: 0.0,
            out_gain: 1.0,
            delay: 0.0,
            split: 0.0,
            lines,
            last: [0.0; 2],
            loss_c: 0.5,
            loss_x1: 0.0,
            loss_y1: 0.0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            lip_ratio: 1.0,
            lip_a1: 0.0,
            lip_a2: 0.0,
            lip_b0: 0.0,
            lip_y1: 0.0,
            lip_y2: 0.0,
            lip_hz: 0.0,
            reflect: 0.85,
            scoop: 0.0,
            scoop_t: 0.03,
            noise: 0.0,
            vib_depth: 0.3 * c(p.vibrato),
            vib_phase,
            drift: 0.0,
            drift_to: 0.0,
            mute: if p.brass { c(p.daempfer) } else { 0.0 },
            mute_bp: Biquad::bandpass(1800.0f32.min(sr * 0.4), 2.0, sr),
            mute_hp: Biquad::highpass(600.0, 0.7, sr),
            bell: 0.0,
            bell_x1: 0.0,
            bell_pole: 0.97,
            bell_y1: 0.0,
            rng,
            formants: None,
            form_g: (1.6, 1.1),
            radiate: false,
            rad: Svf::default(),
            rad2: Svf::default(),
            rad_g: 0.0,
            rad_base: 1000.0,
            rad_oct: 0.0,
            pure: false,
            phase: 0.0,
            breath_bp: Biquad::bandpass((3.0 * freq).min(sr * 0.4), 1.2, sr),
            turb: 0.0,
            turb_a: 1.0 - (-2.0 * PI * 1800.0 / sr).exp(),
            inject: match model { Model::Clarinet => 1.1, Model::Jet => 1.6, _ => 2.2 },
            steep: [0.0; STEEP_LEN],
            steep_w: 0,
            steep_k: 0.0,
            steep_s: 0.0,
            out_x1: 0.0,
            out_y1: 0.0,
            out_r: (-2.0 * PI * (0.3 * freq).clamp(15.0, 90.0) / sr).exp(),
        };
        match model {
            Model::Lips => {
                // the bore plays its second mode: twice the period long, the lips select the note
                v.reflect = 0.85;
                // larger instruments lose their highs in the bore: darker
                v.loss_c = (0.05 + 0.5 * koerper + 0.2 * (1.0 - bright)).min(0.5);
                // the lips pull the pitch up: a longer bore
                v.delay = (2.0 * sr / freq + 3.0) * valve_tune(n.midi, 200.0, 2.92) - one_zero_delay(v.loss_c);
                // above the threshold even when played softly (richer), but never so hard that the lips go wild
                v.pressure = (0.72 + (0.3 + 0.4 * blow) * velocity).min(1.07 + 0.17 * ((n.midi - 50.0) / 12.0).clamp(0.0, 1.0));
                v.out_gain = 1.5;
                v.scoop = 0.15 + 0.4 * (1.0 - ansatz);
                v.scoop_t = 0.03 + 0.05 * (1.0 - ansatz) + 0.03 * koerper;
                v.noise = 0.02 + 0.08 * c(p.luft);
                v.bell = 0.9 - 0.6 * koerper;
                v.bell_pole = (-2.0 * PI * (300.0 + 800.0 * (1.0 - koerper)) / sr).exp();
                v.radiate = true;
                v.rad_base = 430.0 * 2f32.powf(2.4 * (1.0 - koerper) + 1.0 * (bright - 0.5));
                v.rad_oct = 1.2 + 1.6 * blow;
                // the brass formants: trumpet near 1.2 and 2.5 kHz … tuba low
                v.formants = Some((
                    Biquad::bandpass((1250.0 - 950.0 * koerper).min(sr * 0.4), BRASS_FORM_Q, sr),
                    Biquad::bandpass((2600.0 - 1800.0 * koerper).min(sr * 0.4), BRASS_FORM_Q, sr),
                ));
                v.form_g = BRASS_FORM_G;
                v.steep_k = STEEP_MAX * (0.35 + 0.65 * blow) * (1.0 - 0.5 * koerper) * sr / 48_000.0;
            }
            Model::Clarinet => {
                v.loss_c = 0.35 + 0.4 * (1.0 - bright);
                v.delay = 0.5 * sr / freq - one_zero_delay(v.loss_c) - 1.0;
                v.pressure = 0.66 + (0.1 + 0.18 * blow) * velocity;
                v.out_gain = 0.9;
                v.noise = 0.05 + 0.25 * c(p.luft);
            }
            Model::Conical => {
                // a reed valve on a bore with every partial – the lips' valve without its scoop
                v.reflect = 0.85;
                v.loss_c = 0.1 + 0.2 * (1.0 - bright);
                v.delay = (2.0 * sr / freq + 3.0) * valve_tune(n.midi, 190.0, 3.34) - one_zero_delay(v.loss_c);
                v.pressure = 0.55 + (0.25 + 0.35 * blow) * velocity;
                v.out_gain = 1.3;
                v.noise = 0.04 + 0.14 * c(p.luft);
                v.bell = 0.5 - 0.35 * koerper;
                v.radiate = true;
                v.rad_base = 600.0 * 2f32.powf(2.2 * (1.0 - koerper) + 1.0 * (bright - 0.5));
                v.rad_oct = 0.6 + 1.0 * blow;
                // formants: oboe high and nasal (small) … saxophone … bassoon low (large)
                v.formants = Some((
                    Biquad::bandpass((1250.0 - 900.0 * koerper).min(sr * 0.4), 3.0, sr),
                    Biquad::bandpass((3000.0 - 1900.0 * koerper).min(sr * 0.4), 3.5, sr),
                ));
            }
            Model::Jet => {
                let pole = (0.7 - 22050.0 / sr + 0.25 * (1.0 - bright)).clamp(0.05, 0.95);
                v.loss_c = pole;
                // overblown: the bore is tuned to 2/3 of the note, the jet makes it speak an octave-fifth up
                let fe = freq * 0.666_66;
                v.delay = (sr / fe - one_pole_delay(pole, fe, sr) - 1.0) * FLUTE_TUNE;
                // high notes: a shorter jet (the lips closer to the edge)
                v.split = 0.32 - 0.006 * (n.midi - 84.0).clamp(0.0, 12.0);
                // the model's jet doesn't reach the third octave: up there a nearly pure tone with breath
                v.pure = n.midi > FLUTE_TOP;
                let above = n.midi - 72.0;
                // low notes speak softly (blown hard they overblow), high ones need more air
                let base = 0.84 + if above < 0.0 { 0.0025 * above.max(-12.0) } else { 0.012 * above.min(12.0) + 0.03 * (above - 12.0).clamp(0.0, 12.0) };
                v.pressure = base + (0.08 + 0.08 * blow) * velocity * (0.2 + 0.8 * ((n.midi - 60.0) / 24.0).clamp(0.0, 1.0));
                v.out_gain = 1.5;
                v.noise = 0.08 + 0.2 * c(p.luft);
            }
        }
        v.set_lips(freq * v.lip_ratio);
        v
    }

    /// Samples until the note has died away.
    pub fn len(&self) -> usize {
        self.len
    }

    fn set_lips(&mut self, hz: f32) {
        if (hz - self.lip_hz).abs() < 0.05 {
            return;
        }
        self.lip_hz = hz;
        // the same quality at every pitch, and the same gain for steady pressure – otherwise low
        // notes keep the lips wide open (a resonance's gain at rest grows as 1/f²)
        let w = 2.0 * PI * hz / self.sr;
        let r = (-w / (2.0 * LIP_Q)).exp();
        self.lip_a2 = r * r;
        self.lip_a1 = -2.0 * r * w.cos();
        self.lip_b0 = LIP_GAIN * (1.0 + self.lip_a1 + self.lip_a2);
    }

    /// Breath envelope at `t` seconds: a smooth rise, held, a release after the end.
    fn level(&self, t: f32) -> f32 {
        let rise = if t < self.attack { 0.5 - 0.5 * (PI * t / self.attack).cos() } else { 1.0 };
        let fall = if t > self.held { (-(t - self.held) * 6.9 / self.release).exp() } else { 1.0 };
        rise * fall
    }

    /// Sample `i` of the note (from its start); `a`: the arena slot given to [`BoreVoice::start`].
    #[inline]
    pub fn sample(&mut self, i: usize, a: &mut [f32]) -> f32 {
        let sr = self.sr;
        let t = i as f32 / sr;
        // pitch: expression, the lips' scoop, vibrato after the attack, a slow drift
        let mut semis = if self.modulated { self.note.pitch_offset(t) } else { 0.0 };
        if self.scoop > 0.0 && t < self.scoop_t {
            let r = 1.0 - t / self.scoop_t;
            semis -= self.scoop * r * r;
        }
        if self.vib_depth > 0.0 && t > 0.2 {
            let ramp = ((t - 0.2) / 0.35).min(1.0);
            semis += self.vib_depth * ramp * (2.0 * PI * 5.4 * t + self.vib_phase).sin();
        }
        if i % 256 == 0 {
            self.drift_to = 0.04 * self.rng.next();
        }
        self.drift += (self.drift_to - self.drift) * 0.0005;
        semis += self.drift;
        let ratio = if semis != 0.0 { 2f32.powf(-semis / 12.0) } else { 1.0 };
        let delay = self.delay * ratio;

        let level = self.level(t);
        let noise = self.rng.next();
        // turbulence is band-limited: white noise into a valve or a jet makes it crackle
        self.turb += self.turb_a * (noise - self.turb);
        let breath = self.pressure * level * (1.0 + self.inject * self.noise * self.turb);
        let y = if self.pure {
            self.phase += midi_to_hz(self.note.midi) / ratio / sr;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            let w = 2.0 * PI * self.phase;
            let tone = w.sin() + 0.1 * (2.0 * w).sin() + 0.03 * (3.0 * w).sin();
            let air = self.breath_bp.process(noise) * self.noise * 1.5;
            0.33 * level * (tone + air)
        } else {
            match self.model {
            Model::Lips | Model::Conical => {
                if i % 16 == 0 {
                    self.set_lips(self.lip_hz_for(ratio));
                }
                let mouth = 0.3 * breath;
                // losses in the bore before the reflection
                let lossy = (1.0 - self.loss_c) * self.last[0] + self.loss_c * self.loss_x1;
                self.loss_x1 = self.last[0];
                let bore = self.reflect * lossy;
                let dp = mouth - bore;
                let lip = self.lip_b0 * dp - self.lip_a1 * self.lip_y1 - self.lip_a2 * self.lip_y2;
                self.lip_y2 = self.lip_y1;
                self.lip_y1 = lip;
                let open = (lip * lip).min(1.0);
                let x = open * mouth + (1.0 - open) * bore;
                // DC blocker
                let x = {
                    let y = x - self.dc_x1 + 0.99 * self.dc_y1;
                    self.dc_x1 = x;
                    self.dc_y1 = y;
                    y
                };
                self.last[0] = self.lines[0].tick(a, x.clamp(-4.0, 4.0), delay);
                // the bell radiates its highs better
                let hp = self.last[0] - self.bell_x1 + self.bell_pole * self.bell_y1;
                self.bell_x1 = self.last[0];
                self.bell_y1 = hp;
                let y = (1.0 - self.bell) * self.last[0] + self.bell * hp;
                let y = if self.steep_k > 0.0 { self.steepen(y, level) } else { y };
                if self.radiate {
                    if i % 16 == 0 {
                        let blown = self.note.velocity.clamp(0.0, 1.0) * level;
                        let cut = (self.rad_base * 2f32.powf(self.rad_oct * blown * blown.sqrt())).min(sr * 0.42);
                        self.rad_g = (PI * cut / sr).tan();
                    }
                    let y = self.rad.lowpass(y, self.rad_g, 1.414);
                    let y = self.rad2.lowpass(y, self.rad_g, 1.414);
                    match self.formants.as_mut() {
                        Some((f1, f2)) => y + self.form_g.0 * f1.process(y) + self.form_g.1 * f2.process(y),
                        None => y,
                    }
                } else {
                    y
                }
            }
            Model::Clarinet => {
                let lossy = (1.0 - self.loss_c) * self.last[0] + self.loss_c * self.loss_x1;
                self.loss_x1 = self.last[0];
                let pd = -0.95 * lossy - breath;
                let reed = (0.7 - 0.3 * pd).clamp(-1.0, 1.0);
                self.last[0] = self.lines[0].tick(a, (breath + pd * reed).clamp(-4.0, 4.0), delay);
                self.last[0] + 0.08 * level * self.noise * self.breath_bp.process(noise)
            }
            Model::Jet => {
                // one-pole loss on the reflection, then DC blocked
                let lossy = (1.0 - self.loss_c) * -self.last[0] + self.loss_c * self.loss_y1;
                self.loss_y1 = lossy;
                let temp = {
                    let y = lossy - self.dc_x1 + 0.995 * self.dc_y1;
                    self.dc_x1 = lossy;
                    self.dc_y1 = y;
                    y
                };
                let pd = breath - 0.5 * temp;
                let pd = self.lines[1].tick(a, pd, self.split * delay);
                let jet = (pd * (pd * pd - 1.0)).clamp(-1.0, 1.0);
                self.last[0] = self.lines[0].tick(a, (jet + 0.5 * temp).clamp(-4.0, 4.0), delay);
                0.3 * self.last[0] + 0.12 * level * self.noise * self.breath_bp.process(noise)
            }
            }
        };
        let y = {
            let d = y - self.out_x1 + self.out_r * self.out_y1;
            self.out_x1 = y;
            self.out_y1 = d;
            d
        };
        let mut y = y * self.out_gain * self.note.velocity.clamp(0.0, 1.0).sqrt();
        if self.mute > 0.0 {
            let m = self.mute_bp.process(self.mute_hp.process(y)) * 2.2;
            y = y * (1.0 - self.mute) + m * self.mute;
        }
        // the last 5 ms fade out, whatever still rings in the bore
        let left = self.len.saturating_sub(i) as f32 / (0.005 * sr);
        if left < 1.0 {
            y *= left;
        }
        if y.is_finite() { y.clamp(-1.5, 1.5) } else { 0.0 }
    }

    /// Wave steepening: louder parts of the wave travel faster through the bore, the crests
    /// catch up with the fronts – what makes brass blare. A short line read the earlier, the higher
    /// the pressure (the shift grows with how hard the note is blown).
    #[inline]
    fn steepen(&mut self, y: f32, level: f32) -> f32 {
        self.steep[self.steep_w] = y;
        let shift = (self.steep_k * 6.0 * level * self.note.velocity.clamp(0.0, 1.0) * y.clamp(-1.5, 1.5)).clamp(-STEEP_MAX, STEEP_MAX);
        // less than a sample per sample: the read position only moves forward (no fold, no crackle)
        self.steep_s += (shift - self.steep_s).clamp(-STEEP_RATE, STEEP_RATE);
        let d = (STEEP_MAX + 1.0 - self.steep_s).clamp(1.0, (STEEP_LEN - 2) as f32);
        let i = d as usize;
        let fr = d - i as f32;
        let p0 = (self.steep_w + STEEP_LEN - i) & (STEEP_LEN - 1);
        let p1 = (p0 + STEEP_LEN - 1) & (STEEP_LEN - 1);
        self.steep_w = (self.steep_w + 1) & (STEEP_LEN - 1);
        self.steep[p0] * (1.0 - fr) + self.steep[p1] * fr
    }

    /// The lips' resonance for the current pitch (`ratio`: delay ratio, below 1 = higher).
    fn lip_hz_for(&self, ratio: f32) -> f32 {
        midi_to_hz(self.note.midi) * self.lip_ratio / ratio
    }
}

/// The measured instrument the controls stand for, and how it is played: brass blends by
/// size (trumpet … tuba), woodwinds by size, breath and how hollow (flute, oboe, clarinet,
/// saxophone, bassoon). Brightness, blare, response and breath count from where the
/// instrument's starting point in the Sound window has them – there it is as measured.
pub fn voiced(p: &WindParams) -> (Voicing, Touch) {
    let c = |v: f32| v.clamp(0.0, 1.0);
    let v = if p.brass { voicing::brass(c(p.koerper)) } else { voicing::woodwind(c(p.koerper), c(p.luft), c(p.hohl)) };
    let touch = Touch {
        bright: c(0.5 + c(p.helligkeit) - v.at[0]),
        blare: c(0.6 + c(p.schmettern) - v.at[1]),
        crisp: c(0.6 + c(p.ansatz) - v.at[2]),
        air: (1.0 + 8.0 * (c(p.luft) - v.at[3])).clamp(0.0, 6.0),
        vibrato: c(p.vibrato),
        mute: if p.brass { c(p.daempfer) } else { 0.0 },
        // brass can be made hollow; with the woodwinds the control leads to the clarinet
        hollow: if p.brass { c((p.hohl - 0.15) / 0.85) } else { 0.0 },
        alive: 0.5,
    };
    (v, touch)
}

/// One blown note: the measured voice ([`crate::blown`]); the waveguide voice it replaced
/// is still here to compare with ([`render_bore`]).
pub struct WindVoice(BlownVoice);

impl WindVoice {
    /// Starts note `n` (seed: its noise and wander); `ph`: its neighbours; `arena`: a slot of
    /// [`arena_len`] floats for the tube (cleared here as far as it is used).
    pub fn start(n: &NoteSpec, sr: f32, p: &WindParams, ph: &Phrase, seed: u32, arena: &mut [f32]) -> WindVoice {
        let (v, touch) = voiced(p);
        WindVoice(BlownVoice::start(n, sr, &v, &touch, ph, seed, arena))
    }

    /// Samples until the note has died away.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Sample `i` of the note (from its start); `a`: the arena slot given to [`WindVoice::start`].
    #[inline]
    pub fn sample(&mut self, i: usize, a: &mut [f32]) -> f32 {
        self.0.sample(i, a)
    }
}

/// Renders wind notes (each note a voice, led by its neighbours; polyphonic – a section
/// plays chords too).
pub fn render_wind(notes: &[NoteSpec], total_secs: f32, sr: f32, p: &WindParams) -> Vec<f32> {
    let mut out = vec![0f32; ((total_secs.max(0.0) + RELEASE_MAX + 0.05) * sr) as usize];
    let around = phrases(&notes.iter().map(|n| (n.start_secs, n.dur_secs, n.midi)).collect::<Vec<_>>());
    let mut arena = vec![0f32; arena_len(sr)];
    for (k, n) in notes.iter().enumerate() {
        let start = (n.start_secs.max(0.0) * sr) as usize;
        if start >= out.len() {
            continue;
        }
        let mut v = WindVoice::start(n, sr, p, &around[k], k as u32 * 7919 + 31, &mut arena);
        let len = v.len().min(out.len() - start);
        for (i, o) in out[start..start + len].iter_mut().enumerate() {
            *o += v.sample(i, &mut arena);
        }
    }
    out
}

/// Renders wind notes with the waveguide voices that were there before the measured ones
/// (for comparisons by ear; nothing plays through them any more).
pub fn render_bore(notes: &[NoteSpec], total_secs: f32, sr: f32, p: &WindParams) -> Vec<f32> {
    let mut out = vec![0f32; ((total_secs.max(0.0) + RELEASE_MAX + 0.05) * sr) as usize];
    let mut arena = vec![0f32; arena_len(sr)];
    for (k, n) in notes.iter().enumerate() {
        let start = (n.start_secs.max(0.0) * sr) as usize;
        if start >= out.len() {
            continue;
        }
        let mut v = BoreVoice::start(n, sr, p, k as u32 * 7919 + 31, &mut arena);
        let len = v.len().min(out.len() - start);
        for (i, o) in out[start..start + len].iter_mut().enumerate() {
            *o += v.sample(i, &mut arena);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::analyze_sound;
    use crate::pitch::{detect_pitch, YinConfig};

    const SR: f32 = 48_000.0;

    fn note(midi: f32, vel: f32) -> Vec<NoteSpec> {
        vec![NoteSpec::new(0.0, 1.0, midi, vel)]
    }

    fn pitch_of(x: &[f32]) -> Option<f32> {
        let mut est: Vec<f32> = detect_pitch(&x[(0.35 * SR) as usize..(0.85 * SR) as usize], SR, &YinConfig::default()).iter().filter_map(|p| p.freq).collect();
        if est.len() < 5 {
            return None;
        }
        est.sort_by(f32::total_cmp);
        Some(est[est.len() / 2])
    }

    fn centroid(x: &[f32]) -> f32 {
        analyze_sound(&x[(0.3 * SR) as usize..(0.8 * SR) as usize], SR).centroid_hz
    }

    fn brass() -> WindParams {
        WindParams { vibrato: 0.0, ..Default::default() }
    }
    fn clarinet() -> WindParams {
        WindParams { brass: false, hohl: 1.0, luft: 0.3, vibrato: 0.0, ..Default::default() }
    }
    fn sax() -> WindParams {
        WindParams { brass: false, hohl: 0.0, luft: 0.2, koerper: 0.5, vibrato: 0.0, ..Default::default() }
    }
    fn flute() -> WindParams {
        WindParams { brass: false, hohl: 0.0, luft: 0.7, helligkeit: 0.2, vibrato: 0.0, ..Default::default() }
    }

    #[test]
    fn every_model_speaks_in_tune_and_dies_away() {
        for (name, p, notes) in [
            ("brass", brass(), [48.0, 55.0, 60.0, 67.0, 72.0].as_slice()),
            ("clarinet", clarinet(), [52.0, 57.0, 64.0, 69.0].as_slice()),
            ("conical", sax(), [52.0, 57.0, 64.0, 69.0].as_slice()),
            ("flute", flute(), [62.0, 67.0, 72.0, 79.0].as_slice()),
        ] {
            for &m in notes {
                let x = render_wind(&note(m, 0.8), 1.0, SR, &p);
                assert!(x.iter().all(|v| v.is_finite()), "{name} {m}: finite");
                let peak = x.iter().fold(0f32, |a, v| a.max(v.abs()));
                assert!(peak > 0.05 && peak < 1.5, "{name} {m}: peak {peak}");
                let hz = pitch_of(&x).unwrap_or(0.0);
                let cents = 1200.0 * (hz / midi_to_hz(m)).log2();
                assert!(cents.abs() < 35.0, "{name} {m}: {hz:.1} Hz, {cents:.0} cents off");
                let tail = &x[((1.0 + RELEASE_MAX) * SR) as usize..];
                assert!(tail.iter().all(|v| v.abs() < 1e-3), "{name} {m}: silent afterwards");
            }
        }
    }

    #[test]
    fn brass_gets_brighter_when_blown_harder() {
        let soft = centroid(&render_wind(&note(60.0, 0.3), 1.0, SR, &brass()));
        let loud = centroid(&render_wind(&note(60.0, 1.0), 1.0, SR, &brass()));
        assert!(loud > soft * 1.15, "brass {soft} → {loud}");
    }

    #[test]
    fn the_clarinet_has_odd_partials_and_a_mute_thins_brass() {
        let energy = |x: &[f32], f: f32| {
            let (mut re, mut im) = (0f32, 0f32);
            for (i, v) in x[(0.3 * SR) as usize..(0.8 * SR) as usize].iter().enumerate() {
                let w = 2.0 * PI * f * i as f32 / SR;
                re += v * w.cos();
                im += v * w.sin();
            }
            re.hypot(im)
        };
        let f0 = midi_to_hz(55.0);
        let x = render_wind(&note(55.0, 0.8), 1.0, SR, &clarinet());
        let (h2, h3) = (energy(&x, 2.0 * f0), energy(&x, 3.0 * f0));
        assert!(h3 > 2.0 * h2, "3rd {h3} vs 2nd {h2}");
        let open = render_wind(&note(60.0, 0.8), 1.0, SR, &brass());
        let muted = render_wind(&note(60.0, 0.8), 1.0, SR, &WindParams { daempfer: 1.0, ..brass() });
        assert!(energy(&muted, midi_to_hz(60.0)) < 0.5 * energy(&open, midi_to_hz(60.0)), "the mute takes the fundamental");
    }

    #[test]
    #[ignore]
    fn calibrate() {
        for (name, p, notes) in [
            ("brass", brass(), [36.0, 43.0, 48.0, 55.0, 60.0, 67.0, 72.0, 79.0].as_slice()),
            ("clarinet", clarinet(), [50.0, 55.0, 60.0, 67.0, 72.0, 79.0].as_slice()),
            ("conical", sax(), [43.0, 50.0, 55.0, 60.0, 67.0, 72.0, 79.0].as_slice()),
            ("flute", flute(), [60.0, 67.0, 72.0, 79.0, 84.0, 86.0, 88.0, 91.0, 93.0, 96.0].as_slice()),
        ] {
            for &m in notes {
                for vel in [0.4f32, 0.9] {
                    let x = render_wind(&note(m, vel), 1.0, SR, &p);
                    let peak = x.iter().fold(0f32, |a, v| a.max(v.abs()));
                    let hz = pitch_of(&x).unwrap_or(0.0);
                    let cents = if hz > 0.0 { 1200.0 * (hz / midi_to_hz(m)).log2() } else { f32::NAN };
                    eprintln!("CAL {name:9} {m:3} v{vel}: peak {peak:.3} pitch {hz:7.1} ({cents:+6.0} c) centroid {:6.0}", centroid(&x));
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn scan_reeds() {
        for (name, p, lo, hi) in [("clarinet", clarinet(), 50, 91), ("conical", sax(), 34, 93), ("brass", brass(), 34, 84), ("flute", flute(), 60, 86)] {
            let mut bad = Vec::new();
            for m in lo..=hi {
                for vel in [0.3f32, 0.7, 1.0] {
                    let x = render_wind(&note(m as f32, vel), 1.0, SR, &p);
                    let hz = pitch_of(&x).unwrap_or(0.0);
                    let cents = if hz > 0.0 { 1200.0 * (hz / midi_to_hz(m as f32)).log2() } else { 9999.0 };
                    if cents.abs() > 30.0 && !(m > 83 && (cents + 1200.0).abs() < 30.0) { bad.push(format!("{m}@{vel}:{cents:+.0}")); }
                }
            }
            eprintln!("SCAN {name}: {} bad: {}", bad.len(), bad.join(" "));
        }
    }

    #[test]
    #[ignore]
    fn wobble() {
        let long = |m: f32| vec![NoteSpec::new(0.0, 2.5, m, 0.8)];
        for (name, base) in [("brass", brass()), ("clarinet", clarinet()), ("conical", sax()), ("flute", flute())] {
            for vib in [0.0f32, 0.25] {
                let p = WindParams { vibrato: vib, ..base };
                let m = if name == "flute" { 72.0 } else { 60.0 };
                let x = render_wind(&long(m), 2.5, SR, &p);
                let frames = detect_pitch(&x[(0.5 * SR) as usize..(2.3 * SR) as usize], SR, &YinConfig::default());
                let c: Vec<f32> = frames.iter().filter_map(|f| f.freq).map(|hz| 1200.0 * (hz / midi_to_hz(m)).log2()).collect();
                let (lo, hi) = c.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
                let rms: Vec<f32> = frames.iter().map(|f| f.rms).collect();
                let (rlo, rhi) = rms.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
                eprintln!("WOB {name:9} vib {vib}: pitch {lo:+6.1} … {hi:+6.1} cents, level {rlo:.3} … {rhi:.3}");
            }
        }
    }
}