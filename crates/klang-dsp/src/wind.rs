//! Wind instruments: brass (trumpet, flugelhorn, trombone, horn, tuba) and
//! woodwinds (flute, clarinet, oboe, saxophone, bassoon).
//!
//! Subtractive, with what makes a sound blown rather than struck:
//! * a band-limited oscillator between sawtooth (conical bore: all partials)
//!   and square (cylindrical bore, the clarinet: odd partials),
//! * a low-pass that opens with loudness – brass gets brighter and brassier
//!   the harder it is blown (with a little saturation, the "blare"),
//! * the attack: brass lips start slightly flat and settle on the note,
//!   woodwinds speak with a puff of air (chiff),
//! * breath noise, a body resonance (formant: small and bright ↔ large and
//!   dark), a mute for brass, a vibrato that sets in after the attack.
//!
//! [`WindVoice`] is one note; the live mixer and [`render_wind`] use it alike,
//! so playback and export sound the same sample for sample.

use crate::bass::{poly_blep, Svf};
use crate::notes::midi_to_hz;
use crate::synth::{Biquad, NoteSpec, Rng};
use std::f32::consts::PI;

/// Sound of a wind instrument; all values 0…1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindParams {
    /// Brass (buzzing lips, brighter when louder) – otherwise woodwind (reed or air jet).
    pub brass: bool,
    /// dark ↔ bright: how many partials sound when played softly
    pub helligkeit: f32,
    /// round ↔ blaring: how much brighter (and edgier) it gets when played loud
    pub schmettern: f32,
    /// full ↔ hollow: share of the odd partials (square wave – clarinet)
    pub hohl: f32,
    /// clean ↔ airy: breath noise in the sound
    pub luft: f32,
    /// soft ↔ crisp: how fast the note speaks (and the lips' scoop, the air's chiff)
    pub ansatz: f32,
    /// none ↔ wide: vibrato that sets in after the attack
    pub vibrato: f32,
    /// small ↔ large: body resonance and response (trumpet ↔ tuba, flute ↔ bassoon)
    pub koerper: f32,
    /// open ↔ muted (brass): a mute in the bell – thin, nasal
    pub daempfer: f32,
}

impl Default for WindParams {
    fn default() -> Self {
        Self { brass: true, helligkeit: 0.45, schmettern: 0.55, hohl: 0.1, luft: 0.12, ansatz: 0.55, vibrato: 0.2, koerper: 0.25, daempfer: 0.0 }
    }
}

/// Longest time a note sounds after its end (seconds).
pub const RELEASE_MAX: f32 = 0.2;

/// One blown note.
pub struct WindVoice {
    note: NoteSpec,
    modulated: bool,
    freq: f32,
    sr: f32,
    held: f32,
    len: usize,
    attack: f32,
    /// after the attack the level rises by this much for a moment (brass "bloom")
    bloom: f32,
    release: f32,
    /// lips: start this many semitones flat and settle within `scoop_t`
    scoop: f32,
    scoop_t: f32,
    vib_depth: f32,
    vib_phase: f32,
    hohl: f32,
    /// cutoff: partials when soft (× fundamental) and how many octaves it opens when loud
    base_ratio: f32,
    blare: f32,
    /// highest cutoff (Hz): large instruments stay dark even when loud
    max_cut: f32,
    drive: f32,
    /// brass: share of the signal taken through a high-pass at the fundamental (a weaker fundamental)
    thin: f32,
    brass: bool,
    breath: f32,
    chiff: f32,
    formant_amt: f32,
    mute: f32,
    velocity: f32,
    phase: f32,
    f1: Svf,
    f2: Svf,
    g: f32,
    k: f32,
    formant: Biquad,
    fundamental_hp: Biquad,
    mute_bp: Biquad,
    mute_hp: Biquad,
    breath_bp: Biquad,
    rng: Rng,
}

impl WindVoice {
    /// Starts note `n` (seed: its noise and vibrato phase).
    pub fn start(n: &NoteSpec, sr: f32, p: &WindParams, seed: u32) -> WindVoice {
        let c = |v: f32| v.clamp(0.0, 1.0);
        let (ansatz, koerper) = (c(p.ansatz), c(p.koerper));
        let held = n.dur_secs.max(0.03);
        let release = if p.brass { 0.06 + 0.13 * koerper } else { 0.05 + 0.1 * koerper };
        let attack = if p.brass { 0.02 + 0.07 * (1.0 - ansatz) + 0.05 * koerper } else { 0.018 + 0.08 * (1.0 - ansatz) + 0.03 * koerper };
        let freq = midi_to_hz(n.midi);
        let mut rng = Rng(seed.wrapping_mul(2_654_435_761) | 1);
        let vib_phase = rng.next().abs() * 2.0 * PI;
        // body resonance: bright and high for small instruments, low for large ones
        let formant_hz = if p.brass { 1400.0 - 1050.0 * koerper } else { 1500.0 - 1000.0 * koerper };
        let formant_hz = formant_hz.min(sr * 0.4);
        let brightness = n.brightness.clamp(-1.0, 1.0);
        WindVoice {
            note: *n,
            modulated: n.modulated(),
            freq,
            sr,
            held,
            len: ((held + release) * sr) as usize,
            attack,
            bloom: if p.brass { 0.08 * ansatz } else { 0.03 * ansatz },
            release,
            scoop: if p.brass { 0.12 + 0.45 * (1.0 - ansatz) } else { 0.0 },
            scoop_t: 0.025 + 0.05 * (1.0 - ansatz) + 0.03 * koerper,
            vib_depth: 0.32 * c(p.vibrato),
            vib_phase,
            hohl: c(p.hohl),
            base_ratio: if p.brass { 1.1 + 4.0 * c(p.helligkeit).powf(1.3) } else { 1.4 + 7.0 * c(p.helligkeit).powf(1.3) } * 2f32.powf(1.2 * brightness),
            blare: if p.brass { 0.8 + 2.8 * c(p.schmettern) } else { 0.25 + 0.8 * c(p.schmettern) },
            max_cut: 1200.0 + 7000.0 * (1.0 - koerper).powi(2),
            drive: if p.brass { 1.6 * c(p.schmettern) } else { 0.4 * c(p.schmettern) },
            thin: if p.brass { 0.15 + 0.6 * (1.0 - koerper) } else { 0.0 },
            brass: p.brass,
            breath: 0.12 * c(p.luft),
            chiff: if p.brass { 0.03 * ansatz } else { 0.07 * ansatz * (0.4 + c(p.luft)) },
            formant_amt: if p.brass { 1.2 } else { 0.7 },
            mute: if p.brass { c(p.daempfer) } else { 0.0 },
            velocity: n.velocity.clamp(0.0, 1.0),
            phase: rng.next().abs(),
            f1: Svf::default(),
            f2: Svf::default(),
            g: 0.0,
            k: 1.1,
            formant: Biquad::bandpass(formant_hz, 1.1, sr),
            fundamental_hp: Biquad::highpass((freq * 1.3).min(sr * 0.4), 0.7, sr),
            mute_bp: Biquad::bandpass(1700.0f32.min(sr * 0.4), 2.2, sr),
            mute_hp: Biquad::highpass(500.0, 0.7, sr),
            breath_bp: Biquad::bandpass((2200.0 + 1.5 * freq).min(sr * 0.4), 0.9, sr),
            rng,
        }
    }

    /// Samples until the note has died away.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Envelope at `t` seconds: attack (raised cosine), a short bloom, release after the end.
    fn level(&self, t: f32) -> f32 {
        let rise = if t < self.attack { 0.5 - 0.5 * (PI * t / self.attack).cos() } else { 1.0 + self.bloom * (-(t - self.attack) / 0.09).exp() };
        let fall = if t > self.held { (-(t - self.held) * 6.9 / self.release).exp() } else { 1.0 };
        rise * fall
    }

    /// Sample `i` of the note (from its start).
    #[inline]
    pub fn sample(&mut self, i: usize) -> f32 {
        let sr = self.sr;
        let t = i as f32 / sr;
        let mut semis = if self.modulated { self.note.pitch_offset(t) } else { 0.0 };
        if t < self.scoop_t {
            let r = 1.0 - t / self.scoop_t;
            semis -= self.scoop * r * r;
        }
        if self.vib_depth > 0.0 && t > 0.18 {
            let ramp = ((t - 0.18) / 0.35).min(1.0);
            semis += self.vib_depth * ramp * (2.0 * PI * 5.3 * t + self.vib_phase).sin();
        }
        let f = if semis != 0.0 { self.freq * 2f32.powf(semis / 12.0) } else { self.freq };
        let dt = (f / sr).min(0.45);
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let ph = self.phase;
        let saw = 2.0 * ph - 1.0 - poly_blep(ph, dt);
        let square = (if ph < 0.5 { 1.0 } else { -1.0 }) + poly_blep(ph, dt) - poly_blep((ph + 0.5) % 1.0, dt);
        let osc = (1.0 - self.hohl) * saw + self.hohl * square * 0.8;

        let level = self.level(t);
        let blown = self.velocity * level.min(1.0);
        if i % 16 == 0 {
            // louder = more partials (brass: much more)
            let cut = (f * self.base_ratio * 2f32.powf(self.blare * blown * blown.sqrt())).min(self.max_cut).clamp(f * 1.05, sr * 0.45);
            self.g = (PI * cut / sr).tan();
        }
        let mut y = self.f2.lowpass(self.f1.lowpass(osc, self.g, self.k), self.g, 1.414);
        if self.brass || self.drive > 0.0 {
            let d = 1.0 + self.drive * blown;
            y = (y * d).tanh() / d.tanh();
        }
        if self.thin > 0.0 {
            y = (1.0 - self.thin) * y + self.thin * self.fundamental_hp.process(y);
        }
        // brass: the bell rings out more the harder it is blown
        let amt = if self.brass { self.formant_amt * (0.35 + 0.65 * blown) } else { self.formant_amt };
        y += amt * self.formant.process(y);
        if self.mute > 0.0 {
            let m = self.mute_bp.process(self.mute_hp.process(y)) * 2.4;
            y = y * (1.0 - self.mute) + m * self.mute;
        }
        let noise = self.breath_bp.process(self.rng.next());
        let air = noise * (self.breath * blown + self.chiff * (-t / 0.03).exp());
        (y * 0.42 * level + air) * self.velocity
    }
}

/// Renders wind notes (each note a voice; polyphonic – a section plays chords too).
pub fn render_wind(notes: &[NoteSpec], total_secs: f32, sr: f32, p: &WindParams) -> Vec<f32> {
    let mut out = vec![0f32; ((total_secs.max(0.0) + RELEASE_MAX + 0.05) * sr) as usize];
    for (k, n) in notes.iter().enumerate() {
        let start = (n.start_secs.max(0.0) * sr) as usize;
        if start >= out.len() {
            continue;
        }
        let mut v = WindVoice::start(n, sr, p, k as u32 * 7919 + 31);
        let len = v.len().min(out.len() - start);
        for (i, o) in out[start..start + len].iter_mut().enumerate() {
            *o += v.sample(i);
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

    fn centroid(x: &[f32]) -> f32 {
        analyze_sound(&x[(0.3 * SR) as usize..(0.8 * SR) as usize], SR).centroid_hz
    }

    #[test]
    fn a_trumpet_note_sounds_at_its_pitch_and_dies_away() {
        let p = WindParams::default();
        let x = render_wind(&note(64.0, 0.8), 1.0, SR, &p);
        let mid = &x[(0.4 * SR) as usize..(0.6 * SR) as usize];
        let mut est: Vec<f32> = detect_pitch(mid, SR, &YinConfig::default()).iter().filter_map(|p| p.freq).collect();
        est.sort_by(f32::total_cmp);
        let hz = est[est.len() / 2];
        assert!((hz - midi_to_hz(64.0)).abs() < 3.0, "{hz}");
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.5));
        let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.1, "{peak}");
        // silent after the release
        let tail = &x[((1.0 + RELEASE_MAX) * SR) as usize..];
        assert!(tail.iter().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn brass_gets_brighter_when_played_louder_woodwinds_less() {
        let brass = WindParams::default();
        let soft = centroid(&render_wind(&note(60.0, 0.3), 1.0, SR, &brass));
        let loud = centroid(&render_wind(&note(60.0, 1.0), 1.0, SR, &brass));
        assert!(loud > soft * 1.4, "brass {soft} → {loud}");
        let wood = WindParams { brass: false, schmettern: 0.3, ..Default::default() };
        let ws = centroid(&render_wind(&note(60.0, 0.3), 1.0, SR, &wood));
        let wl = centroid(&render_wind(&note(60.0, 1.0), 1.0, SR, &wood));
        assert!(wl / ws < loud / soft, "woodwind {ws} → {wl}");
    }

    #[test]
    fn hollow_means_odd_partials_and_a_mute_thins_the_sound() {
        // clarinet-like: the second partial is weak against the third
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
        let clarinet = WindParams { brass: false, hohl: 1.0, helligkeit: 0.6, luft: 0.0, vibrato: 0.0, ..Default::default() };
        let x = render_wind(&note(55.0, 0.8), 1.0, SR, &clarinet);
        assert!(energy(&x, 3.0 * f0) > 2.0 * energy(&x, 2.0 * f0), "{} vs {}", energy(&x, 3.0 * f0), energy(&x, 2.0 * f0));
        let open = WindParams { vibrato: 0.0, ..Default::default() };
        let muted = WindParams { daempfer: 1.0, ..open };
        let (o, m) = (render_wind(&note(60.0, 0.8), 1.0, SR, &open), render_wind(&note(60.0, 0.8), 1.0, SR, &muted));
        assert!(energy(&m, midi_to_hz(60.0)) < 0.5 * energy(&o, midi_to_hz(60.0)), "the mute takes the fundamental");
    }
}
