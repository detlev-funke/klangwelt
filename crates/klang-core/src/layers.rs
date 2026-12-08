//! Chord layers: a track that plays the chords of another track (the chord track) in its own
//! way – the whole chord, only the bass, the top voice, the inner voices, or broken up as an
//! arpeggio – octaves higher or lower, its voices with a coloratura if wanted (a grace note, a
//! mordent, a turn, a trill, or a run into the next chord). So several instruments play the
//! harmony together, each its part of it.
//!
//! A layer track's notes are written from the chord track: whenever its chords or the layer's
//! settings change, the session writes them anew in the same undo step ([`watch`] before a
//! command, [`follow`] after it). Notes changed by hand on a layer track stay until the chords
//! change again.

use crate::command::{apply, ClipPatch, Command, CoreError};
use crate::model::{Clip, ClipSource, Id, Note, Project, Track};
use klang_i18n::tr;
use serde::{Deserialize, Serialize};

/// What a layer plays of every chord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayerRole {
    /// The whole chord, as written.
    #[default]
    Chord,
    /// Its lowest note.
    Bass,
    /// Its highest note.
    Top,
    /// The notes between the lowest and the highest.
    Inner,
    /// Its notes one after another, up and down again (one every `step` beats).
    Arpeggio,
}

/// A coloratura for the voices of a layer (for the whole chord: its top voice).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ornament {
    #[default]
    None,
    /// The step above, short, on the beat – then the note.
    Grace,
    /// Note, the step above, note (a quick flick at the start).
    Mordent,
    /// The step above, the note, the step below, the note.
    Turn,
    /// Note and the step above, quickly in turn – then the note held.
    Trill,
    /// The note held, then stepwise up or down into the voice's note of the next chord.
    Run,
}

/// The settings of a chord layer (`of` = 0: the track is none).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChordLayer {
    /// The chord track whose chords this track plays.
    pub of: Id,
    pub role: LayerRole,
    /// Octaves up (+) or down (−) from the chords as written, −3 … +3.
    pub octave: i8,
    pub ornament: Ornament,
    /// Arpeggio: one note every `step` beats (0.5 = eighths).
    pub step: f64,
}

impl Default for ChordLayer {
    fn default() -> Self {
        Self { of: Id::NEW, role: LayerRole::Chord, octave: 0, ornament: Ornament::None, step: 0.5 }
    }
}

impl ChordLayer {
    /// The track is no layer.
    pub fn is_none(&self) -> bool {
        self.of == Id::NEW
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if !(-3..=3).contains(&self.octave) {
            return Err(tr!("A layer goes at most three octaves up or down"));
        }
        if !self.step.is_finite() || !(1.0 / 16.0..=4.0).contains(&self.step) {
            return Err(tr!("Arpeggio step must be between 1/16 and 4 beats"));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- Chords of the chord track

/// One chord of the chord track: its notes (by pitch), where it begins and ends (beats in
/// its clip).
#[derive(Clone, Debug)]
struct Unit {
    start: f64,
    end: f64,
    notes: Vec<Note>,
}

/// The chords of a clip: notes with the same chord number – notes without one, those that
/// begin together – by time.
fn units(notes: &[Note]) -> Vec<Unit> {
    let mut sorted: Vec<&Note> = notes.iter().collect();
    sorted.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats).then(a.pitch.cmp(&b.pitch)));
    let mut out: Vec<(u32, Unit)> = Vec::new();
    for n in sorted {
        let found = out.iter_mut().rev().find(|(id, u)| if n.chord != 0 { *id == n.chord } else { *id == 0 && (u.start - n.start_beats).abs() < 1e-3 });
        match found {
            Some((_, u)) => {
                u.end = u.end.max(n.start_beats + n.length_beats);
                if !u.notes.iter().any(|m| m.pitch == n.pitch) {
                    u.notes.push(n.clone());
                }
            }
            None => out.push((n.chord, Unit { start: n.start_beats, end: n.start_beats + n.length_beats, notes: vec![n.clone()] })),
        }
    }
    let mut out: Vec<Unit> = out.into_iter().map(|(_, mut u)| {
        u.notes.sort_by_key(|n| n.pitch);
        u
    }).collect();
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// The voices a role takes of a chord (by pitch).
fn voices(role: LayerRole, notes: &[Note]) -> Vec<Note> {
    let n = notes.len();
    match role {
        LayerRole::Chord | LayerRole::Arpeggio => notes.to_vec(),
        LayerRole::Bass => notes.first().cloned().into_iter().collect(),
        LayerRole::Top => notes.last().cloned().into_iter().collect(),
        LayerRole::Inner if n > 2 => notes[1..n - 1].to_vec(),
        LayerRole::Inner => Vec::new(),
    }
}

// ---------------------------------------------------------------- Scale steps

/// Pitch classes of the key: the major scale (or its relative minor) holding most of the
/// chords' sound.
fn key_scale<'a>(notes: impl Iterator<Item = &'a Note>) -> [bool; 12] {
    let mut weight = [0.0f64; 12];
    for n in notes {
        weight[(n.pitch % 12) as usize] += n.length_beats.max(0.0);
    }
    const MAJOR: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
    let best = (0..12).max_by(|&a, &b| {
        let w = |t: usize| MAJOR.iter().map(|d| weight[(t + d) % 12]).sum::<f64>();
        w(a).total_cmp(&w(b)).then(b.cmp(&a))
    });
    let mut s = [false; 12];
    for d in MAJOR {
        s[(best.unwrap_or(0) + d) % 12] = true;
    }
    s
}

/// The scale under a chord: the key's, its own altered notes in place of the plain ones (G♯
/// for G under E major in A minor, B♭ for B under C7).
fn local_scale(key: &[bool; 12], chord: &[Note]) -> [bool; 12] {
    let mut s = *key;
    let pcs: Vec<usize> = chord.iter().map(|n| (n.pitch % 12) as usize).collect();
    for &c in &pcs {
        if s[c] {
            continue;
        }
        s[c] = true;
        let (below, above, above2) = ((c + 11) % 12, (c + 1) % 12, (c + 2) % 12);
        // a flat (B♭ next to B–C) replaces the note above, a sharp the one below
        let flat = s[above] && s[above2] && !pcs.contains(&above);
        if flat {
            s[above] = false;
        } else if s[below] && !pcs.contains(&below) {
            s[below] = false;
        }
    }
    s
}

fn step_up(scale: &[bool; 12], p: i32) -> i32 {
    (p + 1..=p + 3).find(|q| scale[q.rem_euclid(12) as usize]).unwrap_or(p + 2)
}

fn step_down(scale: &[bool; 12], p: i32) -> i32 {
    (p - 3..=p - 1).rev().find(|q| scale[q.rem_euclid(12) as usize]).unwrap_or(p - 1)
}

/// Scale notes from `from` towards `to` (both left out), at most `max` – the last ones before `to`.
fn scale_path(scale: &[bool; 12], from: i32, to: i32, max: usize) -> Vec<i32> {
    let mut path = Vec::new();
    let mut p = from;
    loop {
        p = if to > from { step_up(scale, p) } else { step_down(scale, p) };
        if (to > from && p >= to) || (to < from && p <= to) || path.len() > 24 {
            break;
        }
        path.push(p);
    }
    let skip = path.len().saturating_sub(max);
    path.split_off(skip)
}

// ---------------------------------------------------------------- Writing a layer

/// 32nd and 16th note in beats.
const FAST: f64 = 0.125;
const SIXTEENTH: f64 = 0.25;

fn soft(v: u8) -> u8 {
    ((v as f32 * 0.85).round() as u8).clamp(1, 127)
}

/// Pushes a note if its pitch is in range.
fn push(out: &mut Vec<Note>, like: &Note, pitch: i32, start: f64, len: f64, velocity: u8) {
    if (0..=127).contains(&pitch) && len > 1e-6 {
        out.push(Note { pitch: pitch as u8, start_beats: start, length_beats: len, velocity, chord: 0, ..like.clone() });
    }
}

/// One voice of a chord, with its coloratura: `pitch` as it sounds in the layer, `next` the
/// voice's pitch in the next chord (for a run) and where that chord begins.
fn voice(out: &mut Vec<Note>, n: &Note, pitch: i32, ornament: Ornament, scale: &[bool; 12], next: Option<(i32, f64)>) {
    let (s, len, v) = (n.start_beats, n.length_beats, n.velocity);
    let up = step_up(scale, pitch);
    let down = step_down(scale, pitch);
    match ornament {
        Ornament::Grace if len >= 3.0 * FAST => {
            push(out, n, up, s, FAST, soft(v));
            push(out, n, pitch, s + FAST, len - FAST, v);
        }
        Ornament::Mordent if len >= 4.0 * FAST => {
            push(out, n, pitch, s, FAST, v);
            push(out, n, up, s + FAST, FAST, soft(v));
            push(out, n, pitch, s + 2.0 * FAST, len - 2.0 * FAST, v);
        }
        Ornament::Turn if len >= 4.0 * FAST => {
            let d = if len >= 4.0 * SIXTEENTH { SIXTEENTH } else { FAST };
            push(out, n, up, s, d, soft(v));
            push(out, n, pitch, s + d, d, soft(v));
            push(out, n, down, s + 2.0 * d, d, soft(v));
            push(out, n, pitch, s + 3.0 * d, len - 3.0 * d, v);
        }
        Ornament::Trill if len >= 4.0 * FAST => {
            // from the step above, an even number of strokes over half the note (at most two beats)
            let strokes = (((len * 0.5).min(2.0) / FAST).floor() as usize).max(2) & !1;
            for i in 0..strokes {
                push(out, n, if i % 2 == 0 { up } else { pitch }, s + i as f64 * FAST, FAST, if i == 0 { v } else { soft(v) });
            }
            let held = s + strokes as f64 * FAST;
            push(out, n, pitch, held, s + len - held, v);
        }
        Ornament::Run => {
            let (path, until) = match next {
                Some((to, at)) if to == pitch => (vec![up], at),
                Some((to, at)) => (scale_path(scale, pitch, to, 4), at),
                None => (Vec::new(), s + len),
            };
            // the run takes the end of the chord, up to the next one; the note keeps at least a sixteenth
            let room = ((until - s - SIXTEENTH) / SIXTEENTH + 1e-9).floor().max(0.0) as usize;
            let k = path.len().min(room);
            let path = &path[path.len() - k..];
            let run_at = until - k as f64 * SIXTEENTH;
            push(out, n, pitch, s, if k > 0 { run_at - s } else { len }, v);
            for (i, &p) in path.iter().enumerate() {
                push(out, n, p, run_at + i as f64 * SIXTEENTH, SIXTEENTH * 0.95, soft(v));
            }
        }
        _ => push(out, n, pitch, s, len, v),
    }
}

/// The layer's notes for the chords of one clip (`next_first`: the first chord after the
/// clip, for a run across its end). `shift`: semitones from the chords as written to the
/// layer's notes.
fn layer_notes(layer: &ChordLayer, chords: &[Unit], next_first: Option<&Unit>, scale: &[bool; 12], shift: i32) -> Vec<Note> {
    let mut out = Vec::new();
    let shift = shift + 12 * layer.octave as i32;
    for (i, u) in chords.iter().enumerate() {
        let local = local_scale(scale, &u.notes);
        let vs = voices(layer.role, &u.notes);
        if vs.is_empty() {
            continue;
        }
        if layer.role == LayerRole::Arpeggio {
            // up and down again (with two notes: in turn), the first one a little stronger
            let n = vs.len();
            let order: Vec<usize> = if n >= 3 { (0..n).chain((1..n - 1).rev()).collect() } else { (0..n).collect() };
            let step = layer.step.max(1.0 / 16.0);
            let mut t = u.start;
            let mut k = 0;
            while t < u.end - 1e-6 {
                let src = &vs[order[k % order.len()]];
                let len = (step * 0.95).min(u.end - t);
                push(&mut out, src, src.pitch as i32 + shift, t, len, if k == 0 { src.velocity } else { soft(src.velocity) });
                k += 1;
                t = u.start + k as f64 * step;
            }
            continue;
        }
        let next = chords.get(i + 1).or(if i + 1 == chords.len() { next_first } else { None });
        // the next chord's notes for the same voices, only when it follows right on
        let next = next.filter(|nx| nx.start - u.end < 0.5);
        let next_vs = next.map(|nx| voices(layer.role, &nx.notes)).unwrap_or_default();
        let next_at = next.map_or(u.end, |nx| nx.start);
        let top = vs.len() - 1;
        for (j, n) in vs.iter().enumerate() {
            // the whole chord: the coloratura in its top voice only
            let ornament = if layer.role == LayerRole::Chord && j != top { Ornament::None } else { layer.ornament };
            let to = if next_vs.is_empty() {
                None
            } else if layer.role == LayerRole::Chord && j == top {
                next_vs.last().map(|m| (m.pitch as i32 + shift, next_at))
            } else {
                next_vs.get(j.min(next_vs.len() - 1)).map(|m| (m.pitch as i32 + shift, next_at))
            };
            voice(&mut out, n, n.pitch as i32 + shift, ornament, &local, to);
        }
    }
    out.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats).then(a.pitch.cmp(&b.pitch)));
    out
}

/// The note clips a layer track should have: one per note clip of the chord track, at the
/// same place, with the layer's notes.
pub fn derive(layer: &ChordLayer, chords: &Track) -> Vec<Clip> {
    let mut clips: Vec<&Clip> = chords.clips.iter().filter(|c| matches!(c.source, ClipSource::Notes { .. })).collect();
    clips.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    let all = clips.iter().flat_map(|c| -> &[Note] {
        match &c.source {
            ClipSource::Notes { notes, .. } => notes,
            _ => &[],
        }
    });
    let scale = key_scale(all);
    let shift = chords.pitch_semitones.round() as i32;
    let per_clip: Vec<Vec<Unit>> = clips
        .iter()
        .map(|c| match &c.source {
            ClipSource::Notes { notes, length_beats } => units(notes).into_iter().filter(|u| u.start < length_beats - 1e-6).collect(),
            _ => Vec::new(),
        })
        .collect();
    clips
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let ClipSource::Notes { length_beats, .. } = &c.source else { unreachable!("note clips only") };
            // the first chord of the next clip, in this clip's beats – when it follows right on
            let next_first = clips.get(i + 1).and_then(|nc| {
                per_clip[i + 1].first().map(|u| Unit { start: u.start + nc.start_beats - c.start_beats, end: u.end + nc.start_beats - c.start_beats, notes: u.notes.clone() })
            });
            let notes = layer_notes(layer, &per_clip[i], next_first.as_ref(), &scale, shift);
            Clip { id: Id::NEW, name: c.name.clone(), start_beats: c.start_beats, source: ClipSource::Notes { length_beats: *length_beats, notes } }
        })
        .collect()
}

/// Commands that give `track` the clips `want` – its note clips in order kept where they are
/// (same IDs), moved or given new notes, missing ones added, surplus ones removed.
fn sync(track: &Track, want: Vec<Clip>) -> Vec<Command> {
    let mut have: Vec<&Clip> = track.clips.iter().filter(|c| matches!(c.source, ClipSource::Notes { .. })).collect();
    have.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    let mut cmds = Vec::new();
    let wanted = want.len();
    for (i, w) in want.into_iter().enumerate() {
        match have.get(i) {
            Some(h) => {
                if (h.start_beats - w.start_beats).abs() > 1e-9 {
                    cmds.push(Command::SetClip { track_id: track.id, clip_id: h.id, patch: ClipPatch { start_beats: Some(w.start_beats), ..Default::default() } });
                }
                if h.source != w.source {
                    let ClipSource::Notes { length_beats, notes } = w.source else { unreachable!("note clips only") };
                    cmds.push(Command::SetClipNotes { track_id: track.id, clip_id: h.id, notes, length_beats: Some(length_beats) });
                }
            }
            None => cmds.push(Command::AddClip { track_id: track.id, clip: w }),
        }
    }
    for h in have.iter().skip(wanted) {
        cmds.push(Command::RemoveClip { track_id: track.id, clip_id: h.id });
    }
    cmds
}

// ---------------------------------------------------------------- Following the chords

/// What a layer track's notes came from before a command.
#[derive(Clone, Debug)]
enum Was {
    /// The track is added by the command.
    New,
    Before { layer: ChordLayer, clips: Vec<Clip>, pitch: f32 },
}

/// The layer tracks a command may concern, taken before it runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Watch(Vec<(Id, Was)>);

impl Watch {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        self.0.iter().map(|(id, _)| *id)
    }
}

/// Collects what a command changes that layers follow: the notes or clips of a track, its
/// pitch, a layer's settings, a new layer track.
fn sources(cmd: &Command, notes_of: &mut Vec<Id>, layers: &mut Vec<Id>, added: &mut Vec<Id>) {
    match cmd {
        Command::AddClip { track_id, .. } | Command::RemoveClip { track_id, .. } | Command::SetClip { track_id, .. } | Command::SetClipNotes { track_id, .. } => notes_of.push(*track_id),
        Command::SetTrack { track_id, patch } => {
            if patch.pitch_semitones.is_some() {
                notes_of.push(*track_id);
            }
            if patch.layer.is_some() {
                layers.push(*track_id);
            }
        }
        // a new layer without notes: written at once (one coming back by undo brings its own)
        Command::AddTrack { track, .. } if !track.layer.is_none() && track.clips.is_empty() => added.push(track.id),
        // a chord track coming back: its layers stay as they are
        Command::AddTrack { .. } | Command::RemoveTrack { .. } | Command::MoveTrack { .. } => {}
        Command::Batch { commands, .. } => {
            for c in commands {
                sources(c, notes_of, layers, added);
            }
        }
        Command::SetProject { .. } | Command::AddGroup { .. } | Command::RemoveGroup { .. } | Command::SetGroup { .. } => {}
    }
}

/// Before a command (its IDs assigned): the layer tracks whose notes it may change.
pub(crate) fn watch(p: &Project, cmd: &Command) -> Watch {
    let (mut notes_of, mut layers, mut added) = (Vec::new(), Vec::new(), Vec::new());
    sources(cmd, &mut notes_of, &mut layers, &mut added);
    let mut w = Watch::default();
    for t in &p.tracks {
        if t.layer.is_none() || !(notes_of.contains(&t.layer.of) || layers.contains(&t.id)) {
            continue;
        }
        let src = p.track(t.layer.of);
        w.0.push((t.id, Was::Before { layer: t.layer, clips: src.map(|s| s.clips.clone()).unwrap_or_default(), pitch: src.map_or(0.0, |s| s.pitch_semitones) }));
    }
    for id in added {
        if !w.0.iter().any(|(t, _)| *t == id) {
            w.0.push((id, Was::New));
        }
    }
    w
}

/// After a command: the layer tracks it concerned whose chords or settings changed get their
/// notes written anew – applied here; returns that command and the one undoing it.
pub(crate) fn follow(p: &mut Project, watch: Watch) -> Result<Option<(Command, Command)>, CoreError> {
    let mut commands = Vec::new();
    for (id, was) in watch.0 {
        let Some(track) = p.track(id) else { continue };
        let layer = track.layer;
        if layer.is_none() || layer.of == id {
            continue;
        }
        // a layer of a layer plays nothing (no chains)
        let Some(src) = p.track(layer.of).filter(|s| s.layer.is_none()) else { continue };
        let changed = match &was {
            Was::New => true,
            Was::Before { layer: l, clips, pitch } => *l != layer || *clips != src.clips || *pitch != src.pitch_semitones,
        };
        if changed {
            commands.extend(sync(track, derive(&layer, src)));
        }
    }
    if commands.is_empty() {
        return Ok(None);
    }
    let mut cmd = Command::Batch { label: tr!("Layers follow the chords"), commands };
    cmd.assign_ids(p);
    let inverse = apply(p, cmd.clone())?;
    Ok(Some((cmd, inverse)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, TrackKind, TrackPatch};

    /// A chord of `pitches` at `start`, `len` beats (as the core writes chords: 98 % long).
    fn chord(id: u32, start: f64, len: f64, pitches: &[u8]) -> Vec<Note> {
        pitches.iter().enumerate().map(|(j, &p)| Note { chord: id, ..Note::new(p, start, len * 0.98, if j == 0 { 88 } else { 76 }) }).collect()
    }

    fn notes_clip(start: f64, len: f64, notes: Vec<Note>) -> Clip {
        Clip { id: Id::NEW, name: "Chords".into(), start_beats: start, source: ClipSource::Notes { length_beats: len, notes } }
    }

    fn notes_of(c: &Clip) -> &[Note] {
        match &c.source {
            ClipSource::Notes { notes, .. } => notes,
            _ => &[],
        }
    }

    /// C major, then G major (four beats each), in one clip.
    fn chord_track() -> Track {
        let mut t = Track::new(Id(1), "Chords", TrackKind::Instrument);
        let mut notes = chord(1, 0.0, 4.0, &[48, 52, 55, 60]);
        notes.extend(chord(2, 4.0, 4.0, &[43, 50, 55, 59]));
        t.clips.push(notes_clip(0.0, 8.0, notes));
        t
    }

    fn layer(role: LayerRole, octave: i8, ornament: Ornament) -> ChordLayer {
        ChordLayer { of: Id(1), role, octave, ornament, step: 0.5 }
    }

    fn pitches(notes: &[Note]) -> Vec<u8> {
        notes.iter().map(|n| n.pitch).collect()
    }

    #[test]
    fn roles_take_their_part_of_every_chord() {
        let src = chord_track();
        let one = |l: ChordLayer| derive(&l, &src);
        let bass = one(layer(LayerRole::Bass, -1, Ornament::None));
        assert_eq!(bass.len(), 1);
        assert_eq!(pitches(notes_of(&bass[0])), [36, 31]);
        assert_eq!(bass[0].start_beats, 0.0);
        assert_eq!(pitches(notes_of(&one(layer(LayerRole::Top, 1, Ornament::None))[0])), [72, 71]);
        assert_eq!(pitches(notes_of(&one(layer(LayerRole::Inner, 0, Ornament::None))[0])), [52, 55, 50, 55]);
        let whole = one(layer(LayerRole::Chord, 0, Ornament::None));
        assert_eq!(notes_of(&whole[0]).len(), 8);
        assert!(notes_of(&whole[0]).iter().all(|n| n.chord == 0), "the layer's notes are no chord units of their own");
        // arpeggio in quarters: up and down again – four notes per chord
        let arp = one(ChordLayer { step: 1.0, ..layer(LayerRole::Arpeggio, 0, Ornament::None) });
        assert_eq!(pitches(notes_of(&arp[0])), [48, 52, 55, 60, 43, 50, 55, 59]);
        let eighths = one(layer(LayerRole::Arpeggio, 0, Ornament::None));
        assert_eq!(&pitches(notes_of(&eighths[0]))[..8], [48, 52, 55, 60, 55, 52, 48, 52]);
        assert!(notes_of(&eighths[0]).iter().all(|n| n.length_beats <= 0.5));
    }

    #[test]
    fn coloraturas_in_the_scale_of_the_chords() {
        let src = chord_track();
        let top = |o: Ornament| notes_of(&derive(&layer(LayerRole::Top, 0, o), &src)[0]).to_vec();
        let at = |ns: &[Note]| ns.iter().map(|n| (n.pitch, n.start_beats)).collect::<Vec<_>>();
        // mordent: C, D, C held
        assert_eq!(at(&top(Ornament::Mordent))[..3], [(60, 0.0), (62, 0.125), (60, 0.25)]);
        // grace: D before C on the beat
        assert_eq!(at(&top(Ornament::Grace))[..2], [(62, 0.0), (60, 0.125)]);
        // turn: D C B C in sixteenths
        assert_eq!(pitches(&top(Ornament::Turn))[..4], [62, 60, 59, 60]);
        // trill: from above, ends on the note, held up to the next chord
        let tr = top(Ornament::Trill);
        let first: Vec<&Note> = tr.iter().filter(|n| n.start_beats < 4.0).collect();
        assert_eq!(first[0].pitch, 62);
        assert_eq!(first.last().unwrap().pitch, 60);
        assert!((first.last().unwrap().start_beats - 1.75).abs() < 1e-9, "over half the note (at most two beats), an even number of strokes");
        // run: C held, then down into B of the G chord – C to B is a step, nothing between
        let run = top(Ornament::Run);
        assert_eq!(pitches(&run), [60, 59]);
        // the bass runs from C down to G: B, A (the last ones before G) in the last beat
        let bass_run = notes_of(&derive(&layer(LayerRole::Bass, 0, Ornament::Run), &src)[0]).to_vec();
        assert_eq!(at(&bass_run)[..3], [(48, 0.0), (47, 3.5), (45, 3.75)]);
        assert_eq!(pitches(&bass_run), [48, 47, 45, 43]);
    }

    #[test]
    fn altered_notes_of_a_chord_take_the_place_of_the_plain_ones() {
        // A minor with E major: G sharp in place of G
        let key = key_scale([48u8, 52, 57, 60, 64, 69].iter().map(|&p| Note::new(p, 0.0, 1.0, 80)).collect::<Vec<_>>().iter());
        let e_major: Vec<Note> = [52u8, 56, 59].iter().map(|&p| Note::new(p, 0.0, 1.0, 80)).collect();
        let s = local_scale(&key, &e_major);
        assert_eq!(step_down(&s, 57), 56, "below A: G sharp");
        assert_eq!(step_up(&s, 53), 56, "above F: G sharp (augmented second)");
        // C7: B flat in place of B
        let c7: Vec<Note> = [48u8, 52, 55, 58].iter().map(|&p| Note::new(p, 0.0, 1.0, 80)).collect();
        let s = local_scale(&key, &c7);
        assert_eq!(step_up(&s, 57), 58);
        assert_eq!(step_down(&s, 60), 58);
    }

    #[test]
    fn layers_follow_their_chords_in_the_same_undo_step() {
        let mut s = Session::default();
        let src = chord_track();
        s.execute(Command::AddTrack { track: Track { id: Id::NEW, ..src }, index: None }, false).unwrap();
        let cid = s.project.tracks[0].id;
        let clip_id = s.project.tracks[0].clips[0].id;
        // a new layer: written at once, one step
        let mut bass = Track::new(Id::NEW, "Bass", TrackKind::Instrument);
        bass.layer = ChordLayer { of: cid, ..layer(LayerRole::Bass, -1, Ornament::None) };
        s.execute(Command::AddTrack { track: bass, index: None }, false).unwrap();
        let lid = s.project.tracks[1].id;
        let layer_notes = |s: &Session| pitches(notes_of(&s.project.track(lid).unwrap().clips[0]));
        assert_eq!(layer_notes(&s), [36, 31]);
        assert_eq!(s.undo_label(), Some("Add track"));
        // the chords change: the bass follows in the same step
        let mut notes = chord(1, 0.0, 4.0, &[45, 52, 57, 60]);
        notes.extend(chord(2, 4.0, 4.0, &[43, 50, 55, 59]));
        s.execute(Command::SetClipNotes { track_id: cid, clip_id, notes, length_beats: None }, false).unwrap();
        assert_eq!(layer_notes(&s), [33, 31]);
        assert_eq!(s.undo_label(), Some("Edit notes"));
        s.undo().unwrap();
        assert_eq!(layer_notes(&s), [36, 31], "undo brings back chords and bass together");
        s.redo().unwrap();
        assert_eq!(layer_notes(&s), [33, 31]);
        // the layer's settings: another octave
        s.execute(Command::SetTrack { track_id: lid, patch: TrackPatch { layer: Some(ChordLayer { octave: 0, ..s.project.track(lid).unwrap().layer }), ..Default::default() } }, false).unwrap();
        assert_eq!(layer_notes(&s), [45, 43]);
        assert_eq!(s.undo_label(), Some("Change the chord layer"));
        // a note changed by hand on the layer stays – until the chords change
        let lclip = s.project.track(lid).unwrap().clips[0].id;
        s.execute(Command::SetClipNotes { track_id: lid, clip_id: lclip, notes: vec![Note::new(40, 0.0, 8.0, 90)], length_beats: None }, false).unwrap();
        assert_eq!(layer_notes(&s), [40]);
        // a slider on the chord track changes no notes: the gesture is one step, the bass stays
        for (i, db) in [-1.0, -3.0].into_iter().enumerate() {
            s.execute(Command::SetTrack { track_id: cid, patch: TrackPatch { gain_db: Some(db), ..Default::default() } }, i > 0).unwrap();
        }
        assert_eq!(layer_notes(&s), [40]);
        s.undo().unwrap();
        assert_eq!(s.project.track(cid).unwrap().gain_db, 0.0);
        // a second clip of chords: the layer gets one too
        s.execute(Command::AddClip { track_id: cid, clip: notes_clip(8.0, 4.0, chord(1, 0.0, 4.0, &[41, 48, 53, 57])) }, false).unwrap();
        let l = s.project.track(lid).unwrap();
        assert_eq!(l.clips.len(), 2);
        assert_eq!(l.clips[0].id, lclip, "the layer's clip keeps its ID");
        assert_eq!((l.clips[1].start_beats, pitches(notes_of(&l.clips[1]))), (8.0, vec![41]));
        let ll = l.layer;
        // a layer of itself is refused
        let bad = Command::SetTrack { track_id: lid, patch: TrackPatch { layer: Some(ChordLayer { of: lid, ..ll }), ..Default::default() } };
        assert!(s.execute(bad, false).is_err());
        let too_far = Command::SetTrack { track_id: lid, patch: TrackPatch { layer: Some(ChordLayer { octave: 5, ..ll }), ..Default::default() } };
        assert!(s.execute(too_far, false).is_err());
    }

    #[test]
    fn a_layer_is_stored_only_when_there_is_one() {
        let t = Track::new(Id(3), "Pad", TrackKind::Instrument);
        let json = serde_json::to_string(&t).unwrap();
        assert!(!json.contains("layer"), "{json}");
        let mut l = t.clone();
        l.layer = ChordLayer { of: Id(1), role: LayerRole::Arpeggio, octave: -1, ornament: Ornament::Turn, step: 0.25 };
        let json = serde_json::to_string(&l).unwrap();
        assert!(json.contains(r#""layer":{"of":1,"role":"arpeggio","octave":-1,"ornament":"turn","step":0.25}"#), "{json}");
        let back: Track = serde_json::from_str(&json).unwrap();
        assert_eq!(back.layer, l.layer);
    }
}
