//! The room: how a track sounds from its place to the listener's head.
//!
//! The head hears like a stereo microphone with two ears (17.5 cm apart):
//! * **Direction** → pan (the level between the ears, from the sine of the angle off
//!   the head's middle) and the interaural time difference – the far ear hears up to
//!   0.66 ms later (Woodworth's formula for a sphere).
//! * **Distance** → level: −14 dB per tenfold distance from 5 m on (a little gentler
//!   than in the open: the room carries far sound back), at most +6 dB close by;
//!   and `far` – the share of reverb and the duller, quieter direct sound that the
//!   instrument's own "Room" control already gives (`raum`). The app combines both,
//!   so a track never sounds nearer than its instrument was set.
//! * **Behind the head** sounds a little farther (duller, more reverb): with two ears
//!   alone front and back would sound the same.
//!
//! Everything here is a pure function of the places, tested on its own; the app turns
//! a [`StageMix`] into the track's levels, reverb send and delay (`klang-app` `arrange`).

use crate::model::{Place, Project, Stage, Track};
use klang_i18n::tr;
use serde::Serialize;

/// The listener's ears when standing on the conductor's podium (the default).
pub const PODIUM_EARS: Place = Place::new(0.0, 1.7, 0.0);
/// At this distance the room leaves the level as it is (metres).
pub const REF_DISTANCE: f32 = 5.0;
/// Close by a track gets at most this much louder (dB).
pub const MAX_BOOST_DB: f32 = 6.0;
/// Share of the free-field distance law (−20 dB per tenfold distance).
const DISTANCE_LAW: f32 = 0.7;
/// Nearer than this counts as this near (no level jumps at the head).
const MIN_DISTANCE: f32 = 0.5;
/// Pan at the side of the head: the far ear still hears something (about 12 dB less).
pub const PAN_WIDTH: f32 = 0.8;
/// Radius of the head (metres) and speed of sound (m/s) for the time between the ears.
const HEAD_RADIUS: f32 = 0.0875;
const SPEED_OF_SOUND: f32 = 343.0;
/// Up to this distance the room adds no reverb of its own (metres) …
const NEAR: f32 = 2.0;
/// … beyond it `far` approaches 1 with this length (metres): ≈ 0.15 at 5 m, 0.36 at 10 m, 0.63 at 20 m.
const FAR_LENGTH: f32 = 18.0;
/// Straight behind the head a track sounds this much farther.
const BEHIND_FAR: f32 = 0.2;
/// The room's extent: places lie within ±`ROOM_HALF` metres and 0…`ROOM_HEIGHT` metres high.
pub const ROOM_HALF: f32 = 40.0;
pub const ROOM_HEIGHT: f32 = 20.0;

/// What the room does to one track.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageMix {
    /// Level change by distance (dB), added to the track's own.
    pub gain_db: f32,
    /// −1 left … +1 right – takes the place of the track's pan.
    pub pan: f32,
    /// 0 near … 1 far: reverb share and distance, combined with the
    /// instrument's "Room" control (see [`or`]).
    pub far: f32,
    /// Interaural time difference in seconds: > 0 the track is to the right,
    /// so the left ear hears it later; < 0 the other way round.
    pub itd_secs: f32,
    /// Distance to the head (metres).
    pub distance: f32,
    /// Direction seen from the head in degrees: 0 ahead, 90 right, −90 left, ±180 behind.
    pub azimuth: f32,
}

/// How a track at `place` sounds to the listener of `stage`.
pub fn mix(stage: &Stage, place: Place) -> StageMix {
    let l = stage.listener;
    let (dx, dy, dz) = (place.x - l.x, place.y - l.y, place.z - l.z);
    let r = (dx * dx + dy * dy + dz * dz).sqrt();
    let (s, c) = stage.yaw.to_radians().sin_cos();
    // the head looks along (sin, 0, cos); its right hand points along (cos, 0, −sin)
    let ahead = dx * s + dz * c;
    let right = dx * c - dz * s;
    let (lateral, behind) = if r > 1e-6 { ((right / r).clamp(-1.0, 1.0), (-ahead / r).max(0.0)) } else { (0.0, 0.0) };
    let theta = lateral.asin();
    let gain_db = (-20.0 * DISTANCE_LAW * (r.max(MIN_DISTANCE) / REF_DISTANCE).log10()).min(MAX_BOOST_DB);
    let by_distance = 1.0 - (-(r - NEAR).max(0.0) / FAR_LENGTH).exp();
    StageMix {
        gain_db,
        pan: PAN_WIDTH * lateral,
        far: or(by_distance, BEHIND_FAR * behind),
        itd_secs: HEAD_RADIUS / SPEED_OF_SOUND * (theta + theta.sin()),
        distance: r,
        azimuth: if r > 1e-6 { right.atan2(ahead).to_degrees() } else { 0.0 },
    }
}

/// Two shares together like independent chances: never less than either, never above 1.
pub fn or(a: f32, b: f32) -> f32 {
    1.0 - (1.0 - a.clamp(0.0, 1.0)) * (1.0 - b.clamp(0.0, 1.0))
}

impl Project {
    /// The room, if it is set up and switched on.
    pub fn stage_on(&self) -> Option<&Stage> {
        self.stage.as_ref().filter(|s| s.on)
    }

    /// What the room does to `track`: `None` without a room or for a track without a place.
    pub fn stage_mix(&self, track: &Track) -> Option<StageMix> {
        Some(mix(self.stage_on()?, track.place?))
    }
}

/// A place must be numbers inside the room.
pub(crate) fn check_place(p: &Place) -> Result<(), String> {
    let inside = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
    if inside(p.x, -ROOM_HALF, ROOM_HALF) && inside(p.z, -ROOM_HALF, ROOM_HALF) && inside(p.y, 0.0, ROOM_HEIGHT) {
        Ok(())
    } else {
        Err(tr!("Places in the room lie within ±{w} m and at a height of 0–{h} m", w = ROOM_HALF, h = ROOM_HEIGHT))
    }
}

pub(crate) fn check_stage(s: &Stage) -> Result<(), String> {
    check_place(&s.listener)?;
    if !s.yaw.is_finite() {
        return Err(tr!("The listener's direction must be a number of degrees"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{apply, Command, Id, ProjectPatch, Session, TrackKind, TrackPatch};

    fn stage() -> Stage {
        Stage::default()
    }

    fn at(x: f32, z: f32) -> StageMix {
        mix(&stage(), Place::new(x, PODIUM_EARS.y, z))
    }

    fn close(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn straight_ahead_at_the_reference_distance_changes_nothing_but_the_room() {
        let m = at(0.0, REF_DISTANCE);
        assert!(close(m.gain_db, 0.0, 1e-4), "{m:?}");
        assert!(close(m.pan, 0.0, 1e-6) && close(m.itd_secs, 0.0, 1e-9) && close(m.azimuth, 0.0, 1e-4), "{m:?}");
        assert!(close(m.far, 1.0 - (-3.0f32 / 18.0).exp(), 1e-5), "{m:?}");
        assert!(close(m.distance, REF_DISTANCE, 1e-5));
    }

    #[test]
    fn a_track_to_the_right_sounds_right_and_reaches_the_left_ear_later() {
        let right = at(4.0, 0.0);
        assert!(close(right.pan, PAN_WIDTH, 1e-5), "{right:?}");
        assert!(close(right.azimuth, 90.0, 1e-3));
        // Woodworth at 90°: a/c (π/2 + 1) ≈ 0.656 ms
        assert!(close(right.itd_secs, 0.0875 / 343.0 * (std::f32::consts::FRAC_PI_2 + 1.0), 1e-7), "{right:?}");
        assert!((0.00064..0.00067).contains(&right.itd_secs));
        let left = at(-4.0, 0.0);
        assert!(close(left.pan, -PAN_WIDTH, 1e-5) && close(left.itd_secs, -right.itd_secs, 1e-9));
        // half way round: the sine of the angle
        let diag = at(3.0, 3.0);
        assert!(close(diag.pan, PAN_WIDTH * std::f32::consts::FRAC_1_SQRT_2, 1e-5) && close(diag.azimuth, 45.0, 1e-3));
        assert!(diag.itd_secs > 0.0 && diag.itd_secs < right.itd_secs);
    }

    #[test]
    fn farther_is_quieter_and_more_distant_nearer_louder_up_to_a_limit() {
        let near = at(0.0, 2.5);
        let mid = at(0.0, 10.0);
        let far = at(0.0, 20.0);
        // −14 dB per tenfold distance: −4.2 dB at double the reference
        assert!(close(mid.gain_db, -14.0 * 2f32.log10(), 1e-3), "{mid:?}");
        assert!(close(far.gain_db, -14.0 * 4f32.log10(), 1e-3), "{far:?}");
        assert!(near.gain_db > 0.0 && near.gain_db < MAX_BOOST_DB);
        assert_eq!(at(0.0, 0.3).gain_db, MAX_BOOST_DB, "at the head no endless boost");
        assert!(near.far < mid.far && mid.far < far.far && far.far < 1.0);
        assert_eq!(at(0.0, 1.5).far, 0.0, "close by the room adds no reverb");
        assert!(close(mid.far, 0.36, 0.01) && close(far.far, 0.63, 0.01), "{mid:?} {far:?}");
    }

    #[test]
    fn behind_the_head_sounds_a_little_farther_with_the_same_pan() {
        let front = at(1.0, 4.0);
        let back = at(1.0, -4.0);
        assert!(close(front.pan, back.pan, 1e-6) && close(front.gain_db, back.gain_db, 1e-6));
        assert!(back.far > front.far + 0.15, "{front:?} {back:?}");
        assert!(close(back.azimuth, 180.0 - front.azimuth, 1e-3));
    }

    #[test]
    fn the_head_turns_with_its_yaw_and_height_only_adds_distance() {
        // looking to the right (90°): a track on the right is now ahead, one ahead is now on the left
        let turned = Stage { yaw: 90.0, ..stage() };
        let m = mix(&turned, Place::new(5.0, PODIUM_EARS.y, 0.0));
        assert!(close(m.pan, 0.0, 1e-5) && close(m.azimuth, 0.0, 1e-3), "{m:?}");
        let m = mix(&turned, Place::new(0.0, PODIUM_EARS.y, 5.0));
        assert!(close(m.pan, -PAN_WIDTH, 1e-5) && close(m.azimuth, -90.0, 1e-3), "{m:?}");
        // the listener walked into the hall: the orchestra is farther away
        let back = Stage { listener: Place::new(0.0, 1.7, -15.0), ..stage() };
        assert!(mix(&back, Place::new(0.0, 1.7, 5.0)).gain_db < at(0.0, 5.0).gain_db - 5.0);
        // straight above the head: in the middle, as far as its height
        let above = mix(&stage(), Place::new(0.0, 7.7, 0.0));
        assert!(close(above.pan, 0.0, 1e-6) && close(above.distance, 6.0, 1e-5));
        // at the head itself: nothing undefined
        let here = mix(&stage(), PODIUM_EARS);
        assert!(here.pan == 0.0 && here.itd_secs == 0.0 && here.far == 0.0 && here.gain_db == MAX_BOOST_DB);
    }

    #[test]
    fn or_never_gives_less_than_either_share() {
        assert_eq!(or(0.0, 0.0), 0.0);
        assert_eq!(or(1.0, 0.3), 1.0);
        assert!(close(or(0.3, 0.5), 0.65, 1e-6));
        assert!(close(or(0.4, 0.0), 0.4, 1e-6) && close(or(0.0, 0.4), 0.4, 1e-6));
        assert_eq!(or(-1.0, 2.0), 1.0, "clamped");
    }

    fn session_with_track() -> (Session, Id) {
        let mut s = Session::default();
        s.execute(Command::AddTrack { track: Track::new(Id::NEW, "Violin", TrackKind::Instrument), index: None }, false).unwrap();
        let id = s.project.tracks[0].id;
        (s, id)
    }

    fn place(track_id: Id, p: Option<Place>) -> Command {
        Command::SetTrack { track_id, patch: TrackPatch { place: Some(p), ..Default::default() } }
    }

    #[test]
    fn places_and_the_room_are_undoable_steps_and_merge_while_dragging() {
        let (mut s, id) = session_with_track();
        assert_eq!(s.project.stage_mix(&s.project.tracks[0]), None, "no room yet");
        s.execute(Command::SetProject { patch: ProjectPatch { stage: Some(Some(Stage::default())), ..Default::default() } }, false).unwrap();
        assert_eq!(s.undo_label(), Some("Change the room"));
        assert_eq!(s.project.stage_mix(&s.project.tracks[0]), None, "a track without a place sounds as before");
        // dragging: many places, one step
        s.execute(place(id, Some(Place::new(-3.0, 1.2, 4.0))), false).unwrap();
        s.execute(place(id, Some(Place::new(-3.5, 1.2, 4.5))), true).unwrap();
        s.execute(place(id, Some(Place::new(-4.0, 1.2, 5.0))), true).unwrap();
        assert_eq!(s.undo_label(), Some("Move in the room"));
        let m = s.project.stage_mix(&s.project.tracks[0]).expect("placed in a room that is on");
        assert!(m.pan < 0.0, "{m:?}");
        s.undo().unwrap();
        assert_eq!(s.project.tracks[0].place, None, "one undo takes the whole drag back");
        s.redo().unwrap();
        assert_eq!(s.project.tracks[0].place, Some(Place::new(-4.0, 1.2, 5.0)));
        // the room switched off: places stay, the sound is as without a room
        let off = Stage { on: false, ..Stage::default() };
        s.execute(Command::SetProject { patch: ProjectPatch { stage: Some(Some(off)), ..Default::default() } }, false).unwrap();
        assert_eq!(s.project.stage_mix(&s.project.tracks[0]), None);
        assert!(s.project.tracks[0].place.is_some());
        s.undo().unwrap();
        assert!(s.project.stage_on().is_some());
        s.undo().unwrap();
        s.undo().unwrap();
        assert_eq!(s.project.stage, None, "the room's setup undone too");
    }

    #[test]
    fn places_outside_the_room_or_not_numbers_are_refused_and_change_nothing() {
        let (mut s, id) = session_with_track();
        let before = s.project.clone();
        for bad in [Place::new(41.0, 1.0, 0.0), Place::new(0.0, -0.5, 0.0), Place::new(0.0, 1.0, f32::NAN), Place::new(0.0, 21.0, 0.0)] {
            let e = s.execute(place(id, Some(bad)), false).unwrap_err();
            assert!(e.to_string().contains("40"), "{e}");
        }
        let e = s.execute(Command::SetProject { patch: ProjectPatch { stage: Some(Some(Stage { yaw: f32::INFINITY, ..Stage::default() })), ..Default::default() } }, false).unwrap_err();
        assert!(e.to_string().contains("degrees"), "{e}");
        assert_eq!(s.project, before);
    }

    #[test]
    fn json_keeps_old_projects_as_they_were_and_carries_room_and_places() {
        let (mut s, id) = session_with_track();
        let json = s.project.to_json();
        assert!(!json.contains("\"stage\"") && !json.contains("\"place\""), "{json}");
        s.execute(Command::Batch {
            label: "Room".into(),
            commands: vec![
                Command::SetProject { patch: ProjectPatch { stage: Some(Some(Stage { yaw: -20.0, ..Stage::default() })), ..Default::default() } },
                place(id, Some(Place::new(2.0, 1.0, 6.0))),
            ],
        }, false).unwrap();
        let back = Project::from_json(&s.project.to_json()).unwrap();
        assert_eq!(back, s.project);
        assert_eq!(back.stage.unwrap().yaw, -20.0);
        // the command's JSON: a place, and null for "not placed"
        let cmd: Command = serde_json::from_str(&format!(r#"{{"type":"setTrack","trackId":{id},"patch":{{"place":null}}}}"#)).unwrap();
        assert_eq!(cmd, place(id, None));
        let cmd: Command = serde_json::from_str(&format!(r#"{{"type":"setTrack","trackId":{id},"patch":{{"place":{{"x":1,"y":2,"z":3}}}}}}"#)).unwrap();
        assert_eq!(cmd, place(id, Some(Place::new(1.0, 2.0, 3.0))));
        let cmd: Command = serde_json::from_str(r#"{"type":"setProject","patch":{"stage":{"on":false}}}"#).unwrap();
        assert_eq!(cmd, Command::SetProject { patch: ProjectPatch { stage: Some(Some(Stage { on: false, ..Stage::default() })), ..Default::default() } });
        let cmd: Command = serde_json::from_str(r#"{"type":"setTrack","trackId":1,"patch":{"gainDb":-3}}"#).unwrap();
        assert!(matches!(cmd, Command::SetTrack { patch: TrackPatch { place: None, .. }, .. }), "a patch without place leaves it alone");
        // and back to JSON: "not placed" stays null, a missing place stays missing
        let v = serde_json::to_value(place(id, None)).unwrap();
        assert!(v["patch"]["place"].is_null() && v["patch"].as_object().unwrap().contains_key("place"), "{v}");
        let mut p = s.project.clone();
        let inv = apply(&mut p, place(id, None)).unwrap();
        assert_eq!(inv, place(id, Some(Place::new(2.0, 1.0, 6.0))));
    }

    #[test]
    fn combining_variants_carries_places_and_the_room() {
        let (mut s, id) = session_with_track();
        let from = s.project.clone();
        s.execute(Command::SetProject { patch: ProjectPatch { stage: Some(Some(Stage::default())), ..Default::default() } }, false).unwrap();
        s.execute(place(id, Some(Place::new(1.0, 1.0, 3.0))), false).unwrap();
        let to = s.project.clone();
        let d = crate::diff::diff_track(from.track(id), to.track(id), 120.0, 120.0).expect("the place is a change of the mix");
        assert!(d.mix);
        let mut p = from.clone();
        apply(&mut p, Command::Batch { label: "x".into(), commands: crate::merge::commands_between(&from, &to) }).unwrap();
        assert_eq!(p.stage, to.stage);
        assert_eq!(p.tracks, to.tracks);
        let mut back = to.clone();
        apply(&mut back, Command::Batch { label: "y".into(), commands: crate::merge::commands_between(&to, &from) }).unwrap();
        assert_eq!(back.stage, None);
        assert_eq!(back.tracks, from.tracks);
    }
}
