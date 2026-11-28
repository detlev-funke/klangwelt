//! Measuring bench for the trumpet: the same analysis for recordings of real trumpets and
//! for the model – partials and the noise between them, loudness, the attack partial by
//! partial, the pitch as it settles, how steady a held note is.
//!
//! The recordings are not part of the repository. `trumpet_reference` reads the chromatic
//! scales of the University of Iowa Musical Instrument Samples (B♭ trumpet, non-vibrato,
//! pp/mf/ff; free to use without restrictions) from the folder named by `KLANG_REF_DIR`:
//! `Trumpet.novib.<pp|mf|ff>.<E3B3|C4B4|C5B5|C6D6|C6Eb6>.aiff`.

use crate::fft::{hann, Complex, Fft};
use crate::notes::midi_to_hz;
use crate::pitch::{detect_pitch, YinConfig};
use crate::synth::NoteSpec;
use crate::trumpet::{render, TrumpetParams};
use std::f32::consts::PI;

/// A mono AIFF (16 or 24 bit): samples and rate.
fn read_aiff(path: &std::path::Path) -> Option<(Vec<f32>, f32)> {
    let b = std::fs::read(path).ok()?;
    if b.len() < 12 || &b[0..4] != b"FORM" || &b[8..12] != b"AIFF" {
        return None;
    }
    let be16 = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]) as usize;
    let be32 = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
    let (mut channels, mut bits, mut sr, mut data) = (1usize, 16usize, 44_100.0f32, None);
    let mut at = 12;
    while at + 8 <= b.len() {
        let (id, size, body) = (&b[at..at + 4], be32(at + 4), at + 8);
        if id == b"COMM" {
            channels = be16(body).max(1);
            bits = be16(body + 6);
            let exp = be16(body + 8) as i32 - 16383;
            let mant = u64::from_be_bytes(b[body + 10..body + 18].try_into().ok()?);
            sr = (mant as f64 * 2f64.powi(exp - 63)) as f32;
        } else if id == b"SSND" {
            data = Some((body + 8 + be32(body), (body + size).min(b.len())));
        }
        at = body + size + (size & 1);
    }
    let (from, to) = data?;
    let bytes = bits / 8;
    let x = b[from..to]
        .chunks_exact(channels * bytes)
        .map(|f| match bytes {
            2 => i16::from_be_bytes([f[0], f[1]]) as f32 / 32_768.0,
            3 => (i32::from_be_bytes([f[0], f[1], f[2], 0]) >> 8) as f32 / 8_388_608.0,
            _ => 0.0,
        })
        .collect();
    Some((x, sr))
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The notes of a recording: every stretch that is louder than 26 dB below the loudest
/// 10 ms and lasts a quarter of a second (ends where it falls 36 dB below).
fn notes_in(x: &[f32], sr: f32) -> Vec<(usize, usize)> {
    let frame = (0.01 * sr) as usize;
    let level: Vec<f32> = x.chunks(frame).map(rms).collect();
    let top = level.iter().fold(0.0f32, |m, v| m.max(*v));
    let (on, off) = (top * 10f32.powf(-26.0 / 20.0), top * 10f32.powf(-36.0 / 20.0));
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (i, &l) in level.iter().enumerate() {
        match start {
            None if l > on => start = Some(i),
            Some(s) if l < off => {
                if i - s >= 25 {
                    out.push((s * frame, i * frame));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// What is measured on one note.
struct Measure {
    f0: f32,
    /// loudness of the held part (dB)
    level: f32,
    /// partials and the noise halfway between them (dB below the strongest partial; the same band width)
    partials: Vec<f32>,
    noise: Vec<f32>,
    /// centroid after Horner & Beauchamp: f0 · (Σ k·a / Σ a − 1)
    centroid: f32,
    /// loudness around the moment it reaches half the held one (dB below held), at [`ENV_MS`]
    envelope: Vec<f32>,
    /// partials 1, 2, 4, 8: milliseconds from that moment to half and to 90 % of their held level
    rises: Vec<(f32, f32)>,
    /// cents off the held pitch at [`PITCH_MS`]
    pitch: Vec<f32>,
    /// while held: how much the pitch (cents) and the loudness (dB) wander
    jitter: f32,
    shimmer: f32,
    /// milliseconds the end takes from −3 dB to −20 dB and to −40 dB
    release: (f32, f32),
}

const ENV_MS: [f32; 13] = [-30.0, -20.0, -10.0, -5.0, 0.0, 5.0, 10.0, 20.0, 30.0, 50.0, 80.0, 120.0, 200.0];
const PITCH_MS: [f32; 9] = [5.0, 15.0, 25.0, 40.0, 60.0, 80.0, 110.0, 150.0, 250.0];

/// Amplitude of `hz` in `x` around sample `at` (Hann window of `win` samples).
fn level_at(x: &[f32], sr: f32, hz: f32, at: usize, win: usize) -> (f32, f32) {
    let a = at.saturating_sub(win / 2).min(x.len().saturating_sub(win));
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for i in 0..win.min(x.len() - a) {
        let w = 0.5 - 0.5 * (2.0 * PI * i as f32 / win as f32).cos();
        let ph = 2.0 * std::f64::consts::PI * hz as f64 * (a + i) as f64 / sr as f64;
        re += (w * x[a + i]) as f64 * ph.cos();
        im -= (w * x[a + i]) as f64 * ph.sin();
    }
    ((4.0 * (re * re + im * im).sqrt() / win as f64) as f32, im.atan2(re) as f32)
}

/// Measures the note between samples `a` and `e` of `x` (nominal pitch `midi`).
fn measure(x: &[f32], sr: f32, a: usize, e: usize, midi: f32) -> Option<Measure> {
    let len = e - a;
    let (s0, s1) = (a + (0.35 * len as f32) as usize, a + (0.8 * len as f32) as usize);
    // the pitch of the held part
    let nominal = midi_to_hz(midi);
    let cfg = YinConfig { min_freq: nominal * 0.9, max_freq: nominal * 1.1, ..YinConfig::default() };
    let mut est: Vec<f32> = detect_pitch(&x[s0..s1], sr, &cfg).iter().filter_map(|p| p.freq).collect();
    if est.len() < 3 {
        return None;
    }
    est.sort_by(f32::total_cmp);
    let mut f0 = est[est.len() / 2];
    // refined by the phase of the fundamental
    let win = (0.04 * sr) as usize;
    let hop = (0.01 * sr) as usize;
    for _ in 0..2 {
        let mut total = 0.0f64;
        let mut n = 0;
        let mut at = s0 + win;
        let mut last = level_at(x, sr, f0, at, win).1;
        while at + hop + win < s1 {
            at += hop;
            let ph = level_at(x, sr, f0, at, win).1;
            let mut d = (ph - last) as f64;
            while d > std::f64::consts::PI {
                d -= 2.0 * std::f64::consts::PI;
            }
            while d < -std::f64::consts::PI {
                d += 2.0 * std::f64::consts::PI;
            }
            total += d;
            n += 1;
            last = ph;
        }
        if n > 0 {
            f0 += (total / n as f64 / (2.0 * std::f64::consts::PI) / (hop as f64 / sr as f64)) as f32;
        }
    }
    let held = rms(&x[s0..s1]);

    // partials and the noise between them: averaged power spectrum, 11 bins around each place
    let n = 8192;
    let fft = Fft::new(n);
    let window = hann(n);
    let mut power = vec![0.0f64; n / 2];
    let mut frames = 0;
    let mut at = s0;
    while at + n <= s1.max(s0 + n).min(x.len()) {
        let mut buf: Vec<Complex> = (0..n).map(|i| Complex::new(x[at + i] * window[i], 0.0)).collect();
        fft.forward(&mut buf);
        for (p, c) in power.iter_mut().zip(&buf) {
            *p += c.norm_sqr() as f64;
        }
        frames += 1;
        at += n / 2;
    }
    if frames == 0 {
        return None;
    }
    let band = |hz: f32| -> f32 {
        let c = (hz * n as f32 / sr).round() as usize;
        if c + 6 >= n / 2 || c < 6 {
            return 0.0;
        }
        (power[c - 5..=c + 5].iter().sum::<f64>() / frames as f64).sqrt() as f32
    };
    let count = ((16_000.0f32.min(0.45 * sr) / f0) as usize).min(40);
    let raw: Vec<f32> = (1..=count).map(|k| band(k as f32 * f0)).collect();
    let between: Vec<f32> = (1..=count).map(|k| band((k as f32 + 0.5) * f0)).collect();
    let top = raw.iter().fold(0.0f32, |m, v| m.max(*v)).max(1e-12);
    let centroid = f0 * (raw.iter().enumerate().map(|(k, v)| (k + 1) as f32 * v).sum::<f32>() / raw.iter().sum::<f32>() - 1.0);

    // the attack: where the loudness (over two periods) reaches half the held one
    let two = ((2.0 * sr / f0) as usize).max(32);
    let from = a.saturating_sub((0.12 * sr) as usize);
    let mut half = a;
    let mut i = from;
    while i + two < s0 {
        if rms(&x[i..i + two]) >= 0.5 * held {
            half = i + two / 2;
            break;
        }
        i += (0.0005 * sr) as usize;
    }
    let ms = |t: f32| (half as f32 + 0.001 * t * sr) as usize;
    let envelope = ENV_MS.iter().map(|&t| { let c = ms(t).max(two); db(rms(&x[(c - two / 2).min(x.len() - two)..(c + two / 2).min(x.len())]) / held) }).collect();
    let short = ((3.0 * sr / f0) as usize).max((0.008 * sr) as usize);
    let rises = [1usize, 2, 4, 8]
        .iter()
        .filter(|&&k| k as f32 * f0 < 0.4 * sr)
        .map(|&k| {
            let full = level_at(x, sr, k as f32 * f0, (s0 + s1) / 2, (0.1 * sr) as usize).0.max(1e-9);
            let (mut t50, mut t90) = (f32::NAN, f32::NAN);
            let mut t = -40.0f32;
            while t < 250.0 {
                let l = level_at(x, sr, k as f32 * f0, ms(t), short).0 / full;
                if t50.is_nan() && l > 0.5 {
                    t50 = t;
                }
                if t90.is_nan() && l > 0.9 {
                    t90 = t;
                }
                t += 1.0;
            }
            (t50, t90)
        })
        .collect();
    // the pitch as it settles: the fundamental's phase 5 ms apart
    let pw = ((4.0 * sr / f0) as usize).max((0.012 * sr) as usize);
    let step = (0.005 * sr) as usize;
    let pitch = PITCH_MS
        .iter()
        .map(|&t| {
            let c = ms(t);
            let (p0, p1) = (level_at(x, sr, f0, c.saturating_sub(step / 2), pw).1, level_at(x, sr, f0, c + step / 2, pw).1);
            let mut d = p1 - p0;
            while d > PI {
                d -= 2.0 * PI;
            }
            while d < -PI {
                d += 2.0 * PI;
            }
            let hz = d / (2.0 * PI) / (step as f32 / sr);
            1200.0 * ((f0 + hz) / f0).log2()
        })
        .collect();
    // how steady it is held
    let (mut cents, mut levels) = (Vec::new(), Vec::new());
    let mut at = s0 + win;
    let mut last = level_at(x, sr, f0, at, win).1;
    while at + hop + win < s1 {
        at += hop;
        let (l, ph) = level_at(x, sr, f0, at, win);
        let mut d = ph - last;
        while d > PI {
            d -= 2.0 * PI;
        }
        while d < -PI {
            d += 2.0 * PI;
        }
        cents.push(1200.0 * ((f0 + d / (2.0 * PI) / (hop as f32 / sr)) / f0).log2());
        levels.push(db(l));
        last = ph;
    }
    let spread = |v: &[f32]| {
        let m = v.iter().sum::<f32>() / v.len().max(1) as f32;
        (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len().max(1) as f32).sqrt()
    };
    // the end
    let mut release = (f32::NAN, f32::NAN);
    let mut t3 = None;
    let mut i = s1;
    while i + two < x.len() && i < e + (0.6 * sr) as usize {
        let l = db(rms(&x[i..i + two]) / held);
        if t3.is_none() && l < -3.0 {
            t3 = Some(i);
        }
        if let Some(t) = t3 {
            let since = 1000.0 * (i - t) as f32 / sr;
            if release.0.is_nan() && l < -20.0 {
                release.0 = since;
            }
            if l < -40.0 {
                release.1 = since;
                break;
            }
        }
        i += (0.001 * sr) as usize;
    }
    Some(Measure {
        f0,
        level: db(held),
        partials: raw.iter().map(|v| db(v / top)).collect(),
        noise: between.iter().map(|v| db(v / top)).collect(),
        centroid,
        envelope,
        rises,
        pitch,
        jitter: spread(&cents),
        shimmer: spread(&levels),
        release,
    })
}

fn row(v: &[f32]) -> String {
    v.iter().map(|d| format!("{d:.0}")).collect::<Vec<_>>().join(" ")
}

fn print(tag: &str, dynamic: &str, midi: f32, m: &Measure) {
    let off = 1200.0 * (m.f0 / midi_to_hz(midi)).log2();
    eprintln!("{tag} {dynamic} {midi:.0} SPEC f0 {:.1} ({off:+.0} c) level {:.1} dB centroid {:.0} | {}", m.f0, m.level, m.centroid, row(&m.partials));
    eprintln!("{tag} {dynamic} {midi:.0} NOISE {}", row(&m.noise));
    eprintln!(
        "{tag} {dynamic} {midi:.0} ATTACK env {} | rise {} | pitch {} | jitter {:.1} c shimmer {:.2} dB | release {:.0}/{:.0} ms",
        row(&m.envelope),
        m.rises.iter().map(|(a, b)| format!("{a:.0}/{b:.0}")).collect::<Vec<_>>().join(" "),
        row(&m.pitch),
        m.jitter,
        m.shimmer,
        m.release.0,
        m.release.1
    );
}

/// The Iowa recordings and the model, note by note
/// (KLANG_REF_DIR=<folder> cargo test --release -p klang-dsp trumpet_reference -- --ignored --nocapture;
/// KLANG_REF_ONLY=mf.60 measures one note).
#[test]
#[ignore]
fn trumpet_reference() {
    let Ok(dir) = std::env::var("KLANG_REF_DIR") else { return };
    let only = std::env::var("KLANG_REF_ONLY").ok();
    for (dynamic, velocity) in [("pp", 0.25f32), ("mf", 0.62), ("ff", 1.0)] {
        for (range, first) in [("E3B3", 52.0f32), ("C4B4", 60.0), ("C5B5", 72.0), ("C6D6", 84.0), ("C6Eb6", 84.0)] {
            let path = std::path::Path::new(&dir).join(format!("Trumpet.novib.{dynamic}.{range}.aiff"));
            let Some((x, sr)) = read_aiff(&path) else { continue };
            let notes = notes_in(&x, sr);
            eprintln!("FILE {dynamic} {range}: {} notes, {:.1} s, {sr} Hz", notes.len(), x.len() as f32 / sr);
            for (k, &(a, e)) in notes.iter().enumerate() {
                let midi = first + k as f32;
                if only.as_ref().is_some_and(|o| *o != format!("{dynamic}.{midi:.0}")) {
                    continue;
                }
                let Some(m) = measure(&x, sr, a, e, midi) else {
                    eprintln!("REF {dynamic} {midi:.0}: no pitch");
                    continue;
                };
                print("REF", dynamic, midi, &m);
                // the model: the same note as long, the same analysis
                let secs = (e - a) as f32 / sr;
                let lead = (0.2 * sr) as usize;
                let mut y = vec![0.0f32; lead];
                y.extend(render(&[NoteSpec::new(0.0, secs, midi, velocity)], secs + 0.3, sr, &TrumpetParams { vibrato: 0.0, ..TrumpetParams::default() }));
                if let Some(m) = measure(&y, sr, lead, lead + (secs * sr) as usize, midi) {
                    print("MOD", dynamic, midi, &m);
                }
            }
        }
    }
}

/// What the recordings have in common: for every note the tilt of its partials above the
/// peak (dB per kHz, a straight line from 1.4 to 7 kHz), then what is left of all notes
/// together over the frequency – the instrument's own envelope
/// (KLANG_REF_DIR=<folder> cargo test --release -p klang-dsp trumpet_envelope -- --ignored --nocapture).
#[test]
#[ignore]
fn trumpet_envelope() {
    let Ok(dir) = std::env::var("KLANG_REF_DIR") else { return };
    const KNEE: f32 = 1400.0;
    // third-octave bins from 160 Hz
    let bin_of = |hz: f32| ((hz / 160.0).log2() * 4.0).round().max(0.0) as usize;
    let mut bins: Vec<Vec<f32>> = vec![Vec::new(); 28];
    for dynamic in ["pp", "mf", "ff"] {
        let mut line = Vec::new();
        for (range, first) in [("E3B3", 52.0f32), ("C4B4", 60.0), ("C5B5", 72.0), ("C6D6", 84.0), ("C6Eb6", 84.0)] {
            let path = std::path::Path::new(&dir).join(format!("Trumpet.novib.{dynamic}.{range}.aiff"));
            let Some((x, sr)) = read_aiff(&path) else { continue };
            for (k, &(a, e)) in notes_in(&x, sr).iter().enumerate() {
                let midi = first + k as f32;
                let Some(m) = measure(&x, sr, a, e, midi) else { continue };
                // the partials that count: above the noise beside them, not too weak
                let pts: Vec<(f32, f32)> = (0..m.partials.len())
                    .filter(|&i| m.partials[i] > -58.0 && m.partials[i] > m.noise[i] + 8.0 && (i == 0 || m.partials[i] > m.noise[i - 1] + 8.0))
                    .map(|i| ((i + 1) as f32 * m.f0, m.partials[i]))
                    .collect();
                let up: Vec<(f32, f32)> = pts.iter().copied().filter(|p| p.0 >= KNEE * 0.93 && p.0 <= 7000.0).collect();
                if up.len() < 3 {
                    continue;
                }
                // least squares: dB = c − tilt · kHz above the knee
                let n = up.len() as f32;
                let (sx, sy) = (up.iter().map(|p| (p.0 - KNEE) / 1000.0).sum::<f32>(), up.iter().map(|p| p.1).sum::<f32>());
                let (sxx, sxy) = (up.iter().map(|p| ((p.0 - KNEE) / 1000.0).powi(2)).sum::<f32>(), up.iter().map(|p| (p.0 - KNEE) / 1000.0 * p.1).sum::<f32>());
                let tilt = -(n * sxy - sx * sy) / (n * sxx - sx * sx).max(1e-6);
                let c = (sy + tilt * sx) / n;
                line.push(format!("{midi:.0}:{tilt:.1}/{:.0}", m.level));
                for &(hz, d) in &pts {
                    let rest = d - c + tilt * ((hz - KNEE).max(0.0) / 1000.0);
                    let b = bin_of(hz);
                    if b < bins.len() {
                        bins[b].push(rest);
                    }
                }
            }
        }
        eprintln!("TILT {dynamic} (note:dB per kHz/level) {}", line.join(" "));
    }
    for (b, v) in bins.iter().enumerate() {
        if v.is_empty() {
            continue;
        }
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let sd = (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / v.len() as f32).sqrt();
        eprintln!("ENV {:6.0} Hz: {mean:6.1} dB ± {sd:.1} ({})", 160.0 * 2f32.powf(b as f32 / 4.0), v.len());
    }
}

/// For the ear: recorded notes and the model's, the same notes side by side – real, model,
/// real, model … (both dry, the model as loud as the recording)
/// (KLANG_REF_DIR=<folder> KLANG_DIAG_WAV=<folder> cargo test --release -p klang-dsp trumpet_side_by_side -- --ignored).
#[test]
#[ignore]
fn trumpet_side_by_side() {
    let (Ok(dir), Ok(out)) = (std::env::var("KLANG_REF_DIR"), std::env::var("KLANG_DIAG_WAV")) else { return };
    let mut all: Vec<f32> = Vec::new();
    let mut rate = 44_100.0;
    for (dynamic, velocity, range, first, midi) in [("mf", 0.62f32, "E3B3", 52.0f32, 58.0f32), ("mf", 0.62, "C4B4", 60.0, 65.0), ("ff", 0.8, "C4B4", 60.0, 70.0), ("mf", 0.62, "C5B5", 72.0, 77.0), ("pp", 0.25, "C4B4", 60.0, 62.0), ("ff", 0.8, "C5B5", 72.0, 82.0)] {
        let path = std::path::Path::new(&dir).join(format!("Trumpet.novib.{dynamic}.{range}.aiff"));
        let Some((x, sr)) = read_aiff(&path) else { continue };
        rate = sr;
        let notes = notes_in(&x, sr);
        let Some(&(a, e)) = notes.get((midi - first) as usize) else { continue };
        let from = a.saturating_sub((0.06 * sr) as usize);
        let to = e.min(a + (2.0 * sr) as usize);
        let mut real: Vec<f32> = x[from..to].to_vec();
        let fade = (0.1 * sr) as usize;
        let n = real.len();
        for (i, v) in real.iter_mut().enumerate() {
            *v *= ((n - i) as f32 / fade as f32).min(1.0);
        }
        let secs = (to - a) as f32 / sr - 0.1;
        let mut model = render(&[NoteSpec::new(0.0, secs, midi, velocity)], secs + 0.3, sr, &TrumpetParams { vibrato: 0.0, ..TrumpetParams::default() });
        let gain = rms(&real[n / 3..2 * n / 3]) / rms(&model[n / 3..2 * n / 3]).max(1e-9);
        for v in model.iter_mut() {
            *v *= gain;
        }
        let gap = vec![0.0f32; (0.35 * sr) as usize];
        all.extend(&real);
        all.extend(&gap);
        all.extend(&model);
        all.extend(&gap);
        all.extend(&gap);
    }
    let peak = all.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let mut w: Vec<u8> = Vec::new();
    let (n, sr) = (all.len() as u32, rate as u32);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + n * 2).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&sr.to_le_bytes());
    w.extend_from_slice(&(sr * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(n * 2).to_le_bytes());
    for v in &all {
        w.extend_from_slice(&((v * 0.7 / peak * 32_767.0) as i16).to_le_bytes());
    }
    std::fs::write(format!("{out}/trompete-echt-und-modell.wav"), w).unwrap();
}
