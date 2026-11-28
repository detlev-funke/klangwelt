//! An accompaniment for a melody: its key and chords that fit it.
//!
//! * [`melody_keys`] – key candidates of a single line. Long notes, notes on
//!   strong beats and the notes before rests count more; the last note pulls
//!   hard towards the tonic. The histogram is compared with the major and
//!   minor profiles (Krumhansl) like the whole piece's key, plus a few
//!   cadence hints. Also: notes outside the key, pentatonic lines, and the key
//!   window by window (modulations).
//! * [`harmonize`] – one chord per slot (a bar or half a bar). Every chord of
//!   the style's stock gets a fit per slot: melody notes on strong beats should
//!   be chord tones, short notes on weak beats may pass by. Between slots the
//!   functional rules of [`crate::harmony::suggest`] judge the step; the line
//!   opens and closes on the tonic (more so when the melody does), the
//!   dominant before the end, no unresolved secondary dominant last. A Viterbi
//!   search finds the best progression; per slot the next best chords are
//!   kept as alternatives.

use crate::harmony::{parse_roman, suggest, Chord, TimedPitch};
use crate::theory::Key;
use serde::{Deserialize, Serialize};

/// Weight of a note's onset in the bar: downbeat, half bar, beat, between beats.
fn metric(start: f64, beats_per_bar: f64) -> f64 {
    let bpb = beats_per_bar.max(1.0);
    let pos = start.rem_euclid(bpb);
    let near = |x: f64| (pos - x).abs() < 1e-3;
    if near(0.0) || near(bpb) {
        1.0
    } else if bpb >= 4.0 && (bpb as i64) % 2 == 0 && near(bpb / 2.0) {
        0.75
    } else if (pos - pos.round()).abs() < 1e-3 {
        0.6
    } else {
        0.35
    }
}

/// A key the melody may be in, with how well it fits (0…1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyCandidate {
    #[serde(flatten)]
    pub key: Key,
    pub fit: f32,
}

/// A stretch of bars in one key (1-based bars, `to` inclusive).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyWindow {
    pub from_bar: u32,
    pub to_bar: u32,
    pub key: Key,
}

/// What the melody's notes say about its key.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MelodyKeys {
    /// Best first (at most three).
    pub candidates: Vec<KeyCandidate>,
    /// At most five pitch classes carry the line.
    pub pentatonic: bool,
    /// Notes outside the best key (indices into the notes given).
    pub out_of_key: Vec<usize>,
    /// The key bar window by window – only when it changes.
    pub windows: Vec<KeyWindow>,
}

/// Weighted pitch-class histogram of a line.
fn histogram(notes: &[TimedPitch], bpb: f64) -> [f64; 12] {
    let mut h = [0.0f64; 12];
    let mut sorted: Vec<&TimedPitch> = notes.iter().collect();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
    for (i, n) in sorted.iter().enumerate() {
        let mut w = n.length.max(0.05) * (0.5 + metric(n.start, bpb));
        // a note before a rest (or the last one) ends a phrase
        let next = sorted.get(i + 1).map(|m| m.start).unwrap_or(f64::INFINITY);
        if next - (n.start + n.length) >= 0.9 {
            w *= 1.5;
        }
        h[(n.pitch % 12) as usize] += w;
    }
    if let Some(last) = sorted.last() {
        h[(last.pitch % 12) as usize] += 2.0 * last.length.max(0.5);
    }
    h
}

/// Notes of the scale (major, or minor with the leading tone).
pub fn in_scale(pc: u8, key: &Key) -> bool {
    let d = (pc + 12 - key.tonic % 12) % 12;
    if key.minor { [0, 2, 3, 5, 7, 8, 10, 11].contains(&d) } else { [0, 2, 4, 5, 7, 9, 11].contains(&d) }
}

fn rank_keys(h: &[f64; 12], last: Option<u8>, first: Option<u8>) -> Vec<KeyCandidate> {
    let mut all = Vec::with_capacity(24);
    for tonic in 0..12u8 {
        for minor in [false, true] {
            // the histogram turned so that this tonic is on 0, against the profile
            let mut one = [0.0; 12];
            for (i, v) in h.iter().enumerate() {
                one[(i + 12 - tonic as usize) % 12] = *v;
            }
            let mut fit = profile_fit(&one, minor);
            if last == Some(tonic) {
                fit += 0.12;
            }
            if first == Some(tonic) || first == Some((tonic + 7) % 12) {
                fit += 0.04;
            }
            all.push(KeyCandidate { key: Key { tonic, minor, confidence: fit }, fit });
        }
    }
    all.sort_by(|a, b| b.fit.total_cmp(&a.fit));
    all
}

/// Correlation of a histogram (tonic on 0) with the major or minor profile.
fn profile_fit(h: &[f64; 12], minor: bool) -> f32 {
    const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let p = if minor { &MINOR } else { &MAJOR };
    let (ma, mb) = (h.iter().sum::<f64>() / 12.0, p.iter().sum::<f64>() / 12.0);
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        let (x, y) = (h[i] - ma, p[i] - mb);
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da <= 0.0 || db <= 0.0 { 0.0 } else { (num / (da * db).sqrt()) as f32 }
}

/// Key candidates, pentatonic, notes outside the key and the key window by window.
pub fn melody_keys(notes: &[TimedPitch], beats_per_bar: f64) -> MelodyKeys {
    if notes.is_empty() {
        return MelodyKeys { candidates: Vec::new(), pentatonic: false, out_of_key: Vec::new(), windows: Vec::new() };
    }
    let bpb = beats_per_bar.max(1.0);
    let h = histogram(notes, bpb);
    let mut sorted: Vec<&TimedPitch> = notes.iter().collect();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
    let last = sorted.last().map(|n| n.pitch % 12);
    let first = sorted.first().map(|n| n.pitch % 12);
    let ranked = rank_keys(&h, last, first);
    let candidates: Vec<KeyCandidate> = ranked.iter().take(3).map(|c| KeyCandidate { key: c.key, fit: c.fit.clamp(0.0, 1.0) }).collect();
    let best = candidates[0].key;
    let max = h.iter().cloned().fold(0.0, f64::max);
    let carrying = h.iter().filter(|&&w| w >= 0.04 * max).count();
    let out_of_key = notes.iter().enumerate().filter(|(_, n)| !in_scale(n.pitch % 12, &best)).map(|(i, _)| i).collect();
    // windows of four bars: the key there (only reported when it changes)
    let window = 4.0 * bpb;
    let end = sorted.iter().map(|n| n.start + n.length).fold(0.0, f64::max);
    let mut windows: Vec<KeyWindow> = Vec::new();
    let mut from = (sorted[0].start / bpb).floor() * bpb;
    while from < end - 1e-9 {
        let bar0 = (from / bpb).round() as u32 + 1;
        let bar1 = ((from + window) / bpb).round() as u32;
        // a short rest of the line (under two bars) belongs to the window before it
        if end - from < 2.0 * bpb {
            if let Some(w) = windows.last_mut() {
                w.to_bar = bar1;
            }
            break;
        }
        let part: Vec<TimedPitch> = notes.iter().filter(|n| n.start >= from - 1e-9 && n.start < from + window - 1e-9).copied().collect();
        if part.len() >= 3 {
            let ranked = rank_keys(&histogram(&part, bpb), None, None);
            // another key only when it explains the window clearly better than the line's own
            let own = ranked.iter().find(|c| c.key.tonic == best.tonic && c.key.minor == best.minor).map(|c| c.fit).unwrap_or(f32::NEG_INFINITY);
            let k = match ranked.first() {
                Some(top) if top.fit - own > 0.15 => top.key,
                _ => best,
            };
            match windows.last_mut() {
                Some(w) if w.key.tonic == k.tonic && w.key.minor == k.minor => w.to_bar = bar1,
                _ => windows.push(KeyWindow { from_bar: bar0, to_bar: bar1, key: k }),
            }
        }
        from += window;
    }
    if windows.len() < 2 {
        windows.clear();
    }
    MelodyKeys { candidates, pentatonic: carrying <= 5, out_of_key, windows }
}

/// How rich the accompaniment gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Style {
    /// I, IV, V, vi – a folk song, a children's song
    #[default]
    Einfach,
    /// the pop loops: I, V, vi, IV, ii, iii
    Pop,
    /// chorale: every degree, the dominant seventh, secondary dominants
    Choral,
    /// seventh chords, ii–V, secondary dominants
    Jazz,
}

/// The chords a style draws from (scale degrees).
fn stock(style: Style, minor: bool) -> &'static [&'static str] {
    match (style, minor) {
        (Style::Einfach, false) => &["I", "IV", "V", "vi"],
        (Style::Einfach, true) => &["i", "iv", "V", "VI"],
        (Style::Pop, false) => &["I", "V", "vi", "IV", "ii", "iii"],
        (Style::Pop, true) => &["i", "VI", "III", "VII", "iv", "v"],
        (Style::Choral, false) => &["I", "ii", "iii", "IV", "V", "vi", "V7", "V7/V", "V7/vi", "V7/ii", "V7/IV"],
        (Style::Choral, true) => &["i", "ii°", "III", "iv", "V", "VI", "V7", "V7/iv", "V7/III", "VII"],
        (Style::Jazz, false) => &["Imaj7", "ii7", "iii7", "IVmaj7", "V7", "vi7", "viiø7", "V7/ii", "V7/V", "V7/vi"],
        (Style::Jazz, true) => &["i7", "iiø7", "IIImaj7", "iv7", "V7", "VImaj7", "VII7"],
    }
}

/// How well `chord` carries the melody notes in [start, start + length): 1 = every
/// weighty note a chord tone, below 0 = clashes; 0 for a slot without notes.
pub fn fit(melody: &[TimedPitch], chord: &Chord, start: f64, length: f64, beats_per_bar: f64) -> f32 {
    let pcs = chord.pcs();
    let (mut sum, mut total) = (0.0f64, 0.0f64);
    for n in melody {
        let a = n.start.max(start);
        let b = (n.start + n.length).min(start + length);
        if b <= a + 1e-9 {
            continue;
        }
        // a note held over from before counts like one on a weak beat
        let m = if n.start >= start - 1e-9 { metric(n.start, beats_per_bar) } else { 0.5 };
        let w = (b - a) * (0.4 + m);
        total += w;
        let pc = n.pitch % 12;
        if pcs.contains(&pc) {
            sum += if pc == chord.root { 1.1 * w } else { w };
        } else if m < 0.6 && n.length <= 0.5 + 1e-9 {
            sum -= 0.25 * w; // passing or neighbour note
        } else {
            sum -= w;
        }
    }
    if total <= 0.0 { 0.0 } else { (sum / total) as f32 }
}

/// One slot of the accompaniment.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub start: f64,
    pub length: f64,
    pub chord: Chord,
    pub fit: f32,
    /// The next best chords here (with their fit).
    pub alternatives: Vec<(Chord, f32)>,
}

const FIT_WEIGHT: f32 = 1.0;
const STEP_WEIGHT: f32 = 0.45;

fn same(a: &Chord, b: &Chord) -> bool {
    a.root == b.root && a.quality == b.quality
}

/// How good the step `a` → `b` is (0…1), from the rules of the circle of fifths.
fn step_score(key: &Key, a: &Chord, b: &Chord) -> f32 {
    if same(a, b) {
        return 0.4;
    }
    let s = suggest(key, std::slice::from_ref(a), 60);
    let best = s.iter().map(|x| x.score).fold(0.0f32, f32::max).max(1e-6);
    s.iter().find(|x| same(&x.info.chord, b)).map(|x| (x.score / best).clamp(0.0, 1.0)).unwrap_or(0.1)
}

/// Chords for a melody: one per slot of `slot` beats from `start` to `end` (beats).
pub fn harmonize(melody: &[TimedPitch], key: &Key, start: f64, end: f64, slot: f64, beats_per_bar: f64, style: Style) -> Vec<Slot> {
    let slot = slot.max(0.5);
    let n = (((end - start) / slot).ceil().max(1.0)) as usize;
    let romans: Vec<&str> = stock(style, key.minor).iter().copied().filter(|r| parse_roman(r, key).is_some()).collect();
    let chords: Vec<Chord> = romans.iter().filter_map(|r| parse_roman(r, key)).map(|c| Chord { bass: None, ..c }).collect();
    if chords.is_empty() {
        return Vec::new();
    }
    let k = chords.len();
    let tonic = 0usize; // the stock starts with the tonic
    let dominant = chords.iter().position(|c| (c.root + 12 - key.tonic % 12) % 12 == 7).unwrap_or(tonic);
    // a secondary dominant wants to resolve: not as the last chord
    let secondary: Vec<bool> = romans.iter().map(|r| r.contains('/')).collect();
    // a line that opens or closes on a tonic chord tone asks for the tonic there
    let tonic_pcs = chords[tonic].pcs();
    let inside: Vec<&TimedPitch> = melody.iter().filter(|m| m.start + m.length > start + 1e-9 && m.start < end - 1e-9).collect();
    let first = inside.iter().min_by(|a, b| a.start.total_cmp(&b.start)).map(|m| m.pitch % 12);
    let last = inside.iter().max_by(|a, b| (a.start + a.length).total_cmp(&(b.start + b.length)).then(a.start.total_cmp(&b.start))).map(|m| m.pitch % 12);
    let open_bonus = if first.is_some_and(|pc| tonic_pcs.contains(&pc)) { 0.6 } else { 0.3 };
    let close_bonus = if last.is_some_and(|pc| tonic_pcs.contains(&pc)) { 1.4 } else { 0.8 };
    let fits: Vec<Vec<f32>> = (0..n).map(|s| chords.iter().map(|c| fit(melody, c, start + s as f64 * slot, slot, beats_per_bar)).collect()).collect();
    let steps: Vec<Vec<f32>> = chords.iter().map(|a| chords.iter().map(|b| step_score(key, a, b)).collect()).collect();
    let local = |s: usize, c: usize| -> f32 {
        let mut v = FIT_WEIGHT * fits[s][c];
        if s == 0 && c == tonic {
            v += open_bonus;
        }
        if s + 1 == n && c == tonic {
            v += close_bonus;
        }
        if s + 1 == n && secondary[c] {
            v -= 0.6;
        }
        if n > 2 && s + 2 == n && c == dominant {
            v += 0.25;
        }
        v
    };
    // Viterbi
    let mut score = vec![vec![f32::NEG_INFINITY; k]; n];
    let mut from = vec![vec![0usize; k]; n];
    for c in 0..k {
        score[0][c] = local(0, c);
    }
    for s in 1..n {
        for c in 0..k {
            let (bp, bv) = (0..k).map(|p| (p, score[s - 1][p] + STEP_WEIGHT * steps[p][c])).max_by(|x, y| x.1.total_cmp(&y.1)).expect("stock not empty");
            score[s][c] = bv + local(s, c);
            from[s][c] = bp;
        }
    }
    let mut path = vec![0usize; n];
    path[n - 1] = (0..k).max_by(|&a, &b| score[n - 1][a].total_cmp(&score[n - 1][b])).expect("stock not empty");
    for s in (1..n).rev() {
        path[s - 1] = from[s][path[s]];
    }
    (0..n)
        .map(|s| {
            let c = path[s];
            let around = |x: usize| -> f32 {
                let mut v = local(s, x);
                if s > 0 {
                    v += STEP_WEIGHT * steps[path[s - 1]][x];
                }
                if s + 1 < n {
                    v += STEP_WEIGHT * steps[x][path[s + 1]];
                }
                v
            };
            let mut others: Vec<(usize, f32)> = (0..k).filter(|&x| x != c).map(|x| (x, around(x))).collect();
            others.sort_by(|a, b| b.1.total_cmp(&a.1));
            Slot {
                start: start + s as f64 * slot,
                length: slot,
                chord: chords[c],
                fit: fits[s][c],
                alternatives: others.iter().take(3).map(|&(x, _)| (chords[x], fits[s][x])).collect(),
            }
        })
        .collect()
}

/// Every chord of the style for one slot, best fit first (for a choice by hand).
pub fn fits_at(melody: &[TimedPitch], key: &Key, start: f64, length: f64, beats_per_bar: f64, style: Style) -> Vec<(Chord, f32)> {
    let mut v: Vec<(Chord, f32)> = stock(style, key.minor)
        .iter()
        .filter_map(|r| parse_roman(r, key))
        .map(|c| Chord { bass: None, ..c })
        .map(|c| (c, fit(melody, &c, start, length, beats_per_bar)))
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmony::describe;

    /// Notes as (pitch, length in beats), one after another.
    fn line(notes: &[(u8, f64)]) -> Vec<TimedPitch> {
        let mut t = 0.0;
        notes
            .iter()
            .map(|&(pitch, length)| {
                let n = TimedPitch { pitch, start: t, length };
                t += length;
                n
            })
            .collect()
    }

    /// "Alle meine Entchen" (C major): c d e f g g, a a a a g, a a a a g, f f f f e e, d d d d c
    fn entchen() -> Vec<TimedPitch> {
        line(&[
            (60, 0.5), (62, 0.5), (64, 0.5), (65, 0.5), (67, 1.0), (67, 1.0),
            (69, 0.5), (69, 0.5), (69, 0.5), (69, 0.5), (67, 2.0),
            (69, 0.5), (69, 0.5), (69, 0.5), (69, 0.5), (67, 2.0),
            (65, 0.5), (65, 0.5), (65, 0.5), (65, 0.5), (64, 1.0), (64, 1.0),
            (62, 0.5), (62, 0.5), (62, 0.5), (62, 0.5), (60, 2.0),
        ])
    }

    /// "Ode an die Freude" (D major), first phrase: fis fis g a a g fis e d d e fis fis e e
    fn freude() -> Vec<TimedPitch> {
        line(&[
            (66, 1.0), (66, 1.0), (67, 1.0), (69, 1.0), (69, 1.0), (67, 1.0), (66, 1.0), (64, 1.0),
            (62, 1.0), (62, 1.0), (64, 1.0), (66, 1.0), (66, 1.5), (64, 0.5), (64, 2.0),
            (66, 1.0), (66, 1.0), (67, 1.0), (69, 1.0), (69, 1.0), (67, 1.0), (66, 1.0), (64, 1.0),
            (62, 1.0), (62, 1.0), (64, 1.0), (66, 1.0), (64, 1.5), (62, 0.5), (62, 2.0),
        ])
    }

    fn names(slots: &[Slot], key: &Key) -> Vec<String> {
        slots.iter().map(|s| describe(&s.chord, key).roman).collect()
    }

    #[test]
    fn the_key_of_a_melody_comes_first_with_its_neighbours_behind() {
        let k = melody_keys(&entchen(), 4.0);
        assert_eq!((k.candidates[0].key.tonic, k.candidates[0].key.minor), (0, false), "{:?}", k.candidates);
        assert_eq!(k.candidates.len(), 3);
        assert!(k.out_of_key.is_empty());
        let d = melody_keys(&freude(), 4.0);
        assert_eq!((d.candidates[0].key.tonic, d.candidates[0].key.minor), (2, false), "{:?}", d.candidates);
        // a minor line ending on its tonic: A minor
        let a_minor = line(&[(69, 1.0), (71, 1.0), (72, 1.0), (74, 1.0), (76, 2.0), (74, 1.0), (72, 1.0), (71, 1.0), (68, 1.0), (69, 2.0)]);
        let m = melody_keys(&a_minor, 4.0);
        assert_eq!((m.candidates[0].key.tonic, m.candidates[0].key.minor), (9, true), "{:?}", m.candidates);
        // five notes only: pentatonic
        let penta = line(&[(60, 1.0), (62, 1.0), (64, 1.0), (67, 1.0), (69, 1.0), (67, 1.0), (64, 1.0), (62, 1.0), (60, 2.0)]);
        assert!(melody_keys(&penta, 4.0).pentatonic);
        assert!(!melody_keys(&entchen(), 4.0).pentatonic);
    }

    #[test]
    fn a_note_outside_the_key_and_a_modulation_are_found() {
        // C major for four bars, then G major (with F sharp) for four
        let mut notes = line(&[(60, 1.0), (64, 1.0), (67, 1.0), (64, 1.0), (65, 1.0), (69, 1.0), (67, 2.0), (64, 1.0), (62, 1.0), (60, 2.0), (64, 1.0), (67, 1.0), (72, 2.0)]);
        let g = line(&[(67, 1.0), (71, 1.0), (74, 1.0), (71, 1.0), (72, 1.0), (69, 1.0), (66, 2.0), (67, 1.0), (71, 1.0), (69, 1.0), (66, 1.0), (67, 4.0)]);
        notes.extend(g.into_iter().map(|n| TimedPitch { start: n.start + 16.0, ..n }));
        let k = melody_keys(&notes, 4.0);
        assert!(!k.out_of_key.is_empty(), "the F sharp is outside C major");
        assert_eq!(k.windows.len(), 2, "{:?}", k.windows);
        assert_eq!((k.windows[1].key.tonic, k.windows[1].from_bar), (7, 5));
    }

    #[test]
    fn a_simple_melody_gets_tonic_and_dominant() {
        let key = Key { tonic: 0, minor: false, confidence: 1.0 };
        let slots = harmonize(&entchen(), &key, 0.0, 20.0, 4.0, 4.0, Style::Einfach);
        let r = names(&slots, &key);
        assert_eq!(r.len(), 5);
        assert_eq!(r[0], "I");
        assert_eq!(r.last().map(String::as_str), Some("I"), "{r:?}");
        // half bars: under the four A's IV or vi, under the D's before the end V
        let half = names(&harmonize(&entchen(), &key, 0.0, 20.0, 2.0, 4.0, Style::Einfach), &key);
        assert!(["IV", "vi"].contains(&half[2].as_str()), "{half:?}");
        assert_eq!(half[8..], ["V".to_string(), "I".to_string()], "{half:?}");
        let mean = slots.iter().map(|s| s.fit).sum::<f32>() / slots.len() as f32;
        assert!(mean > 0.2, "the chords carry the melody: {:?}", slots.iter().map(|s| s.fit).collect::<Vec<_>>());
        assert_eq!(slots[1].alternatives.len(), 3);
    }

    #[test]
    fn ode_to_joy_ends_with_a_cadence_and_styles_differ() {
        let key = Key { tonic: 2, minor: false, confidence: 1.0 };
        let simple = names(&harmonize(&freude(), &key, 0.0, 32.0, 4.0, 4.0, Style::Einfach), &key);
        assert_eq!(simple[0], "I");
        assert_eq!(simple.last().map(String::as_str), Some("I"));
        // half bars: the dominant right before the closing tonic
        let half = names(&harmonize(&freude(), &key, 0.0, 32.0, 2.0, 4.0, Style::Einfach), &key);
        assert_eq!(half[half.len() - 2..], ["V".to_string(), "I".to_string()], "{half:?}");
        let jazz = names(&harmonize(&freude(), &key, 0.0, 32.0, 4.0, 4.0, Style::Jazz), &key);
        assert!(jazz.iter().any(|r| r.contains('⁷')), "{jazz:?}");
        assert!(jazz[0].starts_with('I') && jazz.last().is_some_and(|r| r.starts_with('I') && !r.starts_with("IV")), "{jazz:?}");
        // half-bar chords: twice as many
        assert_eq!(harmonize(&freude(), &key, 0.0, 32.0, 2.0, 4.0, Style::Pop).len(), 16);
        // the fit of a single slot: the F sharp-A of bar 1 fit D major better than G major
        let at = fits_at(&freude(), &key, 0.0, 4.0, 4.0, Style::Einfach);
        assert_eq!(describe(&at[0].0, &key).roman, "I", "{at:?}");
    }
}

