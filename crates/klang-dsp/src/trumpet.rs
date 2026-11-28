//! A trumpet from the analysis of real ones (after Risset): a sum of partials whose
//! amplitudes follow how loud the note is at that moment. Played softly, the fundamental and
//! the first few partials; the louder, the more of the high ones – so in the attack they come
//! in one after another, the low ones first, and they leave first the other way round at the
//! end. What a real bell radiates best (a broad peak near 1.2 kHz) shapes the partials at full
//! loudness. A small pitch transient as the lips settle, a little jitter, a puff of breath at
//! the start.
//!
//! No allocation: the partials are a fixed array, the voice is plain data.

use crate::notes::midi_to_hz;
use crate::synth::{Biquad, NoteSpec, Rng};
use std::f32::consts::PI;

/// Most partials a note has (fewer up high: none above 0.45 × the sample rate).
const PARTIALS: usize = 40;

/// The trumpet's sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrumpetParams {
    /// Where the bell radiates best (Hz).
    pub peak_hz: f32,
    /// Rise toward the peak from below (dB per octave).
    pub rise_db: f32,
    /// Fall above the peak at full loudness (dB per octave).
    pub fall_db: f32,
    /// How much more the high partials depend on loudness than the low ones (0 = not at all).
    pub brass: f32,
    /// Rise time of the attack (seconds).
    pub attack: f32,
    /// How flat the note starts before the lips settle (cents).
    pub settle_cents: f32,
}

impl Default for TrumpetParams {
    fn default() -> Self {
        Self { peak_hz: 1200.0, rise_db: 3.0, fall_db: 9.0, brass: 0.5, attack: 0.03, settle_cents: 30.0 }
    }
}

/// Longest time a note sounds after its end (seconds).
pub const RELEASE: f32 = 0.2;

/// One trumpet note.
pub struct TrumpetVoice {
    note: NoteSpec,
    sr: f32,
    f0: f32,
    held: f32,
    len: usize,
    attack: f32,
    settle: f32,
    /// loudness of the note (0…1) – what the envelope scales
    dynamic: f32,
    n: usize,
    phase: f32,
    weight: [f32; PARTIALS],
    expo: [f32; PARTIALS],
    amp: [f32; PARTIALS],
    target: [f32; PARTIALS],
    norm: f32,
    jitter: f32,
    jitter_to: f32,
    rng: Rng,
    breath: Biquad,
}

impl TrumpetVoice {
    pub fn start(n: &NoteSpec, sr: f32, p: &TrumpetParams, seed: u32) -> TrumpetVoice {
        let f0 = midi_to_hz(n.midi).clamp(30.0, sr * 0.2);
        let held = n.dur_secs.max(0.03);
        let count = ((0.45 * sr / f0) as usize).clamp(1, PARTIALS);
        let mut weight = [0.0f32; PARTIALS];
        let mut expo = [1.0f32; PARTIALS];
        let mut sum = 0.0f32;
        for k in 0..count {
            let f = f0 * (k + 1) as f32;
            let oct = (f / p.peak_hz).log2();
            let mut db = if oct < 0.0 { p.rise_db * oct } else { -p.fall_db * oct };
            // the very top: the bell and the air take it
            if f > 8000.0 {
                db -= 12.0 * (f / 8000.0).log2();
            }
            weight[k] = 10f32.powf(db / 20.0);
            expo[k] = 1.0 + p.brass * k as f32;
            sum += weight[k] * weight[k];
        }
        let velocity = n.velocity.clamp(0.0, 1.0);
        TrumpetVoice {
            note: *n,
            sr,
            f0,
            held,
            len: ((held + RELEASE) * sr) as usize,
            attack: p.attack.max(0.005) * (1.3 - 0.5 * velocity),
            settle: p.settle_cents * (1.2 - 0.6 * velocity),
            dynamic: 0.3 + 0.7 * velocity,
            n: count,
            phase: 0.0,
            weight,
            expo,
            amp: [0.0; PARTIALS],
            target: [0.0; PARTIALS],
            norm: 0.3 / sum.sqrt().max(1e-6),
            jitter: 0.0,
            jitter_to: 0.0,
            rng: Rng(seed.wrapping_mul(2_654_435_761) | 1),
            breath: Biquad::bandpass((2.4 * f0).clamp(1500.0, sr * 0.4), 0.9, sr),
        }
    }

    /// Samples until the note has died away.
    pub fn len(&self) -> usize {
        self.len
    }

    /// How loud the note is at `t` (0…1): a quick rise with a little overshoot, held, a fast release.
    fn envelope(&self, t: f32) -> f32 {
        let a = self.attack;
        let rise = 1.0 - (-3.0 * t / a).exp();
        let over = 0.08 * (t / (1.5 * a)) * (1.0 - t / (1.5 * a)).exp();
        let e = rise + over;
        if t > self.held { e * (-(t - self.held) / 0.035).exp() } else { e }
    }

    pub fn sample(&mut self, i: usize) -> f32 {
        let sr = self.sr;
        let t = i as f32 / sr;
        let level = self.dynamic * self.envelope(t);
        if i % 32 == 0 {
            // the louder, the higher the partials reach
            for k in 0..self.n {
                self.target[k] = self.weight[k] * level.max(0.0).powf(self.expo[k]);
            }
            // a little jitter in the pitch (as with every real lip)
            self.jitter_to = 4.0 * self.rng.next();
        }
        self.jitter += (self.jitter_to - self.jitter) * 0.002;
        let mut cents = -self.settle * (-t / 0.02).exp() + self.jitter;
        if self.note.modulated() {
            cents += 100.0 * self.note.pitch_offset(t);
        }
        let f = self.f0 * 2f32.powf(cents / 1200.0);
        self.phase += f / sr;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        // all partials from one phase: sin(kθ) by repeated rotation
        let w = 2.0 * PI * self.phase;
        let (s1, c1) = w.sin_cos();
        let (mut s, mut c) = (s1, c1);
        let mut y = 0.0f32;
        for k in 0..self.n {
            self.amp[k] += (self.target[k] - self.amp[k]) * 0.04;
            y += self.amp[k] * s;
            let s2 = s * c1 + c * s1;
            c = c * c1 - s * s1;
            s = s2;
        }
        // breath: a puff when the note speaks, a trace while it is held
        let noise = self.rng.next();
        // the puff swells in over a few milliseconds – a noise burst switched on is a click
        let puff = 0.035 * (1.0 - (-t / 0.002).exp()) * (-t / 0.025).exp() * self.dynamic + 0.006 * level;
        let air = self.breath.process(noise) * puff;
        let mut out = y * self.norm + air;
        let left = self.len.saturating_sub(i) as f32 / (0.005 * sr);
        if left < 1.0 {
            out *= left;
        }
        if out.is_finite() { out } else { 0.0 }
    }
}

/// Renders trumpet notes (each note a voice).
pub fn render(notes: &[NoteSpec], total_secs: f32, sr: f32, p: &TrumpetParams) -> Vec<f32> {
    let mut out = vec![0f32; ((total_secs.max(0.0) + RELEASE + 0.05) * sr) as usize];
    for (k, n) in notes.iter().enumerate() {
        let start = (n.start_secs.max(0.0) * sr) as usize;
        if start >= out.len() {
            continue;
        }
        let mut v = TrumpetVoice::start(n, sr, p, k as u32 * 7919 + 31);
        let len = v.len().min(out.len() - start);
        for i in 0..len {
            out[start + i] += v.sample(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn centroid(x: &[f32], f0: f32) -> (f32, Vec<f32>) {
        let amp = |f: f32| {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            let n = x.len() as f32;
            for (i, v) in x.iter().enumerate() {
                let w = 0.5 - 0.5 * (2.0 * PI * i as f32 / n).cos();
                let ph = 2.0 * PI * f * i as f32 / SR;
                re += w * v * ph.cos();
                im += w * v * ph.sin();
            }
            (re * re + im * im).sqrt()
        };
        let a: Vec<f32> = (1..=20).map(|k| amp(k as f32 * f0)).collect();
        let c = a.iter().enumerate().map(|(k, v)| (k + 1) as f32 * f0 * v * v).sum::<f32>() / a.iter().map(|v| v * v).sum::<f32>();
        (c, a.iter().map(|v| 20.0 * (v / a[0]).log10()).collect())
    }

    #[test]
    fn louder_is_brighter_and_the_pitch_is_right() {
        let p = TrumpetParams::default();
        let mut last = 0.0;
        for vel in [0.3, 0.6, 0.95] {
            let x = render(&[NoteSpec::new(0.0, 0.8, 60.0, vel)], 0.8, SR, &p);
            let (c, _) = centroid(&x[(0.3 * SR) as usize..(0.7 * SR) as usize], midi_to_hz(60.0));
            assert!(c > last * 1.15, "velocity {vel}: centroid {c} after {last}");
            last = c;
        }
        // in the attack the low partials come first
        let x = render(&[NoteSpec::new(0.0, 0.8, 60.0, 0.8)], 0.8, SR, &p);
        let (early, _) = centroid(&x[(0.004 * SR) as usize..(0.024 * SR) as usize], midi_to_hz(60.0));
        let (held, _) = centroid(&x[(0.3 * SR) as usize..(0.7 * SR) as usize], midi_to_hz(60.0));
        assert!(early < held * 0.85, "attack {early} Hz, held {held} Hz");
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.0));
    }

    /// Partials and centroid at three dynamics (cargo test -p klang-dsp trumpet_spectra -- --ignored --nocapture).
    #[test]
    #[ignore]
    fn trumpet_spectra() {
        let p = TrumpetParams::default();
        for midi in [55.0, 60.0, 67.0, 72.0, 79.0] {
            for vel in [0.3, 0.6, 0.95] {
                let x = render(&[NoteSpec::new(0.0, 0.8, midi, vel)], 0.8, SR, &p);
                let (c, db) = centroid(&x[(0.3 * SR) as usize..(0.7 * SR) as usize], midi_to_hz(midi));
                let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                eprintln!("TRP {midi:.0} v{vel}: c {c:.0} pk {peak:.2} [{}]", db.iter().skip(1).take(11).map(|d| format!("{d:.0}")).collect::<Vec<_>>().join(" "));
            }
        }
    }
}
