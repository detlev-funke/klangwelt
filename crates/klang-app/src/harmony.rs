//! Circle-of-fifths window and agent: key of the project, chord progression of a
//! track, continuations, cadences, previewing and writing chord progressions
//! (set in four parts, one undo step).

use crate::sound;
use crate::state::{lock, AppState, CmdResult, Snapshot};
use klang_core::{ChordLayer, Clip, ClipPatch, ClipSource, Command, Id, Instrument, InstrumentKind, LayerRole, Note, Project, Track, TrackKind, TrackPatch};
use klang_dsp::synth::NoteSpec;
use klang_dsp::util;
use klang_i18n::tr;
use klang_music::chordstats::{Follow, Rel, GROUPS};
use klang_music::chordstats::ChordStats;
use klang_music::accompany::{self, Style};
use klang_music::harmony::{self, CadencePath, CadenceTemplate, Category, Chord, ChordInfo, CircleCell, Suggestion, TimedPitch};
use klang_music::theory::{estimate_key_from_histogram, Key};
use serde::Serialize;

/// Track that chord progressions without an explicit target go to. Its name is
/// how core and UI find it: a new one is called "Chords" in the chosen language
/// ([`chord_track_name`]); older projects have "Akkorde".
pub const CHORD_TRACK: &str = "Akkorde";

/// Name of a new chord track (and its clips), in the chosen language.
pub fn chord_track_name() -> String {
    tr!("Chords")
}

/// Is this the chord track? Its German, English or current-language name.
pub fn is_chord_track(name: &str) -> bool {
    name == CHORD_TRACK || name == "Chords" || name == chord_track_name()
}
const MAX_CHORDS: usize = 128;

/// Sounds for chords under a melody – a pad and other soundscapes: identifier (stays
/// German like the presets), instrument, starting point in its character field and room,
/// distortion preset ("" = none, see [`sound::apply_distortion`]).
pub const HARMONY_SOUNDS: &[(&str, InstrumentKind, &str, &str, &str)] = &[
    ("pad", InstrumentKind::Synth, "Wärme", "Saal", ""),
    ("streicher", InstrumentKind::Synth, "Streicher", "Saal", ""),
    ("chor", InstrumentKind::Synth, "Chor", "Kirche", ""),
    ("ozean", InstrumentKind::Synth, "Ozean", "Weit", ""),
    ("nebel", InstrumentKind::Synth, "Nebel", "Kirche", ""),
    ("orgel", InstrumentKind::Organ, "Flöten", "Kirche", ""),
    ("zupf", InstrumentKind::Pluck, "Warm", "Studio", ""),
    ("lichtkranz", InstrumentKind::Synth, "Wärme", "Kirche", "Lichtkranz"),
    ("atem", InstrumentKind::Synth, "Streicher", "Weit", "Atmende Fläche"),
    ("fuzzwand", InstrumentKind::Synth, "Wärme", "Saal", "Fuzzwand"),
];

/// The instrument of a harmony sound (see [`HARMONY_SOUNDS`]).
pub fn harmony_sound(name: &str) -> CmdResult<Instrument> {
    let (_, kind, charakter, raum, distortion) = HARMONY_SOUNDS
        .iter()
        .find(|s| s.0.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| tr!("No harmony sound \"{name}\" (available: {list})", name = name, list = HARMONY_SOUNDS.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")))?;
    let mut inst = sound::default_instrument(*kind);
    let (x, y) = sound::field_preset(*kind, "charakter", charakter)?;
    sound::apply_field(&mut inst, "charakter", x, y)?;
    let (x, y) = sound::field_preset(*kind, "raum", raum)?;
    sound::apply_field(&mut inst, "raum", x, y)?;
    if !distortion.is_empty() {
        sound::apply_distortion(&mut inst, distortion)?;
    }
    inst.preset = charakter.to_string();
    Ok(inst)
}

fn melodic(t: &Track) -> bool {
    t.kind == TrackKind::Instrument && sound::kind_of(t.instrument.as_ref()) != InstrumentKind::Drums
}

fn shift_of(t: &Track) -> i32 {
    if sound::transposes(t.instrument.as_ref()) { t.pitch_semitones.round() as i32 } else { 0 }
}

/// Sounding notes of a clip in project time (beats), transposed as played.
fn clip_pitches(t: &Track, c: &Clip) -> Vec<TimedPitch> {
    let shift = shift_of(t);
    let ClipSource::Notes { notes, length_beats } = &c.source else { return Vec::new() };
    notes
        .iter()
        .filter(|n| n.start_beats < *length_beats)
        .map(|n| TimedPitch {
            pitch: (n.pitch as i32 + shift).clamp(0, 127) as u8,
            start: c.start_beats + n.start_beats,
            length: n.length_beats.min(length_beats - n.start_beats),
        })
        .collect()
}

/// Key from all instrument tracks with pitch (duration-weighted).
pub fn project_key(p: &Project) -> Option<Key> {
    let mut hist = [0.0f64; 12];
    for t in p.tracks.iter().filter(|t| melodic(t) && !p.is_muted(t)) {
        for c in &t.clips {
            for n in clip_pitches(t, c) {
                hist[(n.pitch % 12) as usize] += n.length;
            }
        }
    }
    estimate_key_from_histogram(&hist)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    #[serde(flatten)]
    pub key: Key,
    /// Name for display, in the chosen language.
    pub name: String,
    /// "gewaehlt" (by hand), "geschaetzt" (from the notes) or "standard" (C major, no notes).
    pub source: &'static str,
}

/// KeyInfo for a key with origin ("gewaehlt", "geschaetzt", "standard").
pub fn key_info(key: Key, source: &'static str) -> KeyInfo {
    let key = Key { tonic: key.tonic % 12, minor: key.minor, confidence: key.confidence };
    KeyInfo { key, name: key.name(), source }
}

/// Key: chosen, otherwise estimated from the notes, otherwise C major.
pub fn resolve_key(st: &AppState, chosen: Option<Key>) -> CmdResult<KeyInfo> {
    let (key, source) = match chosen {
        Some(k) => (Key { tonic: k.tonic % 12, minor: k.minor, confidence: 1.0 }, "gewaehlt"),
        None => match project_key(&lock(&st.session)?.project) {
            Some(k) => (k, "geschaetzt"),
            None => (Key { tonic: 0, minor: false, confidence: 0.0 }, "standard"),
        },
    };
    Ok(KeyInfo { key, name: key.name(), source })
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placed {
    pub start_beats: f64,
    pub length_beats: f64,
    #[serde(flatten)]
    pub info: ChordInfo,
}

/// Chord progression of a track (or a clip); without a track, all instrument tracks
/// with pitch together – i.e. the harmony of the whole piece.
pub fn chords_in(st: &AppState, track_id: Option<Id>, clip_id: Option<Id>, key: &Key) -> CmdResult<Vec<Placed>> {
    let s = lock(&st.session)?;
    let p = &s.project;
    let mut notes = Vec::new();
    match track_id {
        Some(tid) => {
            let t = p.track(tid).ok_or_else(|| tr!("Track {id} not found", id = tid))?;
            if !melodic(t) {
                return Err(tr!("\"{name}\" is not a pitched instrument track", name = t.name));
            }
            for c in t.clips.iter().filter(|c| clip_id.is_none_or(|id| c.id == id)) {
                notes.extend(clip_pitches(t, c));
            }
        }
        None => {
            for t in p.tracks.iter().filter(|t| melodic(t) && !p.is_muted(t)) {
                for c in &t.clips {
                    notes.extend(clip_pitches(t, c));
                }
            }
        }
    }
    let window = (p.beats_per_bar as f64 / 2.0).max(1.0);
    Ok(harmony::detect_chords(&notes, window, Some(key))
        .into_iter()
        .map(|d| Placed { start_beats: d.start, length_beats: d.length, info: harmony::describe(&d.chord, key) })
        .collect())
}

/// Sets chords in four parts; `before` = the chord before (for the connection, not output).
fn voiced(chords: &[Chord], key: &Key, before: Option<Chord>) -> Vec<Vec<u8>> {
    match before {
        Some(b) => {
            let mut all = vec![b];
            all.extend_from_slice(chords);
            harmony::voice_progression(&all, Some(key), None).split_off(1)
        }
        None => harmony::voice_progression(chords, Some(key), None),
    }
}

/// The voices of chords as they would be written (sounding MIDI, bass first) – `before`: the
/// chord before them, for the connection. The Harmony Studio places them itself.
pub fn voicings(chords: &[Chord], key: &Key, before: Option<Chord>) -> CmdResult<Vec<Vec<u8>>> {
    if chords.len() > MAX_CHORDS {
        return Err(tr!("At most {max} chords at once", max = MAX_CHORDS));
    }
    Ok(voiced(chords, key, before))
}

/// Further sounds for chord layers, besides the [`HARMONY_SOUNDS`]: a bass, harp, harpsichord,
/// horn and woodwinds – identifier (stays German like the presets), instrument, starting points
/// in its character field and room.
pub const LAYER_SOUNDS: &[(&str, InstrumentKind, &str, &str)] = &[
    ("bass", InstrumentKind::Bass, "Finger", "Studio"),
    ("subbass", InstrumentKind::Bass, "Sub-Bass", "Studio"),
    ("harfe", InstrumentKind::Pluck, "Harfe", "Saal"),
    ("cembalo", InstrumentKind::Harpsichord, "8′", "Saal"),
    ("horn", InstrumentKind::Brass, "Horn", "Saal"),
    ("floete", InstrumentKind::Woodwind, "Flöte", "Saal"),
    ("klarinette", InstrumentKind::Woodwind, "Klarinette", "Saal"),
];

/// The instrument of a layer sound: one of [`LAYER_SOUNDS`] or of the [`HARMONY_SOUNDS`].
pub fn layer_sound(name: &str) -> CmdResult<Instrument> {
    let Some((_, kind, charakter, raum)) = LAYER_SOUNDS.iter().find(|s| s.0.eq_ignore_ascii_case(name.trim())) else {
        return harmony_sound(name);
    };
    let mut inst = sound::default_instrument(*kind);
    let (x, y) = sound::field_preset(*kind, "charakter", charakter)?;
    sound::apply_field(&mut inst, "charakter", x, y)?;
    let (x, y) = sound::field_preset(*kind, "raum", raum)?;
    sound::apply_field(&mut inst, "raum", x, y)?;
    inst.preset = charakter.to_string();
    Ok(inst)
}

/// A new chord layer: an instrument track in `sound_name` that plays `role` of the chords of
/// track `of`, `octave`s up or down – its notes written at once (see [`klang_core::layers`]),
/// right after the chord track and its other layers, in its group; one undo step.
pub fn add_layer(st: &AppState, of: Id, sound_name: &str, role: LayerRole, octave: i8, name: &str) -> CmdResult<Snapshot> {
    let inst = layer_sound(sound_name)?;
    let (index, group) = {
        let s = lock(&st.session)?;
        let p = &s.project;
        let src = p.track(of).ok_or_else(|| tr!("Track {id} not found", id = of))?;
        if !melodic(src) {
            return Err(tr!("\"{name}\" is not a pitched instrument track – chords can't go on drums", name = src.name));
        }
        if !src.layer.is_none() {
            return Err(tr!("A layer plays the chords of another track"));
        }
        let last = p.tracks.iter().rposition(|t| t.id == of || t.layer.of == of).unwrap_or(p.tracks.len());
        (last + 1, src.group)
    };
    let name = if name.trim().is_empty() { tr!("Chord layer") } else { name.trim().to_string() };
    let mut track = Track::new(Id::NEW, name, TrackKind::Instrument);
    track.instrument = Some(inst);
    track.gain_db = match role {
        LayerRole::Bass => -3.0,
        LayerRole::Top => -4.0,
        LayerRole::Arpeggio => -5.0,
        LayerRole::Inner => -6.0,
        LayerRole::Chord => -8.0,
    };
    track.group = group;
    track.layer = ChordLayer { of, role, octave: octave.clamp(-3, 3), ..ChordLayer::default() };
    let add = Command::AddTrack { track, index: Some(index) };
    st.execute(Command::Batch { label: tr!("Add chord layer"), commands: vec![add] }, false)
}

/// The sound of a chord track or layer: one of the harmony or layer sounds – one undo step.
pub fn set_layer_sound(st: &AppState, track_id: Id, sound_name: &str) -> CmdResult<Snapshot> {
    let inst = layer_sound(sound_name)?;
    {
        let s = lock(&st.session)?;
        let t = s.project.track(track_id).ok_or_else(|| tr!("Track {id} not found", id = track_id))?;
        if !melodic(t) {
            return Err(tr!("\"{name}\" is not a pitched instrument track – chords can't go on drums", name = t.name));
        }
    }
    st.execute(Command::SetTrack { track_id, patch: TrackPatch { instrument: Some(inst), ..Default::default() } }, false)
}

fn check_len(chords: &[Chord], bpc: f64) -> CmdResult<f64> {
    if chords.is_empty() {
        return Err(tr!("No chords given"));
    }
    if chords.len() > MAX_CHORDS {
        return Err(tr!("At most {max} chords at once", max = MAX_CHORDS));
    }
    if !(0.25..=32.0).contains(&bpc) {
        return Err(tr!("Duration per chord: 0.25 to 32 beats"));
    }
    Ok(bpc)
}

/// Plays a chord progression (sound of the track, otherwise plucked). Returns the duration in seconds.
pub fn preview(st: &AppState, track_id: Option<Id>, chords: &[Chord], key: &Key, beats_per_chord: f64, before: Option<Chord>) -> CmdResult<f32> {
    let bpc = check_len(chords, beats_per_chord)?;
    let track = match track_id {
        Some(id) => {
            let t = st.instrument_track(id)?;
            melodic(&t).then_some(t)
        }
        None => None,
    };
    let inst = track.as_ref().and_then(|t| t.instrument.clone()).unwrap_or_else(|| sound::default_instrument(InstrumentKind::Pluck));
    let shift = track.as_ref().map(|t| t.pitch_semitones).unwrap_or(0.0);
    let gain = track.as_ref().map(|t| util::db_to_gain(st.heard_gain_db(t))).unwrap_or(1.0);
    let engine = st.engine()?;
    let sr = engine.info().sample_rate as f32;
    let secs_per_chord = (bpc * 60.0 / st.tempo()) as f32;
    let mut notes = Vec::new();
    for (i, v) in voiced(chords, key, before).iter().enumerate() {
        for (j, &m) in v.iter().enumerate() {
            let vel = if j == 0 { 0.85 } else { 0.72 };
            // Pianissimo velocity staggered: slightly broken as if plucked
            let t0 = i as f32 * secs_per_chord + j as f32 * 0.012;
            notes.push(NoteSpec::new(t0, secs_per_chord * 0.96, m as f32 + shift, vel));
        }
    }
    let total = chords.len() as f32 * secs_per_chord + 1.2;
    let data = sound::render_instrument(Some(&inst), &notes, total, sr);
    let secs = data.len() as f32 / sr;
    engine.preview_send(data.into(), gain, sound::reverb_send(Some(&inst)));
    Ok(secs)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub track_id: Id,
    pub clip_id: Id,
    pub start_beats: f64,
    pub length_beats: f64,
    /// Voices set for each chord (MIDI, bass first).
    pub voicings: Vec<Vec<u8>>,
    /// Chord numbers of the written chords in the clip (`Note::chord`), in order.
    pub chord_ids: Vec<u32>,
}

/// Next free chord number in a list of notes.
fn next_chord_id(notes: &[Note]) -> u32 {
    notes.iter().map(|n| n.chord).max().unwrap_or(0) + 1
}

/// Notes from `rel` (beats in the clip) shifted back by `by`; notes across that point end there.
fn shifted_notes(notes: &[Note], rel: f64, by: f64) -> Vec<Note> {
    notes
        .iter()
        .map(|n| {
            if n.start_beats >= rel - 1e-9 {
                Note { start_beats: n.start_beats + by, ..n.clone() }
            } else if n.start_beats + n.length_beats > rel + 1e-9 {
                Note { length_beats: rel - n.start_beats, ..n.clone() }
            } else {
                n.clone()
            }
        })
        .collect()
}

/// Writes a chord progression as notes – into the track `track_id` or into the track
/// "Akkorde" (created if needed). If a note clip already lies there at
/// that position, the chords go into it (notes in the range are replaced),
/// otherwise a new clip is created.
///
/// With `insert`, room is made at that position in the target track only: its chords
/// from `start_beats` on move back by the length of the new ones (a clip that extends
/// across the position gets longer, its notes after it move along). The other tracks –
/// above all the melody the chords are for – stay where they are. Without `insert`,
/// the notes in the range of the target track are replaced.
///
/// `sound`: one of [`HARMONY_SOUNDS`] – the target track gets that instrument in the same
/// undo step (a new chord track starts with it); without one the track keeps its sound.
#[allow(clippy::too_many_arguments)]
pub fn write_mode(
    st: &AppState,
    track_id: Option<Id>,
    start_beats: f64,
    chords: &[Chord],
    key: &Key,
    beats_per_chord: f64,
    before: Option<Chord>,
    label: &str,
    insert: bool,
    sound: Option<&str>,
) -> CmdResult<(Snapshot, Written)> {
    let bpc = check_len(chords, beats_per_chord)?;
    let instrument = sound.map(harmony_sound).transpose()?;
    let start = start_beats.max(0.0);
    let len = chords.len() as f64 * bpc;
    let voicings = voiced(chords, key, before);
    let mut commands = Vec::new();
    let (cmd, written) = {
        let mut s = lock(&st.session)?;
        let p = &mut s.project;
        let target = match track_id {
            Some(id) => {
                let t = p.track(id).ok_or_else(|| tr!("Track {id} not found", id = id))?;
                if !melodic(t) {
                    return Err(tr!("\"{name}\" is not a pitched instrument track – chords can't go on drums", name = t.name));
                }
                Some(id)
            }
            None => p.tracks.iter().find(|t| is_chord_track(&t.name) && melodic(t)).map(|t| t.id),
        };
        let shift = target.and_then(|id| p.track(id)).map(shift_of).unwrap_or(0);
        if let (Some(id), Some(inst)) = (target, &instrument) {
            commands.push(Command::SetTrack { track_id: id, patch: TrackPatch { instrument: Some(inst.clone()), ..Default::default() } });
        }
        // Insert: make room in the target track – what follows there moves back
        let mut spanning: Option<(Id, Vec<Note>, f64)> = None;
        if insert {
            for t in p.tracks.iter().filter(|t| Some(t.id) == target) {
                for c in &t.clips {
                    let length = match &c.source {
                        ClipSource::Notes { length_beats, .. } => *length_beats,
                        _ => 0.0,
                    };
                    if c.start_beats >= start - 1e-9 {
                        commands.push(Command::SetClip { track_id: t.id, clip_id: c.id, patch: ClipPatch { start_beats: Some(c.start_beats + len), ..Default::default() } });
                    } else if let ClipSource::Notes { notes, .. } = &c.source {
                        let spans = c.start_beats + length > start + 1e-9;
                        // a clip that ends right there takes the chords too (it grows)
                        let ends_here = (c.start_beats + length - start).abs() < 1e-6;
                        if spans || ends_here {
                            let moved = shifted_notes(notes, start - c.start_beats, len);
                            if spanning.is_none() {
                                spanning = Some((c.id, moved, length + len));
                            } else if spans {
                                commands.push(Command::SetClipNotes { track_id: t.id, clip_id: c.id, notes: moved, length_beats: Some(length + len) });
                            }
                        }
                    }
                }
            }
        }
        // every chord becomes a unit of its own: chord numbers from `first` on
        let notes_at = |offset: f64, first: u32| -> Vec<Note> {
            voicings
                .iter()
                .enumerate()
                .flat_map(|(i, v)| {
                    v.iter().enumerate().map(move |(j, &m)| Note {
                        pitch: (m as i32 - shift).clamp(0, 127) as u8,
                        start_beats: offset + i as f64 * bpc,
                        length_beats: bpc * 0.98,
                        velocity: if j == 0 { 88 } else { 76 },
                        chord: first + i as u32,
                        ..Default::default()
                    })
                })
                .collect()
        };
        let ids = |first: u32| -> Vec<u32> { (0..voicings.len() as u32).map(|i| first + i).collect() };
        match target {
            // Insert into a clip that extends across the position: chords into the gap
            Some(tid) if spanning.is_some() => {
                let (cid, mut notes, new_len) = spanning.take().expect("geprüft");
                let t = p.track(tid).expect("geprüft");
                let rel = start - t.clips.iter().find(|c| c.id == cid).map(|c| c.start_beats).unwrap_or(start);
                let first = next_chord_id(&notes);
                notes.extend(notes_at(rel, first));
                notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats).then(a.pitch.cmp(&b.pitch)));
                let w = Written { track_id: tid, clip_id: cid, start_beats: start, length_beats: len, voicings: voicings.clone(), chord_ids: ids(first) };
                (Command::SetClipNotes { track_id: tid, clip_id: cid, notes, length_beats: Some(new_len) }, w)
            }
            // Insert without a clip at the position: its own clip in the gap
            Some(tid) if insert => {
                let clip = Clip { id: p.alloc_id(), name: chord_track_name(), start_beats: start, source: ClipSource::Notes { length_beats: len, notes: notes_at(0.0, 1) } };
                let w = Written { track_id: tid, clip_id: clip.id, start_beats: start, length_beats: len, voicings: voicings.clone(), chord_ids: ids(1) };
                (Command::AddClip { track_id: tid, clip }, w)
            }
            Some(tid) => {
                let t = p.track(tid).expect("geprüft");
                // the note clip at the position – or one that ends right there (it grows by the chords)
                let at = |end_ok: bool| {
                    t.clips.iter().find(move |c| match &c.source {
                        ClipSource::Notes { length_beats, .. } if end_ok => (c.start_beats + length_beats - start).abs() < 1e-6,
                        ClipSource::Notes { length_beats, .. } => c.start_beats <= start + 1e-9 && start < c.start_beats + length_beats - 1e-9,
                        _ => false,
                    })
                };
                let host = at(false).or_else(|| at(true));
                match host {
                    Some(c) => {
                        let ClipSource::Notes { length_beats, notes } = &c.source else { unreachable!() };
                        let rel = start - c.start_beats;
                        let mut kept: Vec<Note> = notes
                            .iter()
                            .filter(|n| !(n.start_beats < rel + len - 1e-9 && n.start_beats + n.length_beats > rel + 1e-9))
                            .cloned()
                            .collect();
                        let first = next_chord_id(notes);
                        kept.extend(notes_at(rel, first));
                        kept.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats).then(a.pitch.cmp(&b.pitch)));
                        let new_len = length_beats.max(rel + len);
                        let w = Written { track_id: tid, clip_id: c.id, start_beats: start, length_beats: len, voicings: voicings.clone(), chord_ids: ids(first) };
                        (Command::SetClipNotes { track_id: tid, clip_id: c.id, notes: kept, length_beats: Some(new_len) }, w)
                    }
                    None => {
                        let clip = Clip { id: p.alloc_id(), name: chord_track_name(), start_beats: start, source: ClipSource::Notes { length_beats: len, notes: notes_at(0.0, 1) } };
                        let w = Written { track_id: tid, clip_id: clip.id, start_beats: start, length_beats: len, voicings: voicings.clone(), chord_ids: ids(1) };
                        (Command::AddClip { track_id: tid, clip }, w)
                    }
                }
            }
            None => {
                let id = p.alloc_id();
                let mut track = Track::new(id, chord_track_name(), TrackKind::Instrument);
                track.instrument = Some(instrument.clone().unwrap_or_else(|| sound::default_instrument(InstrumentKind::Pluck)));
                track.gain_db = -4.0;
                let clip = Clip { id: p.alloc_id(), name: chord_track_name(), start_beats: start, source: ClipSource::Notes { length_beats: len, notes: notes_at(0.0, 1) } };
                let w = Written { track_id: id, clip_id: clip.id, start_beats: start, length_beats: len, voicings: voicings.clone(), chord_ids: ids(1) };
                track.clips.push(clip);
                (Command::AddTrack { track, index: None }, w)
            }
        }
    };
    commands.push(cmd);
    let snap = st.execute(Command::Batch { label: label.to_string(), commands }, false)?;
    Ok((snap, written))
}

/// Replaces chord `chord_id` of a note clip with `chord` (set anew in four parts, `before` =
/// the chord before it for the connection) – same place, length and number, one undo step.
pub fn replace_chord(st: &AppState, track_id: Id, clip_id: Id, chord_id: u32, chord: &Chord, key: &Key, before: Option<Chord>) -> CmdResult<Snapshot> {
    let cmd = {
        let s = lock(&st.session)?;
        let t = s.project.track(track_id).ok_or_else(|| tr!("Track {id} not found", id = track_id))?;
        if !melodic(t) {
            return Err(tr!("\"{name}\" is not a pitched instrument track – chords can't go on drums", name = t.name));
        }
        let c = t.clips.iter().find(|c| c.id == clip_id).ok_or_else(|| tr!("Clip {id} not found", id = clip_id))?;
        let ClipSource::Notes { notes, .. } = &c.source else { return Err(tr!("\"{name}\" is not a note clip", name = c.name)) };
        let group: Vec<&Note> = notes.iter().filter(|n| chord_id > 0 && n.chord == chord_id).collect();
        if group.is_empty() {
            return Err(tr!("Chord {id} not found in the clip", id = chord_id));
        }
        let start = group.iter().map(|n| n.start_beats).fold(f64::INFINITY, f64::min);
        let length = group.iter().map(|n| n.length_beats).fold(0.0, f64::max);
        let lowest = group.iter().min_by_key(|n| n.pitch).expect("not empty");
        let bass_vel = lowest.velocity;
        let upper_vel = group.iter().filter(|n| n.pitch != lowest.pitch).map(|n| n.velocity).max().unwrap_or(bass_vel);
        let shift = shift_of(t);
        let voicing = voiced(std::slice::from_ref(chord), key, before).into_iter().next().unwrap_or_default();
        let mut kept: Vec<Note> = notes.iter().filter(|n| n.chord != chord_id).cloned().collect();
        kept.extend(voicing.iter().enumerate().map(|(j, &m)| Note {
            pitch: (m as i32 - shift).clamp(0, 127) as u8,
            start_beats: start,
            length_beats: length,
            velocity: if j == 0 { bass_vel } else { upper_vel },
            chord: chord_id,
            ..Default::default()
        }));
        kept.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats).then(a.pitch.cmp(&b.pitch)));
        Command::SetClipNotes { track_id, clip_id, notes: kept, length_beats: None }
    };
    let name = klang_music::theory::display_name(&harmony::describe(chord, key).name);
    st.execute(Command::Batch { label: tr!("Chord replaced with {name}", name = name), commands: vec![cmd] }, false)
}

/// A chord of a note clip – notes with the same `Note::chord` – and its name.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChord {
    pub track_id: Id,
    pub clip_id: Id,
    pub chord_id: u32,
    /// Position in the project and length (beats), from the first start to the last end.
    pub start_beats: f64,
    pub length_beats: f64,
    /// Name, degree and function in the key – None if the notes form no chord.
    pub info: Option<ChordInfo>,
}

/// The chords (note groups) of every pitched instrument track, in time order per clip.
pub fn chord_groups(p: &Project, key: &Key) -> Vec<GroupChord> {
    let mut out = Vec::new();
    for t in p.tracks.iter().filter(|t| melodic(t)) {
        let shift = shift_of(t);
        for c in &t.clips {
            let ClipSource::Notes { notes, .. } = &c.source else { continue };
            let mut groups: std::collections::BTreeMap<u32, Vec<&Note>> = std::collections::BTreeMap::new();
            for n in notes.iter().filter(|n| n.chord > 0) {
                groups.entry(n.chord).or_default().push(n);
            }
            let mut found: Vec<GroupChord> = groups
                .into_iter()
                .map(|(id, g)| {
                    let start = g.iter().map(|n| n.start_beats).fold(f64::INFINITY, f64::min);
                    let end = g.iter().map(|n| n.start_beats + n.length_beats).fold(f64::NEG_INFINITY, f64::max);
                    let sounding = |n: &Note| (n.pitch as i32 + shift).clamp(0, 127) as u8;
                    let mut weights = [0.0f64; 12];
                    for n in &g {
                        weights[(sounding(n) % 12) as usize] += n.length_beats.max(0.01);
                    }
                    let bass = g.iter().map(|n| sounding(n)).min().map(|m| m % 12);
                    let info = harmony::identify(&weights, bass, Some(key)).map(|ch| harmony::describe(&ch, key));
                    GroupChord { track_id: t.id, clip_id: c.id, chord_id: id, start_beats: c.start_beats + start, length_beats: end - start, info }
                })
                .collect();
            found.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
            out.extend(found);
        }
    }
    out
}

// ------------------------------------------------------------------ Library

/// An example passage with title and composer.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExampleView {
    pub doc: u32,
    pub title: String,
    pub composer: String,
    pub bar: u32,
    pub start: f32,
    pub end: f32,
}

/// How often this continuation occurs in the library.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibFollow {
    pub share: f32,
    pub count: u32,
    pub total: u32,
    /// true: exactly this form; false: counted as a root chord (too little data for the exact form)
    pub exact: bool,
    pub examples: Vec<ExampleView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionView {
    #[serde(flatten)]
    pub suggestion: Suggestion,
    pub library: Option<LibFollow>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibSummary {
    pub name: String,
    /// Scores with a chord progression in this mode (major or minor) in the chosen group.
    pub scores: u32,
    /// Chosen group (0 = all, 1 = Baroque, 2 = Bach).
    pub group: usize,
    pub groups: Vec<GroupInfo>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupInfo {
    pub id: usize,
    pub key: &'static str,
    /// Display name (translated; the names in `GROUPS` are keys).
    pub label: String,
    pub scores: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestResult {
    pub suggestions: Vec<SuggestionView>,
    /// None: no library, or index without chord statistics.
    pub library: Option<LibSummary>,
    /// Note on why frequencies are missing.
    pub hint: Option<String>,
    /// The hint suggests re-indexing the library (index without chord statistics or without groups).
    pub reindex: bool,
    /// Multi-step paths from the last chord to the closings, best first.
    pub paths: Vec<PathView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathView {
    #[serde(flatten)]
    pub path: CadencePath,
    /// Share of each step among the continuations in the library (None: no data).
    pub shares: Option<Vec<Option<f32>>>,
}

/// Longest paths searched for the closing.
const PATH_STEPS: usize = 4;

/// Paths to the closing; with chord statistics, the frequency in the library counts
/// half (a step that half of the pieces take counts as full).
fn paths_for(key: &Key, chords: &[Chord], stats: Option<&ChordStats>) -> Vec<PathView> {
    let Some(stats) = stats else {
        return harmony::cadence_paths(key, chords, PATH_STEPS, &|_, _, s| s).into_iter().map(|path| PathView { path, shares: None }).collect();
    };
    let share = |a: &Chord, b: &Chord| stats.share(key.minor, Rel::of(a, key), Rel::of(b, key));
    let weight = |a: &Chord, b: &Chord, s: f32| 0.5 * s + 0.5 * (share(a, b).unwrap_or(0.0) * 2.0).min(1.0);
    let tonic = Chord::new(key.tonic, if key.minor { harmony::Quality::Minor } else { harmony::Quality::Major });
    let start = *chords.last().unwrap_or(&tonic);
    harmony::cadence_paths(key, chords, PATH_STEPS, &weight)
        .into_iter()
        .map(|path| {
            let mut prev = start;
            let shares = path
                .steps
                .iter()
                .map(|s| {
                    let v = share(&prev, &s.chord).map(|x| (x * 1000.0).round() / 1000.0);
                    prev = s.chord;
                    v
                })
                .collect();
            PathView { path, shares: Some(shares) }
        })
        .collect()
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Suggestions by functional harmony, supplemented by the frequencies from the
/// loaded library and by common continuations that no rule names.
pub fn suggest_with_library(st: &AppState, key: &Key, chords: &[Chord], group: usize) -> CmdResult<SuggestResult> {
    let base = harmony::suggest(key, chords, 12);
    let lib = lock(&st.library)?;
    let Some(lib) = lib.as_ref() else {
        return Ok(SuggestResult {
            suggestions: base.into_iter().map(|s| SuggestionView { suggestion: s, library: None }).collect(),
            library: None,
            hint: Some(tr!("No library loaded – the frequencies come from the music library.")),
            reindex: false,
            paths: paths_for(key, chords, None),
        });
    };
    if lib.index.chords().is_none() {
        return Ok(SuggestResult {
            suggestions: base.into_iter().map(|s| SuggestionView { suggestion: s, library: None }).collect(),
            library: None,
            hint: Some(tr!("The index has no chord statistics yet – reindex the library.")),
            reindex: true,
            paths: paths_for(key, chords, None),
        });
    }
    let mode = key.minor as usize;
    let groups: Vec<GroupInfo> = GROUPS
        .iter()
        .enumerate()
        .filter_map(|(id, (k, label))| {
            lib.index.chords_group(id).map(|s| GroupInfo { id, key: k, label: klang_i18n::translate(label), scores: s.scores[mode] })
        })
        .collect();
    // Group with too few pieces in this mode: fall back to all
    let mut hint = None;
    let mut reindex = false;
    let group = match groups.iter().find(|g| g.id == group) {
        Some(g) if g.scores >= 20 => group,
        Some(g) => {
            hint = Some(if key.minor {
                tr!("\"{group}\": only {n} minor-key pieces with a chord progression – showing all pieces.", group = g.label, n = g.scores)
            } else {
                tr!("\"{group}\": only {n} major-key pieces with a chord progression – showing all pieces.", group = g.label, n = g.scores)
            });
            0
        }
        None => {
            if group != 0 {
                hint = Some(tr!("This index doesn't know any groups yet (Baroque/Bach) – reindex the library."));
                reindex = true;
            }
            0
        }
    };
    let stats = lib.index.chords_group(group).or(lib.index.chords()).expect("geprüft");
    let name = lib.name.clone();
    let summary = LibSummary { name, scores: stats.scores[mode], group, groups };
    let view = |f: Follow| LibFollow {
        share: (f.share * 1000.0).round() / 1000.0,
        count: f.count,
        total: f.total,
        exact: f.exact,
        examples: f
            .examples
            .iter()
            .filter_map(|e| {
                let d = lib.index.doc(e.doc)?;
                Some(ExampleView { doc: e.doc, title: tidy(&d.title), composer: tidy(&d.composer), bar: e.bar, start: e.start, end: e.end })
            })
            .collect(),
    };
    let paths = paths_for(key, chords, Some(stats));
    let Some(prev) = chords.last() else {
        return Ok(SuggestResult { suggestions: base.into_iter().map(|s| SuggestionView { suggestion: s, library: None }).collect(), library: Some(summary), hint, reindex, paths });
    };
    let prev_rel = Rel::of(prev, key);
    let mut out: Vec<SuggestionView> = base
        .into_iter()
        .map(|s| {
            let f = stats.follow(key.minor, prev_rel, Rel::of(&s.info.chord, key)).map(&view);
            SuggestionView { suggestion: s, library: f }
        })
        .collect();
    // Common continuations that the rules do not name
    let mut extra = 0;
    for (rel, f) in stats.top_after(key.minor, prev_rel, 10) {
        let ch = rel.chord(key);
        let known = out.iter().any(|v| if f.exact { v.suggestion.info.chord == ch } else { v.suggestion.info.chord.same_harmony(&ch) });
        if known || ch == *prev || f.share < 0.02 || extra >= 5 {
            continue;
        }
        extra += 1;
        let pct = (f.share * 100.0).round();
        out.push(SuggestionView {
            suggestion: Suggestion {
                info: harmony::describe(&ch, key),
                score: ((0.2 + 0.6 * f.share) * 100.0).round() / 100.0,
                category: Category::Haeufig,
                reason: tr!("common in the library: {pct}% of continuations", pct = pct),
                to_key: None,
                mood: harmony::transition_mood(Some(prev), &ch, key),
            },
            library: Some(view(f)),
        });
    }
    Ok(SuggestResult { suggestions: out, library: Some(summary), hint, reindex, paths })
}

/// Plays an example passage from the library (all voices, tempo of the score).
pub fn play_example(st: &AppState, doc: u32, start: f64, end: f64) -> CmdResult<f32> {
    crate::library::play_range(st, doc, start, end.min(start + 32.0), None)
}

// ------------------------------------------------------------------ Tauri commands

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarmonyView {
    pub key: KeyInfo,
    pub circle: Vec<CircleCell>,
    pub cadences: Vec<CadenceTemplate>,
}

// ------------------------------------------------------------------ Timeline

/// A chord of the harmony track in the timeline: with the mood of the transition
/// from the chord before (as in the circle of fifths) and – if it breaks – the reason.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineChord {
    pub start_beats: f64,
    pub length_beats: f64,
    #[serde(flatten)]
    pub info: ChordInfo,
    pub mood: harmony::Mood,
    /// Harmonic break: "tonartfremd" or "Tritonus-Sprung"
    pub bruch: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarmonyLine {
    pub key: KeyInfo,
    pub chords: Vec<LineChord>,
    /// The chords of the note clips that are units of their own (`Note::chord`).
    pub groups: Vec<GroupChord>,
}

/// Chord progression of the whole piece (all instrument tracks with pitch) with mood and breaks.
pub fn line(st: &AppState, chosen: Option<Key>) -> CmdResult<HarmonyLine> {
    let info = resolve_key(st, chosen)?;
    let placed = chords_in(st, None, None, &info.key)?;
    let mut prev: Option<Chord> = None;
    let chords = placed
        .into_iter()
        .map(|p| {
            let ch = p.info.chord;
            let mood = harmony::transition_mood(prev.as_ref(), &ch, &info.key);
            let bruch = harmony::harmonic_break(prev.as_ref(), &ch, &info.key).map(klang_i18n::translate);
            prev = Some(ch);
            LineChord { start_beats: p.start_beats, length_beats: p.length_beats, info: p.info, mood, bruch }
        })
        .collect();
    let groups = chord_groups(&lock(&st.session)?.project, &info.key);
    Ok(HarmonyLine { key: info, chords, groups })
}

// ------------------------------------------------------------------ Accompaniment for a melody

/// The notes of a melody (a track or one of its clips) as sounding pitches, and the bar in beats.
fn melody_notes(st: &AppState, track_id: Id, clip_id: Option<Id>) -> CmdResult<(Vec<TimedPitch>, f64)> {
    let s = lock(&st.session)?;
    let p = &s.project;
    let t = p.track(track_id).ok_or_else(|| tr!("Track {id} not found", id = track_id))?;
    if !melodic(t) {
        return Err(tr!("\"{name}\" is not a pitched instrument track", name = t.name));
    }
    let notes: Vec<TimedPitch> = t.clips.iter().filter(|c| clip_id.is_none_or(|id| c.id == id)).flat_map(|c| clip_pitches(t, c)).collect();
    if notes.is_empty() {
        return Err(tr!("\"{name}\" has no notes to accompany", name = t.name));
    }
    Ok((notes, (p.beats_per_bar as f64).max(1.0)))
}

/// From the bar of the first note to the end of the bar of the last one (beats).
fn melody_span(notes: &[TimedPitch], bpb: f64) -> (f64, f64) {
    let first = notes.iter().map(|n| n.start).fold(f64::INFINITY, f64::min);
    let last = notes.iter().map(|n| n.start + n.length).fold(0.0, f64::max);
    let start = (first / bpb + 1e-6).floor() * bpb;
    let end = ((last / bpb - 1e-6).ceil() * bpb).max(start + bpb);
    (start, end)
}

/// A key the melody may be in.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MelodyKey {
    #[serde(flatten)]
    pub key: KeyInfo,
    /// How well the melody's notes fit the key (0…1).
    pub fit: f32,
}

/// Bars of the melody in one key (1-based, `to_bar` inclusive).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MelodyWindow {
    pub from_bar: u32,
    pub to_bar: u32,
    pub key: KeyInfo,
}

/// What a melody says about its key.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MelodyView {
    pub track_id: Id,
    pub notes: usize,
    /// From the bar of the first note to the end of the bar of the last one (beats).
    pub start_beats: f64,
    pub end_beats: f64,
    /// Key candidates, best first (at most three).
    pub keys: Vec<MelodyKey>,
    /// At most five pitch classes carry the line.
    pub pentatonic: bool,
    /// Notes outside the best key: how many, and their names (German, spelled in the key).
    pub out_of_key: usize,
    pub foreign: Vec<String>,
    /// The key bar window by window – only when the melody modulates.
    pub windows: Vec<MelodyWindow>,
}

/// Key candidates, notes outside the key, pentatonic and modulations of a melody.
pub fn melody_view(st: &AppState, track_id: Id, clip_id: Option<Id>) -> CmdResult<MelodyView> {
    let (notes, bpb) = melody_notes(st, track_id, clip_id)?;
    let k = accompany::melody_keys(&notes, bpb);
    let (start_beats, end_beats) = melody_span(&notes, bpb);
    let keys: Vec<MelodyKey> = k.candidates.iter().map(|c| MelodyKey { key: key_info(c.key, "geschaetzt"), fit: c.fit }).collect();
    let mut foreign: Vec<String> = Vec::new();
    if let Some(best) = k.candidates.first() {
        for &i in &k.out_of_key {
            let name = harmony::note_name_in(notes[i].pitch, &best.key);
            if !foreign.contains(&name) {
                foreign.push(name);
            }
        }
    }
    let windows = k.windows.iter().map(|w| MelodyWindow { from_bar: w.from_bar, to_bar: w.to_bar, key: key_info(w.key, "geschaetzt") }).collect();
    Ok(MelodyView { track_id, notes: notes.len(), start_beats, end_beats, keys, pentatonic: k.pentatonic, out_of_key: k.out_of_key.len(), foreign, windows })
}

/// A chord and how well it carries the melody: 1 = every weighty note a chord tone, below 0 = clashes.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FitChord {
    #[serde(flatten)]
    pub info: ChordInfo,
    pub fit: f32,
}

/// One chord of an accompaniment, with the next best ones for its place.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccompanySlot {
    pub start_beats: f64,
    pub length_beats: f64,
    #[serde(flatten)]
    pub info: ChordInfo,
    pub fit: f32,
    pub alternatives: Vec<FitChord>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Accompaniment {
    pub key: KeyInfo,
    pub style: Style,
    pub beats_per_chord: f64,
    pub slots: Vec<AccompanySlot>,
}

/// The key to accompany in: chosen, otherwise the melody's own.
fn accompany_key(notes: &[TimedPitch], bpb: f64, chosen: Option<Key>) -> KeyInfo {
    match chosen {
        Some(k) => key_info(Key { confidence: 1.0, ..k }, "gewaehlt"),
        None => accompany::melody_keys(notes, bpb)
            .candidates
            .first()
            .map(|c| key_info(c.key, "geschaetzt"))
            .unwrap_or_else(|| key_info(Key { tonic: 0, minor: false, confidence: 0.0 }, "standard")),
    }
}

/// Chords for a melody – one per `beats_per_chord` from the bar of its first note to the end
/// of its last: notes on strong beats become chord tones, the progression follows the circle of
/// fifths and closes with a cadence. Only a proposal; [`write_mode`] writes it.
pub fn accompany(st: &AppState, track_id: Id, clip_id: Option<Id>, chosen: Option<Key>, style: Style, beats_per_chord: f64) -> CmdResult<Accompaniment> {
    let (notes, bpb) = melody_notes(st, track_id, clip_id)?;
    if !(0.25..=32.0).contains(&beats_per_chord) {
        return Err(tr!("Duration per chord: 0.25 to 32 beats"));
    }
    let key = accompany_key(&notes, bpb, chosen);
    let (start, end) = melody_span(&notes, bpb);
    let n = ((end - start) / beats_per_chord.max(0.5) - 1e-9).ceil() as usize;
    if n > MAX_CHORDS {
        return Err(tr!("The melody needs {n} chords – at most {max} at once: pick one of its clips or longer chords", n = n, max = MAX_CHORDS));
    }
    let slots = accompany::harmonize(&notes, &key.key, start, end, beats_per_chord, bpb, style)
        .into_iter()
        .map(|s| AccompanySlot {
            start_beats: s.start,
            length_beats: s.length,
            info: harmony::describe(&s.chord, &key.key),
            fit: s.fit,
            alternatives: s.alternatives.iter().map(|(c, f)| FitChord { info: harmony::describe(c, &key.key), fit: *f }).collect(),
        })
        .collect();
    Ok(Accompaniment { key, style, beats_per_chord, slots })
}

/// Every chord of the style for one stretch of the melody, best fit first (for a choice by hand).
#[allow(clippy::too_many_arguments)]
pub fn melody_fit(st: &AppState, track_id: Id, clip_id: Option<Id>, key: &Key, style: Style, start_beats: f64, length_beats: f64) -> CmdResult<Vec<FitChord>> {
    let (notes, bpb) = melody_notes(st, track_id, clip_id)?;
    Ok(accompany::fits_at(&notes, key, start_beats, length_beats.max(0.25), bpb, style)
        .into_iter()
        .map(|(c, f)| FitChord { info: harmony::describe(&c, key), fit: f })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use klang_music::harmony::parse_chord;

    fn names(st: &AppState, key: &Key) -> Vec<(u32, f64, String)> {
        chord_groups(&lock(&st.session).unwrap().project, key)
            .into_iter()
            .map(|g| (g.chord_id, g.start_beats, g.info.map(|i| i.name).unwrap_or_default()))
            .collect()
    }

    #[test]
    fn written_chords_are_units_named_and_replaced_in_place() {
        let st = AppState::new();
        let key = Key { tonic: 0, minor: false, confidence: 1.0 };
        let chords: Vec<Chord> = ["C", "a", "F", "G7"].iter().map(|c| parse_chord(c, &key).expect("chord")).collect();
        let (_, w) = write_mode(&st, None, 0.0, &chords, &key, 4.0, None, "test", false, None).unwrap();
        assert_eq!(w.chord_ids, vec![1, 2, 3, 4]);
        assert_eq!(names(&st, &key), vec![(1, 0.0, "C".into()), (2, 4.0, "a".into()), (3, 8.0, "F".into()), (4, 12.0, "G7".into())]);
        // every note belongs to its chord
        let p = lock(&st.session).unwrap().project.clone();
        let ClipSource::Notes { notes, .. } = &p.track(w.track_id).unwrap().clips[0].source else { panic!() };
        assert!(notes.iter().all(|n| n.chord == 1 + (n.start_beats / 4.0) as u32), "{notes:?}");
        // writing over the last chord in the same clip: a new number, the old chord is gone
        let (_, w2) = write_mode(&st, Some(w.track_id), 12.0, &chords[..1], &key, 4.0, Some(chords[2]), "test", false, None).unwrap();
        assert_eq!((w2.clip_id, w2.chord_ids.clone()), (w.clip_id, vec![5]));
        assert_eq!(names(&st, &key).iter().map(|g| g.0).collect::<Vec<_>>(), vec![1, 2, 3, 5]);
        // right at the end of the clip: the clip grows, in both modes
        for (at, insert, id) in [(16.0, false, 6), (20.0, true, 7)] {
            let (_, w3) = write_mode(&st, Some(w.track_id), at, &chords[1..2], &key, 4.0, None, "test", insert, None).unwrap();
            assert_eq!((w3.clip_id, w3.chord_ids.clone()), (w.clip_id, vec![id]), "at {at}");
        }
        assert_eq!(lock(&st.session).unwrap().project.track(w.track_id).unwrap().clips.len(), 1);
        // replacing chord 2: same place, same number, one undo step with its name
        let snap = replace_chord(&st, w.track_id, w.clip_id, 2, &parse_chord("d", &key).unwrap(), &key, Some(chords[0])).unwrap();
        assert_eq!(names(&st, &key)[1], (2, 4.0, "d".into()));
        assert_eq!(lock(&st.session).unwrap().undo_label(), Some("Chord replaced with d"));
        drop(snap);
        assert!(replace_chord(&st, w.track_id, w.clip_id, 99, &chords[0], &key, None).is_err());
    }

    #[test]
    fn inserting_a_chord_makes_room_in_the_chord_track_only_the_melody_stays() {
        let st = AppState::new();
        let mel = entchen(&st);
        let melody = || lock(&st.session).unwrap().project.track(mel).unwrap().clips.clone();
        let before = melody();
        let key = Key { tonic: 0, minor: false, confidence: 1.0 };
        let chords: Vec<Chord> = ["C", "G", "F"].iter().map(|c| parse_chord(c, &key).expect("chord")).collect();
        let (_, w) = write_mode(&st, None, 4.0, &chords[..2], &key, 4.0, None, "test", false, None).unwrap();
        // F between C and G: G moves back by a bar, the melody doesn't move at all
        write_mode(&st, Some(w.track_id), 8.0, &chords[2..], &key, 4.0, Some(chords[0]), "test", true, None).unwrap();
        assert_eq!(names(&st, &key).iter().map(|g| (g.1, g.2.clone())).collect::<Vec<_>>(), vec![(4.0, "C".into()), (8.0, "F".into()), (12.0, "G".into())]);
        assert_eq!(serde_json::to_value(melody()).unwrap(), serde_json::to_value(before).unwrap());
    }

    #[test]
    fn chords_with_a_sound_give_the_chord_track_that_instrument_in_the_same_undo_step() {
        let st = AppState::new();
        entchen(&st);
        let key = Key { tonic: 0, minor: false, confidence: 1.0 };
        let chords: Vec<Chord> = ["C", "G"].iter().map(|c| parse_chord(c, &key).expect("chord")).collect();
        let inst = |id: Id| lock(&st.session).unwrap().project.track(id).unwrap().instrument.clone().unwrap();
        // a new chord track starts with the pad
        let (_, w) = write_mode(&st, None, 4.0, &chords, &key, 4.0, None, "test", false, Some("pad")).unwrap();
        let pad = inst(w.track_id);
        assert_eq!((pad.kind, pad.preset.as_str()), (InstrumentKind::Synth, "Wärme"));
        assert_eq!(pad, harmony_sound("PAD").unwrap());
        // an existing one gets the new sound – undoing the write takes both back
        write_mode(&st, Some(w.track_id), 4.0, &chords, &key, 4.0, None, "test", false, Some("orgel")).unwrap();
        assert_eq!(inst(w.track_id).kind, InstrumentKind::Organ);
        st.undo().unwrap();
        assert_eq!(inst(w.track_id), pad);
        // without a sound the track keeps its own; an unknown one changes nothing
        write_mode(&st, Some(w.track_id), 12.0, &chords, &key, 4.0, None, "test", false, None).unwrap();
        assert_eq!(inst(w.track_id), pad);
        let Err(err) = write_mode(&st, Some(w.track_id), 20.0, &chords, &key, 4.0, None, "test", false, Some("tuba")) else { panic!("unknown sound written") };
        assert!(err.contains("pad, streicher"), "{err}");
        assert!(HARMONY_SOUNDS.iter().all(|s| harmony_sound(s.0).is_ok()));
        // the soundscapes with a distortion bring it along; the plain ones have none
        assert_eq!(sound::distortion_of(Some(&harmony_sound("lichtkranz").unwrap())).art, 6);
        assert_eq!(sound::distortion_of(Some(&harmony_sound("pad").unwrap())).art, 0);
    }

    #[test]
    fn chord_layers_play_a_part_of_the_chords_in_their_own_sound_and_follow_them() {
        let st = AppState::new();
        let key = Key { tonic: 0, minor: false, confidence: 1.0 };
        let chords: Vec<Chord> = ["C", "a", "F", "G"].iter().map(|c| parse_chord(c, &key).expect("chord")).collect();
        let (_, w) = write_mode(&st, None, 0.0, &chords, &key, 4.0, None, "test", false, Some("pad")).unwrap();
        let project = || lock(&st.session).unwrap().project.clone();
        add_layer(&st, w.track_id, "streicher", LayerRole::Top, 1, "Strings").unwrap();
        add_layer(&st, w.track_id, "bass", LayerRole::Bass, -1, "").unwrap();
        let p = project();
        // right after the chord track, in the order they came; the bass in the bass sound
        let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, [chord_track_name().as_str(), "Strings", "Chord layer"]);
        let bass = &p.tracks[2];
        assert_eq!((bass.instrument.as_ref().unwrap().kind, bass.layer.role, bass.layer.octave), (InstrumentKind::Bass, LayerRole::Bass, -1));
        let ClipSource::Notes { notes, .. } = &bass.clips[0].source else { panic!("notes") };
        assert_eq!(notes.len(), 4, "one bass note per chord");
        let lowest: Vec<u8> = w.voicings.iter().map(|v| v[0] - 12).collect();
        assert_eq!(notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), lowest);
        // a chord replaced: the layers follow in the same step
        let before = project();
        replace_chord(&st, w.track_id, w.clip_id, w.chord_ids[1], &parse_chord("e", &key).unwrap(), &key, Some(chords[0].clone())).unwrap();
        assert_ne!(project().tracks[2].clips, before.tracks[2].clips);
        st.undo().unwrap();
        assert_eq!(project().tracks, before.tracks, "one undo step takes chord and layers back");
        // another sound for a layer; an unknown one is refused
        set_layer_sound(&st, bass.id, "subbass").unwrap();
        assert_eq!(project().tracks[2].instrument.as_ref().unwrap().preset, "Sub-Bass");
        assert!(set_layer_sound(&st, bass.id, "tuba").is_err());
        assert!(LAYER_SOUNDS.iter().all(|s| layer_sound(s.0).is_ok()));
        // no layer of a layer
        assert!(add_layer(&st, bass.id, "pad", LayerRole::Chord, 0, "x").is_err());
    }

    /// A melody track with "Alle meine Entchen" (C major), one bar later than the start.
    fn entchen(st: &AppState) -> Id {
        let line: [(u8, f64); 27] = [
            (60, 0.5), (62, 0.5), (64, 0.5), (65, 0.5), (67, 1.0), (67, 1.0),
            (69, 0.5), (69, 0.5), (69, 0.5), (69, 0.5), (67, 2.0),
            (69, 0.5), (69, 0.5), (69, 0.5), (69, 0.5), (67, 2.0),
            (65, 0.5), (65, 0.5), (65, 0.5), (65, 0.5), (64, 1.0), (64, 1.0),
            (62, 0.5), (62, 0.5), (62, 0.5), (62, 0.5), (60, 2.0),
        ];
        let mut t = 0.0;
        let notes: Vec<Note> = line.iter().map(|&(pitch, len)| {
            let n = Note::new(pitch, t, len, 96);
            t += len;
            n
        }).collect();
        let (id, clip) = {
            let mut s = lock(&st.session).unwrap();
            (s.project.alloc_id(), s.project.alloc_id())
        };
        let mut track = Track::new(id, "Melodie", TrackKind::Instrument);
        track.instrument = Some(sound::default_instrument(InstrumentKind::Woodwind));
        track.clips.push(Clip { id: clip, name: "Entchen".into(), start_beats: 4.0, source: ClipSource::Notes { length_beats: 20.0, notes } });
        st.execute(Command::AddTrack { track, index: None }, false).unwrap();
        id
    }

    #[test]
    fn a_melody_gets_its_key_and_an_accompaniment_that_ends_on_the_tonic() {
        let st = AppState::new();
        let mel = entchen(&st);
        let v = melody_view(&st, mel, None).unwrap();
        assert_eq!((v.keys[0].key.key.tonic, v.keys[0].key.key.minor), (0, false), "{:?}", v.keys);
        assert_eq!((v.start_beats, v.end_beats, v.notes, v.out_of_key), (4.0, 24.0, 27, 0));
        assert!(v.foreign.is_empty() && !v.pentatonic && v.windows.is_empty());
        // one chord per bar, in the melody's key: tonic first and last
        let a = accompany(&st, mel, None, None, Style::Einfach, 4.0).unwrap();
        assert_eq!(a.key.name, Key { tonic: 0, minor: false, confidence: 1.0 }.name());
        let romans: Vec<&str> = a.slots.iter().map(|s| s.info.roman.as_str()).collect();
        assert_eq!((romans.len(), romans[0], romans[4]), (5, "I", "I"), "{romans:?}");
        assert_eq!(a.slots[0].start_beats, 4.0);
        assert!(a.slots.iter().all(|s| s.alternatives.len() == 3));
        // written: units in the chord track, the melody stays as it was
        let chords: Vec<Chord> = a.slots.iter().map(|s| s.info.chord).collect();
        let (_, w) = write_mode(&st, None, a.slots[0].start_beats, &chords, &a.key.key, 4.0, None, "test", false, None).unwrap();
        assert_ne!(w.track_id, mel);
        assert_eq!(w.chord_ids.len(), 5);
        // by hand: what fits the four A's of bar 2 (the first half; the long G comes after)
        let fits = melody_fit(&st, mel, None, &a.key.key, Style::Einfach, 8.0, 2.0).unwrap();
        assert!(["F", "a"].contains(&fits[0].info.name.as_str()), "{:?}", fits.iter().map(|f| (&f.info.name, f.fit)).collect::<Vec<_>>());
        // a drum track or a track without notes has no melody
        assert!(melody_view(&st, w.track_id, Some(Id(999))).is_err());
    }
}
