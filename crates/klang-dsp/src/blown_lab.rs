//! Measuring bench for the blown instruments: the same analysis for recordings of real
//! instruments and for the model – partials and the noise between them, loudness, the attack
//! partial by partial, the pitch as it settles, how steady a held note is – and what all
//! notes of an instrument have in common (the numbers of a [`Voicing`]).
//!
//! The recordings are not part of the repository. The tests read the chromatic scales of the
//! University of Iowa Musical Instrument Samples (pp/mf/ff; free to use without restrictions)
//! from the folder named by `KLANG_REF_DIR`, one folder per instrument (see [`SOURCES`]):
//! `trumpet/Trumpet.novib.mf.C4B4.aiff`, `horn/Horn.ff.C3B3.aiff` …

use crate::fft::{hann, Complex, Fft};
use crate::notes::midi_to_hz;
use crate::pitch::{detect_pitch, YinConfig};
use crate::synth::NoteSpec;
use crate::blown::{render, Touch};
use crate::voicing::{self, Voicing};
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
    // (soft recordings have their noise not far below the notes: stay clear of it)
    let mut sorted = level.clone();
    sorted.sort_by(f32::total_cmp);
    let (floor, top) = (sorted[sorted.len() / 50], sorted[sorted.len() - 1 - sorted.len() / 400]);
    let (on, off) = ((top * 10f32.powf(-26.0 / 20.0)).max(3.0 * floor), (top * 10f32.powf(-36.0 / 20.0)).max(1.7 * floor));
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
    // (low notes need a longer look: four and a half periods)
    let frame_len = ((4.5 * sr / nominal) as usize).max(2560);
    let cfg = YinConfig { min_freq: nominal * 0.9, max_freq: nominal * 1.1, frame_len, hop: frame_len / 10, silence_rms: 0.0, ..YinConfig::default() };
    let mut est: Vec<f32> = detect_pitch(&x[s0..s1], sr, &cfg).iter().filter_map(|p| p.freq).collect();
    if est.len() < 3 {
        return None;
    }
    est.sort_by(f32::total_cmp);
    let mut f0 = est[est.len() / 2];
    // refined by the phase of the fundamental
    let win = ((0.04 * sr) as usize).max((4.0 * sr / nominal) as usize);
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
    let n = ((20.0 * sr / f0) as usize).next_power_of_two().clamp(8192, 65_536);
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
    let count = ((12_000.0f32.min(0.45 * sr) / f0) as usize).min(120);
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

/// A recorded instrument: its folder under `KLANG_REF_DIR`, how its files begin, and the
/// chromatic scales it comes in (the range in the file name, the first note).
struct Source {
    name: &'static str,
    prefix: &'static str,
    scales: &'static [(&'static str, f32)],
}

const SOURCES: [Source; 9] = [
    Source { name: "trumpet", prefix: "Trumpet.novib", scales: &[("E3B3", 52.0), ("C4B4", 60.0), ("C5B5", 72.0), ("C6D6", 84.0), ("C6Eb6", 84.0)] },
    Source { name: "trombone", prefix: "TenorTrombone", scales: &[("E2B2", 40.0), ("C3B3", 48.0), ("C4B4", 60.0), ("C5", 72.0)] },
    Source { name: "horn", prefix: "Horn", scales: &[("Bb1B1", 34.0), ("C2B2", 36.0), ("C3B3", 48.0), ("C4B4", 60.0), ("C5F5", 72.0)] },
    Source { name: "tuba", prefix: "Tuba", scales: &[("C1B1", 24.0), ("C2B2", 36.0), ("C3C4", 48.0)] },
    Source { name: "flute", prefix: "Flute.nonvib", scales: &[("B3B4", 59.0), ("B4Bb5", 71.0), ("C5B5", 72.0), ("C6B6", 84.0), ("C6Bb6", 84.0), ("C7", 96.0), ("C7Db7", 96.0)] },
    Source { name: "clarinet", prefix: "BbClar", scales: &[("D3B3", 50.0), ("C4B4", 60.0), ("C5B5", 72.0), ("C6B6", 84.0)] },
    Source { name: "oboe", prefix: "Oboe", scales: &[("Bb3B3", 58.0), ("C4B4", 60.0), ("C5B5", 72.0), ("C6Ab6", 84.0)] },
    Source { name: "sax", prefix: "AltoSax.NoVib", scales: &[("Db3B3", 49.0), ("C4B4", 60.0), ("C5Ab5", 72.0)] },
    Source { name: "bassoon", prefix: "Bassoon", scales: &[("Bb1B1", 34.0), ("C2B2", 36.0), ("C3B3", 48.0), ("C3Bb3", 48.0), ("C4B4", 60.0), ("C5D5", 72.0)] },
];

const DYNAMICS: [&str; 3] = ["pp", "mf", "ff"];

/// Every note of a recorded instrument, measured: (dynamic 0…2, pitch, what was measured).
fn survey_of(dir: &str, s: &Source) -> Vec<(usize, f32, Measure)> {
    let mut out = Vec::new();
    for (d, dynamic) in DYNAMICS.iter().enumerate() {
        for (range, first) in s.scales {
            let path = std::path::Path::new(dir).join(s.name).join(format!("{}.{dynamic}.{range}.aiff", s.prefix));
            let Some((x, sr)) = read_aiff(&path) else { continue };
            let notes = notes_in(&x, sr);
            let mut got = 0;
            for (k, &(a, e)) in notes.iter().enumerate() {
                if let Some(m) = measure(&x, sr, a, e, first + k as f32) {
                    out.push((d, first + k as f32, m));
                    got += 1;
                }
            }
            eprintln!("FILE {} {dynamic} {range}: {} notes found, {got} measured", s.name, notes.len());
        }
    }
    out
}

/// The middle value (what cannot be measured does not count).
fn median(v: &[f32]) -> f32 {
    let mut v: Vec<f32> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// Least squares: y = a + b·x; returns (a, b).
fn line(pts: &[(f32, f32)]) -> (f32, f32) {
    let n = pts.len() as f32;
    let (sx, sy) = (pts.iter().map(|p| p.0).sum::<f32>(), pts.iter().map(|p| p.1).sum::<f32>());
    let (sxx, sxy) = (pts.iter().map(|p| p.0 * p.0).sum::<f32>(), pts.iter().map(|p| p.0 * p.1).sum::<f32>());
    let b = (n * sxy - sx * sy) / (n * sxx - sx * sx).max(1e-9);
    ((sy - b * sx) / n, b)
}

/// What the recordings of an instrument have in common – the numbers a voicing is made of
/// (KLANG_REF_DIR=<folder> [KLANG_REF_INSTRUMENT=horn] [KLANG_REF_KNEE=600]
/// cargo test --release -p klang-dsp blown_survey -- --ignored --nocapture):
/// the knee (where the strongest partial lies), for every note the tilt of its partials above
/// it (dB per kHz), what is left of all notes together over the frequency (the envelope, in
/// third octaves from 50 Hz), loudness over pitch, the attack, the pitch as it settles, the
/// noise between the partials, even against odd partials.
#[test]
#[ignore]
fn blown_survey() {
    let Ok(dir) = std::env::var("KLANG_REF_DIR") else { return };
    let only = std::env::var("KLANG_REF_INSTRUMENT").ok();
    for s in SOURCES.iter().filter(|s| only.as_ref().map_or(true, |o| o == s.name)) {
        let notes = survey_of(&dir, s);
        if notes.is_empty() {
            continue;
        }
        let name = s.name;
        if std::env::var("KLANG_REF_SPEC").is_ok() {
            for n in notes.iter().filter(|n| (n.1 as i32) % 6 == 0) {
                eprintln!("{name} SPEC {} {:.0} f0 {:.0} level {:.0} | {}", DYNAMICS[n.0], n.1, n.2.f0, n.2.level, row(&n.2.partials[..n.2.partials.len().min(16)]));
            }
        }
        // the partials that count: above the noise beside them, not too weak
        // (KLANG_REF_ODD=1: the odd partials only – a clarinet's even ones are another matter)
        let odd_only = std::env::var("KLANG_REF_ODD").is_ok();
        let points = |m: &Measure| -> Vec<(f32, f32)> {
            (0..m.partials.len())
                .filter(|&i| m.partials[i] > -58.0 && m.partials[i] > m.noise[i] + 8.0 && (i == 0 || m.partials[i] > m.noise[i - 1] + 8.0) && (!odd_only || i % 2 == 0))
                .map(|i| ((i + 1) as f32 * m.f0, m.partials[i]))
                .collect()
        };
        // the knee: where the strongest partial of the notes below it lies (mf)
        let lowest = notes.iter().map(|n| n.2.f0).fold(f32::MAX, f32::min);
        let peaks: Vec<f32> = notes
            .iter()
            .filter(|n| n.0 == 1)
            .map(|n| {
                let k = n.2.partials.iter().enumerate().fold((0usize, f32::MIN), |m, (i, v)| if *v > m.1 { (i, *v) } else { m }).0;
                (k + 1) as f32 * n.2.f0
            })
            .filter(|p| *p > 2.5 * lowest)
            .collect();
        let knee = std::env::var("KLANG_REF_KNEE").ok().and_then(|k| k.parse::<f32>().ok()).unwrap_or_else(|| median(&peaks));
        eprintln!("{name} KNEE {knee:.0} Hz (median of the strongest partial at mf: {:.0} Hz; lowest note {lowest:.0} Hz)", median(&peaks));

        let bin_of = |hz: f32| ((hz / 50.0).log2() * 3.0).round().max(0.0) as usize;
        let mut bins: Vec<Vec<f32>> = vec![Vec::new(); 26];
        let (mut fit, mut fits) = (0.0f32, 0);
        for (d, dynamic) in DYNAMICS.iter().enumerate() {
            let (mut text, mut tilts, mut levels) = (Vec::new(), Vec::new(), Vec::new());
            for n in notes.iter().filter(|n| n.0 == d) {
                let pts = points(&n.2);
                levels.push(((n.1 - 60.0) / 12.0, n.2.level));
                let up: Vec<(f32, f32)> = pts.iter().copied().filter(|p| p.0 >= knee * 0.93 && p.0 <= knee + 6000.0).map(|p| ((p.0 - knee).max(0.0) / 1000.0, p.1)).collect();
                if up.len() < 3 || up.last().unwrap().0 - up[0].0 < 0.4 {
                    continue;
                }
                let (c, slope) = line(&up);
                let tilt = -slope;
                fit += up.iter().map(|p| (p.1 - c - slope * p.0).powi(2)).sum::<f32>() / up.len() as f32;
                fits += 1;
                text.push(format!("{:.0}:{tilt:.1}", n.1));
                if tilt > 0.5 {
                    tilts.push(((n.1 - 60.0) / 12.0, tilt.ln()));
                }
                for &(hz, level) in &pts {
                    let rest = level - c + tilt * ((hz - knee).max(0.0) / 1000.0);
                    let b = bin_of(hz);
                    if b < bins.len() {
                        bins[b].push(rest);
                    }
                }
            }
            let (a, b) = if tilts.len() >= 3 { line(&tilts) } else { (f32::NAN, f32::NAN) };
            let (la, lb) = if levels.len() >= 3 { line(&levels) } else { (f32::NAN, f32::NAN) };
            eprintln!("{name} TILT {dynamic}: at C4 {:.1} dB/kHz, x{:.2} per octave | LEVEL at C4 {la:.1} dB, {lb:+.1} dB per octave | {}", a.exp(), b.exp(), text.join(" "));
        }
        eprintln!("{name} FIT rms {:.1} dB over {fits} notes", (fit / fits.max(1) as f32).sqrt());
        let mean = |v: &Vec<f32>| if v.len() >= 2 { format!("{:.1}", v.iter().sum::<f32>() / v.len() as f32) } else { "-".into() };
        eprintln!("{name} ENVELOPE (third octaves from 50 Hz, Hz:dB) {}", (0..26).map(|b| format!("{:.0}:{}", 50.0 * 2f32.powf(b as f32 / 3.0), mean(&bins[b]))).collect::<Vec<_>>().join(" "));
        // the envelope as a table to put into a voicing: bands without notes filled in (down
        // the lows 4 dB per band, the top as the last band that is sure), what the recording's
        // noise floor lifts above 5 kHz held down, the strongest band at 0 dB
        let mut table: Vec<f32> = bins.iter().map(|v| if v.len() >= 3 { v.iter().sum::<f32>() / v.len() as f32 } else { f32::NAN }).collect();
        let first = table.iter().position(|v| v.is_finite()).unwrap_or(0);
        let last = table.iter().rposition(|v| v.is_finite()).unwrap_or(0);
        for b in (0..first).rev() {
            table[b] = table[b + 1] - 4.0;
        }
        for b in first..=last {
            if !table[b].is_finite() {
                table[b] = table[b - 1];
            }
        }
        for b in 1..table.len() {
            if b > last {
                table[b] = table[b - 1] - 3.0;
            } else if 50.0 * 2f32.powf(b as f32 / 3.0) > 5000.0 && table[b] > table[b - 1] + 1.0 {
                table[b] = table[b - 1] + 1.0;
            }
        }
        let top = table.iter().fold(f32::MIN, |m, v| m.max(*v));
        eprintln!("{name} TABLE [{}]", table.iter().map(|v| format!("{:.1}", v - top)).collect::<Vec<_>>().join(", "));
        // even partials against the odd ones beside them, partial by partial (2, 4, … 12), by third of the range (mf)
        {
            let lo = notes.iter().map(|n| n.1).fold(f32::MAX, f32::min);
            let hi = notes.iter().map(|n| n.1).fold(f32::MIN, f32::max);
            let text: Vec<String> = (0..3)
                .map(|k| {
                    (0..6)
                        .map(|j| {
                            let i = 2 * j + 1;
                            let v: Vec<f32> = notes
                                .iter()
                                .filter(|n| n.0 == 1 && (((n.1 - lo) / (hi - lo + 0.01) * 3.0) as usize).min(2) == k && i + 1 < n.2.partials.len() && n.2.partials[i - 1] > -45.0)
                                .map(|n| n.2.partials[i] - 0.5 * (n.2.partials[i - 1] + n.2.partials[i + 1]))
                                .collect();
                            format!("{:.0}", median(&v))
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect();
            eprintln!("{name} EVEN partials 2,4,…12 below their neighbours, mf (low | middle | high third): {}", text.join(" | "));
        }

        // the attack, the pitch, steadiness, the end, the noise, even against odd – medians
        let lo = notes.iter().map(|n| n.1).fold(f32::MAX, f32::min);
        let hi = notes.iter().map(|n| n.1).fold(f32::MIN, f32::max);
        for (d, dynamic) in DYNAMICS.iter().enumerate() {
            let of: Vec<&(usize, f32, Measure)> = notes.iter().filter(|n| n.0 == d).collect();
            if of.is_empty() {
                continue;
            }
            let env: Vec<f32> = (0..ENV_MS.len()).map(|i| median(&of.iter().map(|n| n.2.envelope[i]).collect::<Vec<_>>())).collect();
            let rises: Vec<String> = (0..4)
                .map(|i| format!("{:.0}/{:.0}", median(&of.iter().filter_map(|n| n.2.rises.get(i).map(|r| r.0)).collect::<Vec<_>>()), median(&of.iter().filter_map(|n| n.2.rises.get(i).map(|r| r.1)).collect::<Vec<_>>())))
                .collect();
            eprintln!("{name} ATTACK {dynamic}: env {} | partials 1,2,4,8 to half/90 % {} ms", row(&env), rises.join(" "));
            let third = |k: usize| -> Vec<&&(usize, f32, Measure)> { of.iter().filter(|n| (((n.1 - lo) / (hi - lo + 0.01) * 3.0) as usize).min(2) == k).collect() };
            let pitch: Vec<String> = (0..3).map(|k| row(&(0..PITCH_MS.len()).map(|i| median(&third(k).iter().map(|n| n.2.pitch[i]).collect::<Vec<_>>())).collect::<Vec<_>>())).collect();
            eprintln!("{name} PITCH {dynamic} (low | middle | high third): {}", pitch.join(" | "));
            let gap = |n: &Measure| -> f32 {
                let g: Vec<f32> = (0..n.partials.len().saturating_sub(1)).filter(|&i| n.partials[i] > -14.0 && n.partials[i + 1] > -14.0).map(|i| n.noise[i] - 0.5 * (n.partials[i] + n.partials[i + 1])).collect();
                median(&g)
            };
            let even = |n: &Measure| -> f32 {
                let e: Vec<f32> = [1usize, 3, 5].iter().filter(|&&i| i + 1 < n.partials.len()).map(|&i| n.partials[i] - 0.5 * (n.partials[i - 1] + n.partials[i + 1])).collect();
                median(&e)
            };
            let per = |f: &dyn Fn(&Measure) -> f32| -> String { (0..3).map(|k| format!("{:.0}", median(&third(k).iter().map(|n| f(&n.2)).collect::<Vec<_>>()))).collect::<Vec<_>>().join("/") };
            // the noise for itself, against the strongest partial, by octave
            let mut air: Vec<Vec<f32>> = vec![Vec::new(); 8];
            for n in &of {
                for (i, v) in n.2.noise.iter().enumerate() {
                    let b = (((i as f32 + 1.5) * n.2.f0) / 125.0).log2().round().max(0.0) as usize;
                    if b < air.len() {
                        air[b].push(*v);
                    }
                }
            }
            eprintln!(
                "{name} HELD {dynamic}: jitter {:.1} c, shimmer {:.2} dB, release {:.0}/{:.0} ms | noise below the partials around it {} dB | even below odd {} dB | noise by octave from 125 Hz {}",
                median(&of.iter().map(|n| n.2.jitter).collect::<Vec<_>>()),
                median(&of.iter().map(|n| n.2.shimmer).collect::<Vec<_>>()),
                median(&of.iter().map(|n| n.2.release.0).collect::<Vec<_>>()),
                median(&of.iter().map(|n| n.2.release.1).collect::<Vec<_>>()),
                per(&gap),
                per(&even),
                air.iter().map(|v| format!("{:.0}", median(v))).collect::<Vec<_>>().join(" ")
            );
        }
    }
}

/// Solves A·x = b (Gauss with pivoting; A row by row, n × n).
fn solve(mut a: Vec<f64>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for i in 0..n {
        let p = (i..n).max_by(|&x, &y| a[x * n + i].abs().total_cmp(&a[y * n + i].abs())).unwrap();
        if p != i {
            for j in 0..n {
                a.swap(i * n + j, p * n + j);
            }
            b.swap(i, p);
        }
        let d = a[i * n + i];
        if d.abs() < 1e-12 {
            continue;
        }
        for r in i + 1..n {
            let f = a[r * n + i] / d;
            if f != 0.0 {
                for j in i..n {
                    a[r * n + j] -= f * a[i * n + j];
                }
                b[r] -= f * b[i];
            }
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|j| a[i * n + j] * x[j]).sum();
        let d = a[i * n + i];
        x[i] = if d.abs() < 1e-12 { 0.0 } else { (b[i] - s) / d };
    }
    x
}

/// One partial of one recorded note as the model would have it: which numbers it is made of
/// (index, share), what was measured (dB below the note's strongest), how much it counts.
struct Seen {
    note: usize,
    partial: usize,
    terms: Vec<(usize, f64)>,
    db: f64,
    weight: f64,
}

/// Where the numbers of a fit lie: the envelope's bands, the fall above the knee for pp, mf
/// and ff, `lift`, `first_soft`, then one level per note.
const FIT_TILT: usize = voicing::BANDS;
const FIT_LIFT: usize = FIT_TILT + 3;
const FIT_FIRST: usize = FIT_LIFT + 1;
const FIT_NOTE: usize = FIT_FIRST + 1;

/// What a fit cannot find by least squares and tries instead: the knee, how the fall changes
/// per octave, how much of it is a shelf and how soon that is reached, how far the envelope
/// moves along with the note.
#[derive(Clone, Copy)]
struct Shape {
    knee: f32,
    octave: f32,
    shelf: f32,
    reach: f32,
    slide: f32,
}

/// The partials of all notes that stand clear of the noise, as the model builds them with
/// this shape (the strong partials count most).
fn seen(notes: &[(usize, f32, Measure)], velocities: [f32; 3], tilt_midi: f32, s: &Shape) -> Vec<Seen> {
    let mut out = Vec::new();
    for (i, (d, midi, m)) in notes.iter().enumerate() {
        for k in 0..m.partials.len() {
            if !(m.partials[k] > -58.0 && m.partials[k] > m.noise[k] + 8.0 && (k == 0 || m.partials[k] > m.noise[k - 1] + 8.0)) {
                continue;
            }
            let hz = (k + 1) as f32 * m.f0;
            let x = (3.0 * (hz * (midi_to_hz(tilt_midi) / m.f0).powf(s.slide) / voicing::BAND0_HZ).log2()).clamp(0.0, (voicing::BANDS - 1) as f32);
            let b = (x as usize).min(voicing::BANDS - 2);
            let mut terms = vec![(b, (1.0 - (x - b as f32)) as f64), (b + 1, (x - b as f32) as f64), (FIT_NOTE + i, 1.0)];
            let above = voicing::above(hz, m.f0, s.knee, s.shelf, s.reach);
            terms.push((FIT_TILT + d, -(s.octave.powf((midi - tilt_midi) / 12.0) * above) as f64));
            if k == 0 {
                terms.push((FIT_LIFT, -((midi - tilt_midi) / 12.0).clamp(0.0, 1.5) as f64));
                terms.push((FIT_FIRST, (1.0 - velocities[*d]).powi(3) as f64));
            }
            out.push(Seen { note: i, partial: k, terms, db: m.partials[k] as f64, weight: (1.0 + (m.partials[k] as f64 + 15.0) / 45.0).clamp(0.1, 1.0) });
        }
    }
    out
}

/// The numbers that bring the model closest to what was seen (least squares; the envelope
/// kept smooth where few notes speak), and how far off it stays (dB, weighted) for pp, mf, ff.
fn fitted(seen: &[Seen], notes: &[(usize, f32, Measure)]) -> (Vec<f64>, [f64; 3]) {
    let n = FIT_NOTE + notes.len();
    let (mut a, mut b) = (vec![0.0f64; n * n], vec![0.0f64; n]);
    for s in seen {
        for &(i, ci) in &s.terms {
            b[i] += s.weight * ci * s.db;
            for &(j, cj) in &s.terms {
                a[i * n + j] += s.weight * ci * cj;
            }
        }
    }
    // smooth over the bands, and a little weight on every number so that none floats freely
    for band in 1..voicing::BANDS - 1 {
        let terms = [(band - 1, 1.0), (band, -2.0), (band + 1, 1.0)];
        for &(i, ci) in &terms {
            for &(j, cj) in &terms {
                a[i * n + j] += 0.3 * ci * cj;
            }
        }
    }
    for i in 0..n {
        a[i * n + i] += 1e-6;
    }
    let x = solve(a, b);
    let (mut off, mut count) = ([0.0f64; 3], [0.0f64; 3]);
    for s in seen {
        let model: f64 = s.terms.iter().map(|&(i, c)| c * x[i]).sum();
        off[notes[s.note].0] += s.weight * (model - s.db).powi(2);
        count[notes[s.note].0] += s.weight;
    }
    (x, [0, 1, 2].map(|d| (off[d] / count[d].max(1e-9)).sqrt()))
}

/// The spectrum numbers of a voicing from all recorded notes of an instrument at once: the
/// envelope, the fall above the knee for pp, mf and ff (and the curve between them), how far
/// the first partial stands back on high notes (`lift`) and forward on soft ones
/// (`first_soft`) – tried with several knees, changes of the fall per octave, shelves and
/// slides (each can be named instead), the best in full, with every sixth note as measured
/// and as the model has it.
/// KLANG_REF_DIR=<folder> KLANG_REF_INSTRUMENT=sax [KLANG_REF_KNEE=522] [KLANG_REF_OCTAVE=0.8]
/// [KLANG_REF_SHELF=1] [KLANG_REF_REACH=0.3] [KLANG_REF_SLIDE=0]
/// cargo test --release -p klang-dsp blown_fit -- --ignored --nocapture
#[test]
#[ignore]
fn blown_fit() {
    let Ok(dir) = std::env::var("KLANG_REF_DIR") else { return };
    let which = std::env::var("KLANG_REF_INSTRUMENT").unwrap_or_else(|_| "sax".into());
    let Some(s) = SOURCES.iter().find(|s| s.name == which) else { return };
    let (v, velocities) = voicing_for(s.name);
    let notes = survey_of(&dir, s);
    if notes.is_empty() {
        return;
    }
    let name = s.name;
    let tried = |key: &str, values: &[f32]| -> Vec<f32> { std::env::var(key).ok().and_then(|k| k.parse::<f32>().ok()).map_or(values.to_vec(), |k| vec![k]) };
    let (knees, octaves) = (tried("KLANG_REF_KNEE", &[250.0, 350.0, 450.0, 522.0, 600.0, 700.0, 850.0, 1100.0]), tried("KLANG_REF_OCTAVE", &[0.6, 0.8, 1.0]));
    let (shelves, reaches, slides) = (tried("KLANG_REF_SHELF", &[0.0, 0.6, 0.85, 1.0]), tried("KLANG_REF_REACH", &[0.15, 0.3, 0.6]), tried("KLANG_REF_SLIDE", &[0.0, 0.2, 0.4, 0.6]));
    let mut all: Vec<(f64, [f64; 3], Shape)> = Vec::new();
    for &knee in &knees {
        for &octave in &octaves {
            for &shelf in &shelves {
                for &reach in &reaches {
                    for &slide in &slides {
                        if shelf == 0.0 && reach != reaches[0] {
                            continue;
                        }
                        let shape = Shape { knee, octave, shelf, reach, slide };
                        let (_, off) = fitted(&seen(&notes, velocities, v.tilt_midi, &shape), &notes);
                        all.push((((off[0] * off[0] + off[1] * off[1] + off[2] * off[2]) / 3.0).sqrt(), off, shape));
                    }
                }
            }
        }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let line = |f: &(f64, [f64; 3], Shape)| format!("off by {:.2} dB ({:.1} / {:.1} / {:.1} for pp / mf / ff): knee {:.0} Hz, the fall x{:.1} per octave, shelf {:.2} reached in {:.2} kHz, slide {:.1}", f.0, f.1[0], f.1[1], f.1[2], f.2.knee, f.2.octave, f.2.shelf, f.2.reach, f.2.slide);
    for f in all.iter().take(12) {
        eprintln!("{name} FIT {}", line(f));
    }
    if let Some(f) = all.iter().find(|f| f.2.shelf == 0.0 && f.2.slide == 0.0) {
        eprintln!("{name} FIT the best without shelf and slide: {}", line(f));
    }
    let shape = all[0].2;
    let all = seen(&notes, velocities, v.tilt_midi, &shape);
    let (x, _) = fitted(&all, &notes);
    // the fall for pp, mf, ff as the voicing has it: hard, soft, and the curve between them
    let tilt = [x[FIT_TILT], x[FIT_TILT + 1], x[FIT_TILT + 2]];
    let mut law = (f64::MAX, 0.0, 0.0, 0.0);
    for step in 5..=40 {
        let curve = step as f64 / 10.0;
        let at = |vel: f32| (1.0 - vel as f64).powf(curve);
        let span = (tilt[0] - tilt[2]) / (at(velocities[0]) - at(velocities[2]));
        let hard = tilt[2] - span * at(velocities[2]);
        let miss = (hard + span * at(velocities[1]) - tilt[1]).abs();
        if miss < law.0 {
            law = (miss, hard + span, hard, curve);
        }
    }
    eprintln!("{name} FALL pp {:.1}, mf {:.1}, ff {:.1} dB per kHz -> tilt_soft: {:.1}, tilt_hard: {:.1}, tilt_curve: {:.1} (mf off by {:.1})", tilt[0], tilt[1], tilt[2], law.1, law.2, law.3, law.0);
    eprintln!("{name} FIRST lift: {:.1}, first_soft: {:.1}", x[FIT_LIFT], x[FIT_FIRST]);
    // the envelope: the bands the notes reach; below them 4 dB down per band, above them 3
    let mut heard = [0usize; voicing::BANDS];
    for s in &all {
        for &(i, c) in &s.terms {
            if i < voicing::BANDS && c > 0.3 {
                heard[i] += 1;
            }
        }
    }
    let first = heard.iter().position(|h| *h >= 3).unwrap_or(0);
    let last = heard.iter().rposition(|h| *h >= 3).unwrap_or(voicing::BANDS - 1);
    let mut table: Vec<f64> = x[..voicing::BANDS].to_vec();
    for b in (0..first).rev() {
        table[b] = table[b + 1] - 4.0;
    }
    for b in last + 1..voicing::BANDS {
        table[b] = table[b - 1] - 3.0;
    }
    let top = table.iter().fold(f64::MIN, |m, v| m.max(*v));
    eprintln!("{name} TABLE [{}]  (bands {first}…{last} heard)", table.iter().map(|v| format!("{:.1}", v - top)).collect::<Vec<_>>().join(", "));
    let every = tried("KLANG_REF_EVERY", &[6.0])[0].max(1.0) as i32;
    for (i, n) in notes.iter().enumerate().filter(|(_, n)| (n.1 as i32) % every == 0) {
        let shown = n.2.partials.len().min(24);
        let mut model = vec![f32::NAN; shown];
        for s in all.iter().filter(|s| s.note == i && s.partial < shown) {
            model[s.partial] = s.terms.iter().map(|&(j, c)| c * x[j]).sum::<f64>() as f32;
        }
        eprintln!("{name} {} {:.0} measured | {}", DYNAMICS[n.0], n.1, row(&n.2.partials[..shown]));
        eprintln!("{name} {} {:.0} fitted   | {}", DYNAMICS[n.0], n.1, model.iter().map(|v| if v.is_finite() { format!("{v:.0}") } else { "·".into() }).collect::<Vec<_>>().join(" "));
    }
}

/// The model's voicing for a recorded instrument, and the velocities its pp, mf and ff
/// stand for (the trumpet's "ff" on these recordings is hardly louder than its mf).
fn voicing_for(name: &str) -> (&'static Voicing, [f32; 3]) {
    match name {
        "trumpet" => (&voicing::TRUMPET, [0.25, 0.62, 0.8]),
        "trombone" => (&voicing::TROMBONE, [0.25, 0.62, 0.95]),
        "horn" => (&voicing::HORN, [0.25, 0.62, 0.95]),
        "tuba" => (&voicing::TUBA, [0.25, 0.62, 0.95]),
        "flute" => (&voicing::FLUTE, [0.25, 0.62, 0.95]),
        "clarinet" => (&voicing::CLARINET, [0.25, 0.62, 0.95]),
        "oboe" => (&voicing::OBOE, [0.25, 0.62, 0.95]),
        "sax" => (&voicing::SAX, [0.25, 0.62, 0.95]),
        _ => (&voicing::BASSOON, [0.25, 0.62, 0.95]),
    }
}

/// The recordings and the model, note by note: the same analysis for both
/// (KLANG_REF_DIR=<folder> KLANG_REF_INSTRUMENT=horn [KLANG_REF_ONLY=mf.60]
/// cargo test --release -p klang-dsp blown_reference -- --ignored --nocapture; without
/// KLANG_REF_ONLY every sixth note).
#[test]
#[ignore]
fn blown_reference() {
    let Ok(dir) = std::env::var("KLANG_REF_DIR") else { return };
    let which = std::env::var("KLANG_REF_INSTRUMENT").unwrap_or_else(|_| "trumpet".into());
    let only = std::env::var("KLANG_REF_ONLY").ok();
    let Some(s) = SOURCES.iter().find(|s| s.name == which) else { return };
    let (v, velocities) = voicing_for(s.name);
    for (d, dynamic) in DYNAMICS.iter().enumerate() {
        for (range, first) in s.scales {
            let path = std::path::Path::new(&dir).join(s.name).join(format!("{}.{dynamic}.{range}.aiff", s.prefix));
            let Some((x, sr)) = read_aiff(&path) else { continue };
            for (k, &(a, e)) in notes_in(&x, sr).iter().enumerate() {
                let midi = first + k as f32;
                let wanted = match &only {
                    Some(o) => *o == format!("{dynamic}.{midi:.0}"),
                    None => (midi as i32) % 6 == 0,
                };
                if !wanted {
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
                y.extend(render(&[NoteSpec::new(0.0, secs, midi, velocities[d])], secs + 0.3, sr, v, &Touch { vibrato: 0.0, ..Touch::default() }));
                if let Some(m) = measure(&y, sr, lead, lead + (secs * sr) as usize, midi) {
                    print("MOD", dynamic, midi, &m);
                }
            }
        }
    }
}

/// What a held note is like beyond its averaged spectrum (see [`blown_texture`]).
struct Texture {
    /// peak over RMS of the wave itself, and what it would be with all partials in step
    crest: f32,
    aligned: f32,
    /// the partials above the sixth taken together: how much of a pulse per period they
    /// make (peak over mean of their power within a period; 1 = even, a pulse = many)
    buzz: f32,
    /// how firmly the partials 2…8 keep their place within the period against the first (0…1)
    locked: f32,
    /// those places (turns, 0…1), partials 2…10
    places: Vec<f32>,
    /// how much the partials move while held (dB): the first, 2…4, 5…10 – quickly (faster
    /// than a third of a second) and slowly
    quick: [f32; 3],
    slow: [f32; 3],
    /// how much the partials 2…8 move together (their correlation, −1…1)
    together: f32,
    /// what does not repeat from one period to the next, above the sixth partial: how
    /// loud against the tone there (dB), how much it comes in a burst per period (peak
    /// over mean of its power, folded over the period), and where that burst lies
    /// after the partials' own pulse (in periods)
    breath: (f32, f32, f32),
}

/// Measures the held part of the note between samples `a` and `e` (its pitch `f0`).
fn texture(x: &[f32], sr: f32, a: usize, e: usize, f0: f32, partials: &[f32]) -> Texture {
    let len = e - a;
    let (s0, s1) = (a + (0.35 * len as f32) as usize, (a + (0.8 * len as f32) as usize).min(x.len()));
    let period = sr / f0;
    let chunk = (0.05 * sr) as usize;
    let crests: Vec<f32> = x[s0..s1].chunks(chunk).filter(|c| c.len() == chunk).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs())) / rms(c).max(1e-9)).collect();
    let amps: Vec<f32> = partials.iter().map(|d| 10f32.powf(d / 20.0)).collect();
    let aligned = amps.iter().sum::<f32>() / (0.5 * amps.iter().map(|v| v * v).sum::<f32>()).sqrt().max(1e-9);

    // the upper partials as one: two high-passes in a row, their power over a sixth of a period
    let fc = (5.5 * f0).max(1000.0);
    let (w0, q) = (2.0 * PI * fc / sr, 0.707f32);
    let alpha = w0.sin() / (2.0 * q);
    let (b0, b1, b2, a0, a1, a2) = ((1.0 + w0.cos()) / 2.0, -(1.0 + w0.cos()), (1.0 + w0.cos()) / 2.0, 1.0 + alpha, -2.0 * w0.cos(), 1.0 - alpha);
    let pass = |v: &[f32]| -> Vec<f32> {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        v.iter()
            .map(|&x0| {
                let y0 = (b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
                (x2, x1, y2, y1) = (x1, x0, y1, y0);
                y0
            })
            .collect()
    };
    let lead = s0.saturating_sub((0.05 * sr) as usize);
    let high = pass(&pass(&x[lead..s1]));
    let high = &high[s0 - lead..];
    let span = ((period / 6.0) as usize).max(2);
    let mut power = vec![0.0f32; high.len().saturating_sub(span)];
    let mut sum: f32 = high[..span.min(high.len())].iter().map(|v| v * v).sum();
    for i in 0..power.len() {
        power[i] = sum / span as f32;
        sum += high[i + span] * high[i + span] - high[i] * high[i];
    }
    let buzzes: Vec<f32> = power.chunks(period as usize).filter(|c| c.len() == period as usize).map(|c| c.iter().fold(0.0f32, |m, v| m.max(*v)) / (c.iter().sum::<f32>() / c.len() as f32).max(1e-12)).collect();

    // the breath: this period less the one before (a windowed sinc between the samples),
    // through the same high-pass; its power folded over the period, forty periods at a
    // time, each time set against where the partials' own pulse lies
    let before = |i: usize| -> f32 {
        let p = i as f64 - period as f64;
        let (j, fr) = (p.floor() as isize, (p - p.floor()) as f32);
        (-15..=16isize)
            .map(|t| {
                let d = t as f32 - fr;
                let sinc = if d.abs() < 1e-6 { 1.0 } else { (PI * d).sin() / (PI * d) };
                x[(j + t).max(0) as usize] * sinc * (0.5 + 0.5 * (PI * d / 16.5).cos())
            })
            .sum()
    };
    let from = lead.max(period as usize + 20);
    let rest: Vec<f32> = (from..s1.min(x.len() - 20)).map(|i| x[i] - before(i)).collect();
    let rest = pass(&pass(&rest));
    let skip = s0.max(from) - from;
    let (rest, tone) = (&rest[skip..], &high[s0.max(from) - s0..]);
    const BINS: usize = 24;
    let fold = |v: &[f32], at: usize, n: usize| -> [f32; BINS] {
        let mut bins = [0.0f32; BINS];
        for i in at..(at + n).min(v.len()) {
            bins[(((i as f32 / period).fract() * BINS as f32) as usize).min(BINS - 1)] += v[i] * v[i];
        }
        bins
    };
    let piece = (40.0 * period) as usize;
    let mut folded = [0.0f32; BINS];
    let (mut at, mut rest_power, mut tone_power) = (0usize, 0.0f32, 0.0f32);
    while at + piece <= rest.len().min(tone.len()) {
        let (t, r) = (fold(tone, at, piece), fold(rest, at, piece));
        let pulse = (0..BINS).fold(0, |m, b| if t[b] > t[m] { b } else { m });
        for b in 0..BINS {
            folded[b] += r[(b + pulse) % BINS];
        }
        rest_power += r.iter().sum::<f32>();
        tone_power += t.iter().sum::<f32>();
        at += piece;
    }
    let burst = (0..BINS).fold(0, |m, b| if folded[b] > folded[m] { b } else { m });
    let breath = (10.0 * (0.5 * rest_power / tone_power.max(1e-20)).max(1e-12).log10(), folded[burst] / (folded.iter().sum::<f32>() / BINS as f32).max(1e-20), burst as f32 / BINS as f32);

    // every partial by itself, 10 ms apart
    let win = ((0.04 * sr) as usize).max((6.0 * period) as usize);
    let hop = (0.01 * sr) as usize;
    let count = 10.min((0.45 * sr / f0) as usize);
    let mut tracks: Vec<Vec<f32>> = vec![Vec::new(); count];
    let mut turns: Vec<(f32, f32)> = vec![(0.0, 0.0); count];
    let mut at = s0 + win / 2;
    while at + win / 2 < s1 {
        let first = level_at(x, sr, f0, at, win);
        for k in 0..count {
            let (amp, ph) = if k == 0 { first } else { level_at(x, sr, (k + 1) as f32 * f0, at, win) };
            tracks[k].push(db(amp));
            let place = ph - (k + 1) as f32 * first.1;
            turns[k] = (turns[k].0 + place.cos(), turns[k].1 + place.sin());
        }
        at += hop;
    }
    let frames = tracks[0].len().max(1);
    let spread = |v: &[f32]| {
        let m = v.iter().sum::<f32>() / v.len().max(1) as f32;
        (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len().max(1) as f32).sqrt()
    };
    // slow: the mean over a third of a second around; quick: what is left
    let around = |v: &[f32], i: usize| -> f32 {
        let (lo, hi) = (i.saturating_sub(15), (i + 16).min(v.len()));
        v[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
    };
    let slows: Vec<Vec<f32>> = tracks.iter().map(|t| (0..t.len()).map(|i| around(t, i)).collect()).collect();
    let quicks: Vec<Vec<f32>> = tracks.iter().zip(&slows).map(|(t, s)| t.iter().zip(s).map(|(a, b)| a - b).collect()).collect();
    let groups = [0..1usize, 1..4.min(count), 4.min(count)..count];
    let mean_of = |of: &Vec<Vec<f32>>, g: &std::ops::Range<usize>| -> f32 {
        let v: Vec<f32> = g.clone().map(|k| spread(&of[k])).collect();
        if v.is_empty() { f32::NAN } else { v.iter().sum::<f32>() / v.len() as f32 }
    };
    let quick = [mean_of(&quicks, &groups[0]), mean_of(&quicks, &groups[1]), mean_of(&quicks, &groups[2])];
    let slow = [mean_of(&slows, &groups[0]), mean_of(&slows, &groups[1]), mean_of(&slows, &groups[2])];
    let mut pairs = Vec::new();
    for i in 1..count.min(8) {
        for j in i + 1..count.min(8) {
            let (a, b) = (&tracks[i], &tracks[j]);
            let (ma, mb) = (a.iter().sum::<f32>() / frames as f32, b.iter().sum::<f32>() / frames as f32);
            let cov: f32 = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum();
            let (va, vb): (f32, f32) = (a.iter().map(|x| (x - ma).powi(2)).sum(), b.iter().map(|y| (y - mb).powi(2)).sum());
            pairs.push(cov / (va * vb).sqrt().max(1e-9));
        }
    }
    let locks: Vec<f32> = turns[1..count.min(8)].iter().map(|t| (t.0 * t.0 + t.1 * t.1).sqrt() / frames as f32).collect();
    Texture {
        crest: median(&crests),
        aligned,
        buzz: median(&buzzes),
        locked: locks.iter().sum::<f32>() / locks.len().max(1) as f32,
        places: turns[1..].iter().map(|t| (t.1.atan2(t.0) / (2.0 * PI)).rem_euclid(1.0)).collect(),
        quick,
        slow,
        together: pairs.iter().sum::<f32>() / pairs.len().max(1) as f32,
        breath,
    }
}

/// The recordings and the model beyond the averaged spectrum, note by note: the shape of the
/// wave (how much of a pulse per period the partials make, whether they keep their places),
/// how the partials move while the note is held and whether together, the noise between the
/// partials against the partials beside it (by octave from 250 Hz)
/// (KLANG_REF_DIR=<folder> KLANG_REF_INSTRUMENT=sax
/// cargo test --release -p klang-dsp blown_texture -- --ignored --nocapture).
#[test]
#[ignore]
fn blown_texture() {
    let Ok(dir) = std::env::var("KLANG_REF_DIR") else { return };
    let which = std::env::var("KLANG_REF_INSTRUMENT").unwrap_or_else(|_| "sax".into());
    let Some(s) = SOURCES.iter().find(|s| s.name == which) else { return };
    let (v, velocities) = voicing_for(s.name);
    let show = |tag: &str, dynamic: &str, midi: f32, m: &Measure, t: &Texture| {
        // the noise against the mean of the two partials beside it, by octave from 250 Hz
        let mut by: Vec<Vec<f32>> = vec![Vec::new(); 5];
        for i in 0..m.noise.len().saturating_sub(1) {
            let b = (((i as f32 + 1.5) * m.f0) / 250.0).log2().floor();
            if b >= 0.0 && (b as usize) < by.len() {
                by[b as usize].push(m.noise[i] - 0.5 * (m.partials[i] + m.partials[i + 1]));
            }
        }
        eprintln!(
            "TEX {tag} {dynamic} {midi:.0}: crest {:.1} (in step {:.1}) buzz {:.1} locked {:.2} | quick {:.2}/{:.2}/{:.2} dB slow {:.2}/{:.2}/{:.2} dB together {:+.2} | breath {:.0} dB burst {:.1} @{:.2} | noise under partials {} dB | places {}",
            t.crest,
            t.aligned,
            t.buzz,
            t.locked,
            t.quick[0],
            t.quick[1],
            t.quick[2],
            t.slow[0],
            t.slow[1],
            t.slow[2],
            t.together,
            t.breath.0,
            t.breath.1,
            t.breath.2,
            by.iter().map(|v| format!("{:.0}", median(v))).collect::<Vec<_>>().join(" "),
            t.places.iter().map(|p| format!("{p:.2}")).collect::<Vec<_>>().join(" ")
        );
    };
    for (d, dynamic) in DYNAMICS.iter().enumerate() {
        for (range, first) in s.scales {
            let path = std::path::Path::new(&dir).join(s.name).join(format!("{}.{dynamic}.{range}.aiff", s.prefix));
            let Some((x, sr)) = read_aiff(&path) else { continue };
            for (k, &(a, e)) in notes_in(&x, sr).iter().enumerate() {
                let midi = first + k as f32;
                if (midi as i32) % 3 != 0 {
                    continue;
                }
                let Some(m) = measure(&x, sr, a, e, midi) else { continue };
                show("REF", dynamic, midi, &m, &texture(&x, sr, a, e, m.f0, &m.partials));
                let secs = (e - a) as f32 / sr;
                let lead = (0.2 * sr) as usize;
                let mut y = vec![0.0f32; lead];
                y.extend(render(&[NoteSpec::new(0.0, secs, midi, velocities[d])], secs + 0.3, sr, v, &Touch { vibrato: 0.0, ..Touch::default() }));
                let end = lead + (secs * sr) as usize;
                if let Some(m) = measure(&y, sr, lead, end, midi) {
                    show("MOD", dynamic, midi, &m, &texture(&y, sr, lead, end, m.f0, &m.partials));
                }
            }
        }
    }
}

/// For the ear: recorded notes and the model's, the same notes side by side – real, model,
/// real, model … (both dry, the model as loud as the recording), one file per instrument:
/// six notes over its range, soft to loud
/// (KLANG_REF_DIR=<folder> KLANG_DIAG_WAV=<folder> [KLANG_REF_INSTRUMENT=horn]
/// cargo test --release -p klang-dsp blown_side_by_side -- --ignored).
#[test]
#[ignore]
fn blown_side_by_side() {
    let (Ok(dir), Ok(out)) = (std::env::var("KLANG_REF_DIR"), std::env::var("KLANG_DIAG_WAV")) else { return };
    let only = std::env::var("KLANG_REF_INSTRUMENT").ok();
    for s in SOURCES.iter().filter(|s| only.as_ref().map_or(true, |o| o == s.name)) {
        let (v, velocities) = voicing_for(s.name);
        // every recorded note: (dynamic, pitch, file, first and last sample)
        let mut have: Vec<(usize, f32, std::path::PathBuf, usize, usize)> = Vec::new();
        for (d, dynamic) in DYNAMICS.iter().enumerate() {
            for (range, first) in s.scales {
                let path = std::path::Path::new(&dir).join(s.name).join(format!("{}.{dynamic}.{range}.aiff", s.prefix));
                let Some((x, sr)) = read_aiff(&path) else { continue };
                for (k, &(a, e)) in notes_in(&x, sr).iter().enumerate() {
                    have.push((d, first + k as f32, path.clone(), a, e));
                }
            }
        }
        if have.is_empty() {
            continue;
        }
        let lo = have.iter().map(|h| h.1).fold(f32::MAX, f32::min);
        let hi = have.iter().map(|h| h.1).fold(f32::MIN, f32::max);
        let mut all: Vec<f32> = Vec::new();
        let mut rate = 44_100.0;
        // low mf, middle mf, high ff, upper middle mf, lower middle pp, top ff
        for (share, d) in [(0.12f32, 1usize), (0.4, 1), (0.6, 2), (0.75, 1), (0.3, 0), (0.92, 2)] {
            let want = (lo + share * (hi - lo)).round();
            let Some(h) = have.iter().filter(|h| h.0 == d).min_by(|a, b| (a.1 - want).abs().total_cmp(&(b.1 - want).abs())) else { continue };
            let Some((x, sr)) = read_aiff(&h.2) else { continue };
            rate = sr;
            let (a, e, midi) = (h.3, h.4, h.1);
            let from = a.saturating_sub((0.06 * sr) as usize);
            let to = e.min(a + (2.0 * sr) as usize);
            let mut real: Vec<f32> = x[from..to].to_vec();
            let fade = (0.1 * sr) as usize;
            let n = real.len();
            for (i, s) in real.iter_mut().enumerate() {
                *s *= ((n - i) as f32 / fade as f32).min(1.0);
            }
            let secs = ((to - a) as f32 / sr - 0.1).max(0.3);
            let mut model = render(&[NoteSpec::new(0.0, secs, midi, velocities[d])], secs + 0.3, sr, v, &Touch { vibrato: 0.0, ..Touch::default() });
            let gain = rms(&real[n / 3..2 * n / 3]) / rms(&model[n / 3..(2 * n / 3).min(model.len())]).max(1e-9);
            for s in model.iter_mut() {
                *s *= gain;
            }
            let gap = vec![0.0f32; (0.35 * sr) as usize];
            all.extend(&real);
            all.extend(&gap);
            all.extend(&model);
            all.extend(&gap);
            all.extend(&gap);
        }
        let peak = all.iter().fold(1e-6f32, |m, s| m.max(s.abs()));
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
        for s in &all {
            w.extend_from_slice(&((s * 0.7 / peak * 32_767.0) as i16).to_le_bytes());
        }
        std::fs::write(format!("{out}/echt-und-modell-{}.wav", s.name), w).unwrap();
    }
}
