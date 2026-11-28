//! What makes one blown instrument sound unlike another – measured on recordings.
//!
//! A [`Voicing`] is the numbers the blown voice ([`crate::blown`]) plays with: the envelope
//! all notes of the instrument share, how steeply the partials fall above its knee (soft and
//! loud, low and high), what is special about its partials (a clarinet's even ones, a
//! flute's fundamental), its tube, and how it is played (how fast it speaks, where the pitch
//! starts, how steady it is held, its noise, how it ends).
//!
//! The numbers come from `blown_lab` (`blown_survey`): every note of the University of Iowa
//! Musical Instrument Samples at pp, mf and ff – trumpet, tenor trombone, horn, tuba, flute,
//! B♭ clarinet, oboe, alto saxophone, bassoon; about 900 notes. No recording of a flugelhorn
//! was at hand: it is derived from the trumpet by what is published about it (less brassy,
//! a lower knee, fuller lows). The recordings were made close and on the bell's axis; for
//! the trumpet their thin lows are met halfway with what is published for trumpets in a room.
//! The saxophone's spectrum numbers are from `blown_fit` (all its notes at once): its upper
//! partials come and go as one above the body of the tone – a shelf, not a slope; and what
//! `blown_texture` shows of a held note beyond its spectrum: the pulse its upper partials
//! make, the rasp on that pulse, how still it stands.
//!
//! Between the measured instruments the controls blend: brass along its size (trumpet …
//! tuba), woodwinds by size and breath (flute, oboe, saxophone, bassoon) and by how hollow
//! (the clarinet).

/// Third-octave bands of an envelope, from [`BAND0_HZ`] up.
pub const BANDS: usize = 26;
pub const BAND0_HZ: f32 = 50.0;

/// One instrument (see the module).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voicing {
    /// What every note's partials are taken from (dB per band), without the fall above the knee.
    pub envelope: [f32; BANDS],
    /// Above this the partials fall in a straight line of dB per kHz (Hz).
    pub knee_hz: f32,
    /// That fall (dB per kHz) at `tilt_midi` for the softest and the hardest note, how the
    /// way between them bends (1 = straight), and what is left of it an octave up.
    pub tilt_soft: f32,
    pub tilt_hard: f32,
    pub tilt_curve: f32,
    pub tilt_octave: f32,
    pub tilt_midi: f32,
    /// How much of that fall is a shelf instead of a straight line (0…1): reached within
    /// `reach` kHz above the knee – or above the note's own fundamental where that lies
    /// higher –, beyond which all partials stand back alike (the fall then counts in dB
    /// rather than dB per kHz). A reed's buzz comes and goes as one.
    pub shelf: f32,
    pub reach: f32,
    /// High notes carry their partials further against the fundamental than the envelope has
    /// it (dB per octave of pitch above `tilt_midi`, up to one and a half).
    pub lift: f32,
    /// The fundamental stands out (dB): this much more when played softest (hardly at all from mf on), and this much
    /// more an octave above `first_midi` and beyond.
    pub first_soft: f32,
    pub first_high: f32,
    pub first_midi: f32,
    /// Even partials weaker (dB, below 900 Hz) at `even_midi` and below; an octave and a half
    /// higher they are like the odd ones.
    pub even_db: f32,
    pub even_midi: f32,
    /// How uneven the partials are from note to note (± dB).
    pub uneven_db: f32,
    /// The tube: its lowest resonance (Hz), where the bell stops throwing back (Hz), how
    /// much it throws back (0 = no tube).
    pub pedal_hz: f32,
    pub bell_hz: f32,
    pub throw: f32,
    /// Seconds a hard-tongued note takes to rise, and how much longer a soft one.
    pub rise: f32,
    pub rise_soft: f32,
    /// How much later than the loudness the brightness comes in the attack (1 = the
    /// trumpet's; a reed's buzz is there almost at once).
    pub lag: f32,
    /// How much a long note blooms after its rise (1 = as brass does: it swells for a fifth
    /// of a second; 0 = it is there with the attack, as a saxophone's is).
    pub bloom: f32,
    /// Where the pitch starts (cents flat), more per semitone below `low_midi`, seconds until
    /// it is there, how far it swings over on the way (0…1), and how much further off it
    /// starts when blown hard (0 = no further; a saxophone scoops into its loud notes).
    pub settle: f32,
    pub settle_low: f32,
    pub low_midi: f32,
    pub settle_secs: f32,
    pub overshoot: f32,
    pub settle_loud: f32,
    /// Held: wander of the pitch, of loudness and brightness, the grain of the tone itself
    /// (1 = the trumpet's).
    pub wander: f32,
    pub shimmer: f32,
    pub grain: f32,
    /// Each partial's own wander: how far against the shimmer (1 = as far), and how slowly
    /// (seconds; a held saxophone note stands still from moment to moment, its partials
    /// drift over a third of a second and more).
    pub sway: f32,
    pub sway_secs: f32,
    /// How far the partials from the third on are scattered within the period (1 = each at
    /// a place of its own, as a room mixes them; 0 = all at one: a pulse per period, a
    /// reed's buzz).
    pub scatter: f32,
    /// No pulse of that buzz falls quite where the last one did: how much the partials
    /// above the knee jitter in time, all together (1 = an alto saxophone's; 0 = not at
    /// all). This is a reed's roughness – it sits on the pulse, not beside the tone.
    pub rasp: f32,
    /// Breath beside the tone (1 = the trumpet's little), and where its noise lies (Hz).
    pub air: f32,
    pub air_low_hz: f32,
    pub air_high_hz: f32,
    /// How fast the last note of a phrase fades (seconds).
    pub release: f32,
    /// A slur: what is there at once of the new note, and how fast the rest comes (seconds).
    pub slur_there: f32,
    pub slur_rise: f32,
    /// How far vibrato moves the pitch (1 = 80 cents at the control's end), and how much it moves
    /// the loudness (share at full vibrato).
    pub vib_depth: f32,
    pub vib_level: f32,
    /// How much of the way from the recordings (close, on the instrument's axis: thin and
    /// bright) to the instrument as it is heard in a room – fuller lows, milder highs (0…1).
    pub warm: f32,
    /// Louder per octave up (dB), around `loud_midi`.
    pub higher_db: f32,
    pub loud_midi: f32,
    /// The controls' values at which the instrument is as measured: brightness, blare,
    /// response, breath (its starting point in the Sound window).
    pub at: [f32; 4],
}

/// How far a partial at `hz` lies above the knee, as the fall counts it (kHz): in a straight
/// line – or, with `shelf`, only over the first `reach` kHz (from the knee, or from the
/// note's fundamental `f0` where that lies higher), beyond which all partials stand back
/// alike.
pub fn above(hz: f32, f0: f32, knee: f32, shelf: f32, reach: f32) -> f32 {
    let straight = (hz - knee).max(0.0) / 1000.0;
    if shelf <= 0.0 {
        return straight;
    }
    let x = (hz - knee.max(f0)).max(0.0) / 1000.0;
    straight * (1.0 - shelf) + shelf * (1.0 - (-x / reach.max(1e-3)).exp())
}

impl Voicing {
    /// The envelope at `hz` (dB; straight lines between the bands).
    pub fn envelope_db(&self, hz: f32) -> f32 {
        let x = (3.0 * (hz.max(1.0) / BAND0_HZ).log2()).clamp(0.0, (BANDS - 1) as f32);
        let i = (x as usize).min(BANDS - 2);
        self.envelope[i] + (self.envelope[i + 1] - self.envelope[i]) * (x - i as f32)
    }

    /// Several instruments in one, each with its weight (pitches and frequencies blend by
    /// ratio, the rest straight). No allocation.
    pub fn blend(parts: &[(&Voicing, f32)]) -> Voicing {
        let total = parts.iter().map(|p| p.1).sum::<f32>().max(1e-9);
        let lin = |f: &dyn Fn(&Voicing) -> f32| parts.iter().map(|(v, w)| f(v) * w).sum::<f32>() / total;
        let geo = |f: &dyn Fn(&Voicing) -> f32| (parts.iter().map(|(v, w)| f(v).max(1e-3).ln() * w).sum::<f32>() / total).exp();
        let mut envelope = [0.0f32; BANDS];
        for (b, e) in envelope.iter_mut().enumerate() {
            *e = lin(&|v| v.envelope[b]);
        }
        Voicing {
            envelope,
            knee_hz: geo(&|v| v.knee_hz),
            lag: lin(&|v| v.lag),
            bloom: lin(&|v| v.bloom),
            settle_loud: lin(&|v| v.settle_loud),
            sway: lin(&|v| v.sway),
            sway_secs: lin(&|v| v.sway_secs),
            scatter: lin(&|v| v.scatter),
            rasp: lin(&|v| v.rasp),
            shelf: lin(&|v| v.shelf),
            reach: lin(&|v| v.reach),
            tilt_soft: geo(&|v| v.tilt_soft),
            tilt_hard: geo(&|v| v.tilt_hard),
            tilt_curve: lin(&|v| v.tilt_curve),
            tilt_octave: lin(&|v| v.tilt_octave),
            tilt_midi: lin(&|v| v.tilt_midi),
            lift: lin(&|v| v.lift),
            first_soft: lin(&|v| v.first_soft),
            first_high: lin(&|v| v.first_high),
            first_midi: lin(&|v| v.first_midi),
            even_db: lin(&|v| v.even_db),
            even_midi: lin(&|v| v.even_midi),
            uneven_db: lin(&|v| v.uneven_db),
            pedal_hz: geo(&|v| v.pedal_hz),
            bell_hz: geo(&|v| v.bell_hz),
            throw: lin(&|v| v.throw),
            rise: lin(&|v| v.rise),
            rise_soft: lin(&|v| v.rise_soft),
            settle: lin(&|v| v.settle),
            settle_low: lin(&|v| v.settle_low),
            low_midi: lin(&|v| v.low_midi),
            settle_secs: lin(&|v| v.settle_secs),
            overshoot: lin(&|v| v.overshoot),
            wander: lin(&|v| v.wander),
            shimmer: lin(&|v| v.shimmer),
            grain: lin(&|v| v.grain),
            air: lin(&|v| v.air),
            air_low_hz: geo(&|v| v.air_low_hz),
            air_high_hz: geo(&|v| v.air_high_hz),
            release: lin(&|v| v.release),
            slur_there: lin(&|v| v.slur_there),
            slur_rise: lin(&|v| v.slur_rise),
            vib_depth: lin(&|v| v.vib_depth),
            vib_level: lin(&|v| v.vib_level),
            warm: lin(&|v| v.warm),
            higher_db: lin(&|v| v.higher_db),
            loud_midi: lin(&|v| v.loud_midi),
            at: [lin(&|v| v.at[0]), lin(&|v| v.at[1]), lin(&|v| v.at[2]), lin(&|v| v.at[3])],
        }
    }
}

// Bands:                           50     63     79    100    126    159    200    252    317    400    504    635    800   1008   1270   1600   2016   2540   3200   4032   5080   6400   8063  10159  12800  16127

/// B♭ trumpet.
pub const TRUMPET: Voicing = Voicing {
    envelope: [-28.0, -26.0, -24.0, -22.0, -19.7, -17.3, -16.4, -15.4, -12.2, -7.9, -5.9, -5.5, -4.1, -1.9, -0.1, -1.4, -3.0, -4.8, -5.6, -5.4, -4.0, -2.7, -1.3, -1.0, -6.8, -16.0],
    knee_hz: 1400.0,
    tilt_soft: 16.5,
    tilt_hard: 4.0,
    tilt_curve: 1.0,
    tilt_octave: 0.84,
    tilt_midi: 60.0,
    lag: 1.0,
    bloom: 1.0,
    settle_loud: 0.0,
    sway: 1.0,
    sway_secs: 0.04,
    scatter: 1.0,
    rasp: 0.0,
    shelf: 0.0,
    reach: 0.3,
    lift: 0.0,
    first_soft: 0.0,
    first_high: 0.0,
    first_midi: 60.0,
    even_db: 0.0,
    even_midi: 0.0,
    uneven_db: 2.5,
    pedal_hz: 116.54,
    bell_hz: 1250.0,
    throw: 0.43,
    rise: 0.009,
    rise_soft: 0.016,
    settle: 22.0,
    settle_low: 3.0,
    low_midi: 67.0,
    settle_secs: 0.15,
    overshoot: 0.6,
    wander: 1.0,
    shimmer: 1.0,
    grain: 1.0,
    air: 0.5,
    air_low_hz: 350.0,
    air_high_hz: 1600.0,
    release: 0.03,
    slur_there: 0.05,
    slur_rise: 0.035,
    vib_level: 0.06,
    higher_db: 3.0,
    loud_midi: 72.0,
    at: [0.686, 0.762, 0.686, 0.068],
    vib_depth: 1.3,
    warm: 0.7,
};

/// Flugelhorn – derived from the trumpet (see the module): fuller lows, a lower knee, less
/// brassy when blown hard, a softer attack.
pub const FLUGELHORN: Voicing = Voicing {
    envelope: [-25.0, -23.0, -21.0, -19.0, -16.7, -14.3, -13.4, -12.4, -9.2, -4.9, -3.4, -4.0, -3.6, -1.9, -0.1, -1.4, -3.0, -4.8, -5.6, -5.4, -4.0, -2.7, -1.3, -1.0, -6.8, -16.0],
    knee_hz: 1100.0,
    tilt_soft: 19.0,
    tilt_hard: 6.5,
    tilt_octave: 0.86,
    rise: 0.011,
    rise_soft: 0.018,
    bell_hz: 1000.0,
    at: [0.384, 0.303, 0.384, 0.122],
    vib_depth: 1.0,
    warm: 0.9,
    ..TRUMPET
};

/// Tenor trombone.
pub const TROMBONE: Voicing = Voicing {
    envelope: [-24.2, -20.2, -16.2, -12.6, -10.9, -6.9, -5.3, -8.8, -5.3, -2.7, -3.9, -3.6, -2.1, -3.4, -4.1, -5.1, -4.3, -4.0, -4.2, -4.7, -4.7, -4.7, -5.5, -7.0, -12.0, -22.0],
    knee_hz: 700.0,
    tilt_soft: 37.0,
    tilt_hard: 5.0,
    tilt_curve: 1.4,
    tilt_octave: 0.93,
    tilt_midi: 52.0,
    pedal_hz: 58.27,
    bell_hz: 630.0,
    rise: 0.0127,
    rise_soft: 0.022,
    settle: 20.0,
    low_midi: 55.0,
    wander: 1.2,
    shimmer: 2.0,
    grain: 1.3,
    release: 0.05,
    higher_db: 2.0,
    loud_midi: 55.0,
    at: [0.55, 0.677, 0.55, 0.078],
    vib_depth: 1.1,
    warm: 1.0,
    ..TRUMPET
};

/// Horn in F.
pub const HORN: Voicing = Voicing {
    envelope: [-25.4, -21.4, -19.2, -18.7, -14.7, -11.6, -9.6, -4.2, -3.1, -0.3, -0.3, 0.0, -3.1, -3.8, -7.4, -4.8, -2.3, -5.3, -7.0, -7.4, -7.4, -7.4, -8.0, -10.0, -15.0, -25.0],
    knee_hz: 466.0,
    tilt_soft: 37.3,
    tilt_hard: 6.5,
    tilt_octave: 0.82,
    tilt_midi: 55.0,
    pedal_hz: 43.65,
    bell_hz: 420.0,
    rise: 0.0147,
    rise_soft: 0.026,
    low_midi: 55.0,
    wander: 1.8,
    shimmer: 1.1,
    grain: 1.1,
    release: 0.025,
    higher_db: 2.2,
    loud_midi: 55.0,
    at: [0.35, 0.388, 0.35, 0.112],
    vib_depth: 0.45,
    vib_level: 0.03,
    warm: 1.0,
    ..TRUMPET
};

/// Tuba in B♭.
pub const TUBA: Voicing = Voicing {
    envelope: [-30.0, -21.8, -16.0, -15.0, -13.0, -7.8, -7.8, -5.9, -3.3, -1.9, -2.3, -4.1, -3.9, -3.8, -3.5, -4.4, -3.3, -3.5, -5.3, -5.3, -5.3, -5.5, -6.5, -9.0, -14.0, -24.0],
    knee_hz: 368.0,
    tilt_soft: 49.3,
    tilt_hard: 14.6,
    tilt_octave: 0.92,
    tilt_midi: 48.0,
    pedal_hz: 29.14,
    bell_hz: 330.0,
    rise: 0.018,
    rise_soft: 0.03,
    settle: 18.0,
    settle_low: 2.0,
    low_midi: 40.0,
    wander: 1.7,
    shimmer: 2.2,
    grain: 1.3,
    release: 0.05,
    higher_db: 1.8,
    loud_midi: 40.0,
    at: [0.335, 0.4475, 0.335, 0.105],
    vib_depth: 0.5,
    vib_level: 0.03,
    warm: 0.8,
    ..TRUMPET
};

/// What the woodwinds have in common against the brass: no bell that throws back, no lips
/// that flip – a slur is a finger's work.
const REED: Voicing = Voicing { throw: 0.0, overshoot: 0.0, settle_low: 0.0, slur_there: 0.5, slur_rise: 0.02, ..TRUMPET };

/// Flute.
pub const FLUTE: Voicing = Voicing {
    envelope: [-29.2, -25.2, -21.2, -17.2, -13.2, -9.2, -5.2, -1.2, 0.0, -3.0, 0.0, -4.0, -3.4, -6.4, -8.4, -8.0, -9.3, -11.8, -14.7, -11.9, -11.9, -11.9, -12.5, -14.0, -19.0, -29.0],
    knee_hz: 1060.0,
    lift: 5.0,
    tilt_soft: 11.9,
    tilt_hard: 7.6,
    tilt_octave: 0.9,
    tilt_midi: 72.0,
    first_soft: 31.0,
    first_high: 4.0,
    first_midi: 72.0,
    uneven_db: 3.5,
    rise: 0.035,
    rise_soft: 0.03,
    settle: 12.0,
    settle_secs: 0.25,
    wander: 1.0,
    shimmer: 2.5,
    grain: 0.5,
    air: 0.7,
    air_low_hz: 500.0,
    air_high_hz: 9000.0,
    release: 0.02,
    slur_rise: 0.025,
    vib_level: 0.3,
    higher_db: 2.9,
    loud_midi: 79.0,
    at: [0.1635, 0.13, 0.424, 0.705],
    vib_depth: 0.53,
    warm: 0.5,
    ..REED
};

/// Clarinet in B♭ (the envelope from its odd partials; the even ones are another matter).
pub const CLARINET: Voicing = Voicing {
    envelope: [-21.7, -17.7, -13.7, -9.7, -5.7, -1.7, -0.9, 0.0, -8.6, -6.1, -4.4, -2.5, -6.7, -9.5, -11.9, -13.6, -17.5, -17.2, -16.3, -15.1, -15.1, -15.1, -15.7, -17.0, -22.0, -32.0],
    knee_hz: 880.0,
    lift: 9.0,
    tilt_soft: 42.5,
    tilt_hard: 6.5,
    tilt_curve: 3.0,
    tilt_octave: 0.8,
    tilt_midi: 64.0,
    first_soft: 60.0,
    first_high: 0.0,
    first_midi: 60.0,
    even_db: -36.0,
    even_midi: 56.0,
    uneven_db: 3.5,
    rise: 0.03,
    rise_soft: 0.03,
    settle: 0.0,
    settle_secs: 0.1,
    wander: 0.5,
    shimmer: 0.75,
    grain: 0.2,
    air: 0.4,
    air_low_hz: 300.0,
    air_high_hz: 5000.0,
    release: 0.016,
    vib_level: 0.05,
    higher_db: 2.1,
    loud_midi: 67.0,
    at: [0.3345, 0.31, 0.568, 0.435],
    vib_depth: 0.13,
    warm: 0.5,
    ..REED
};

/// Oboe.
pub const OBOE: Voicing = Voicing {
    envelope: [-34.1, -30.1, -26.1, -22.1, -18.1, -14.1, -10.1, -6.1, -8.3, -11.7, -6.8, -6.6, -8.9, -6.1, 0.0, -6.3, -17.2, -15.6, -10.2, -9.7, -11.0, -11.2, -12.0, -14.0, -19.0, -29.0],
    knee_hz: 1397.0,
    lift: 6.0,
    tilt_soft: 9.5,
    tilt_hard: 5.5,
    tilt_octave: 0.9,
    tilt_midi: 72.0,
    uneven_db: 4.0,
    rise: 0.012,
    rise_soft: 0.02,
    settle: 12.0,
    settle_secs: 0.04,
    wander: 0.6,
    shimmer: 0.6,
    grain: 0.3,
    air: 0.3,
    release: 0.03,
    vib_level: 0.1,
    higher_db: 0.5,
    loud_midi: 72.0,
    at: [0.6645, 0.56, 0.768, 0.06],
    vib_depth: 0.57,
    warm: 0.6,
    ..REED
};

/// Alto saxophone: a body below 600 Hz, and all the partials above it as one – the fall is
/// a shelf (in dB: 13.5 blown hard, 38.5 at the softest), there almost with the attack.
/// Those partials make a pulse per period that never falls quite alike (its rasp); the
/// held note stands still, its partials drift slowly; no bloom, a scoop into loud notes.
pub const SAX: Voicing = Voicing {
    envelope: [-28.4, -24.4, -20.4, -16.4, -12.4, -8.0, -0.9, -0.4, -3.7, 0.0, -4.5, -10.9, -6.4, -4.6, -5.3, -3.4, -9.1, -6.7, -12.6, -23.0, -27.4, -26.0, -32.3, -35.2, -40.2, -43.2],
    knee_hz: 600.0,
    shelf: 1.0,
    reach: 0.3,
    lag: 0.2,
    bloom: 0.0,
    settle_loud: 2.3,
    sway: 5.0,
    sway_secs: 0.3,
    scatter: 0.25,
    rasp: 1.0,
    lift: 5.8,
    first_soft: 6.3,
    tilt_soft: 38.5,
    tilt_hard: 13.5,
    tilt_curve: 1.8,
    tilt_octave: 1.0,
    tilt_midi: 62.0,
    uneven_db: 4.0,
    rise: 0.022,
    rise_soft: 0.025,
    settle: 4.5,
    settle_low: 0.8,
    low_midi: 60.0,
    settle_secs: 0.38,
    wander: 0.8,
    shimmer: 0.35,
    grain: 0.5,
    air: 0.8,
    air_low_hz: 400.0,
    air_high_hz: 3000.0,
    release: 0.06,
    vib_level: 0.1,
    higher_db: -0.3,
    loud_midi: 62.0,
    at: [0.4995, 0.46, 0.688, 0.21],
    vib_depth: 1.0,
    warm: 0.5,
    ..REED
};

/// Bassoon.
pub const BASSOON: Voicing = Voicing {
    envelope: [-16.4, -12.4, -14.1, -15.9, -11.8, -12.3, -10.7, -10.2, -8.1, -3.0, 0.0, -9.6, -13.4, -18.2, -13.6, -22.1, -20.2, -24.9, -19.4, -17.6, -17.6, -17.6, -18.2, -20.0, -25.0, -35.0],
    knee_hz: 522.0,
    lift: 7.0,
    tilt_soft: 19.1,
    tilt_hard: 7.8,
    tilt_octave: 0.92,
    tilt_midi: 48.0,
    uneven_db: 4.0,
    rise: 0.018,
    rise_soft: 0.02,
    settle: 15.0,
    settle_low: 3.0,
    low_midi: 48.0,
    settle_secs: 0.08,
    wander: 1.5,
    shimmer: 1.5,
    grain: 0.8,
    air: 0.4,
    release: 0.038,
    vib_level: 0.05,
    higher_db: 0.0,
    loud_midi: 48.0,
    at: [0.387, 0.41, 0.648, 0.285],
    vib_depth: 0.86,
    warm: 0.7,
    ..REED
};

/// The brass by size (0 = small … 1 = large): trumpet, flugelhorn, trombone, horn, tuba at
/// their places in the Sound window, blended in between.
pub fn brass(size: f32) -> Voicing {
    const PLACES: [(f32, &Voicing); 5] = [(0.12, &TRUMPET), (0.28, &FLUGELHORN), (0.55, &TROMBONE), (0.70, &HORN), (0.95, &TUBA)];
    let size = size.clamp(PLACES[0].0, PLACES[4].0);
    for w in PLACES.windows(2) {
        if size <= w[1].0 {
            let t = (size - w[0].0) / (w[1].0 - w[0].0);
            return Voicing::blend(&[(w[0].1, 1.0 - t), (w[1].1, t)]);
        }
    }
    TUBA
}

/// The woodwinds by size (small … large), breath (clean … airy) and how hollow: flute, oboe,
/// saxophone and bassoon at their places in the Sound window, each the stronger the nearer;
/// the more hollow, the more clarinet.
pub fn woodwind(size: f32, air: f32, hollow: f32) -> Voicing {
    const PLACES: [(f32, f32, &Voicing); 4] = [(0.15, 0.705, &FLUTE), (0.25, 0.06, &OBOE), (0.55, 0.21, &SAX), (0.9, 0.285, &BASSOON)];
    let h = ((hollow - 0.08) / 0.84).clamp(0.0, 1.0);
    let clarinet = h * h * (3.0 - 2.0 * h);
    let near = |p: &(f32, f32, &Voicing)| {
        let d = (p.0 - size).powi(2) + (p.1 - air).powi(2);
        1.0 / (d + 0.002).powi(2)
    };
    let sum: f32 = PLACES.iter().map(near).sum();
    Voicing::blend(&[
        (&CLARINET, clarinet),
        (PLACES[0].2, near(&PLACES[0]) / sum * (1.0 - clarinet)),
        (PLACES[1].2, near(&PLACES[1]) / sum * (1.0 - clarinet)),
        (PLACES[2].2, near(&PLACES[2]) / sum * (1.0 - clarinet)),
        (PLACES[3].2, near(&PLACES[3]) / sum * (1.0 - clarinet)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fall_is_a_straight_line_or_a_shelf() {
        // straight: kHz above the knee, whatever the note
        assert_eq!(above(2400.0, 220.0, 1400.0, 0.0, 0.3), 1.0);
        assert_eq!(above(900.0, 220.0, 1400.0, 0.0, 0.3), 0.0);
        // a shelf: nothing below the knee, soon all of it, and no more however far above
        assert_eq!(above(500.0, 185.0, 600.0, 1.0, 0.3), 0.0);
        assert!((above(900.0, 185.0, 600.0, 1.0, 0.3) - 0.632).abs() < 0.01);
        assert!(above(2000.0, 185.0, 600.0, 1.0, 0.3) > 0.98 && above(9000.0, 185.0, 600.0, 1.0, 0.3) <= 1.0);
        // a note above the knee keeps its fundamental: the shelf counts from there
        assert_eq!(above(880.0, 880.0, 600.0, 1.0, 0.3), 0.0);
        assert!(above(1760.0, 880.0, 600.0, 1.0, 0.3) > 0.9);
    }

    #[test]
    fn the_places_in_the_sound_window_are_the_measured_instruments() {
        let near = |a: &Voicing, b: &Voicing| (a.knee_hz / b.knee_hz - 1.0).abs() < 0.02 && (a.tilt_soft - b.tilt_soft).abs() < 0.3 && (a.envelope[10] - b.envelope[10]).abs() < 0.3;
        assert!(near(&brass(0.12), &TRUMPET) && near(&brass(0.55), &TROMBONE) && near(&brass(0.95), &TUBA) && near(&brass(0.0), &TRUMPET));
        // woodwinds: the controls as their starting points set them (size, breath, hollow)
        assert!(near(&woodwind(0.15, 0.705, 0.0), &FLUTE), "flute");
        assert!(near(&woodwind(0.25, 0.06, 0.0), &OBOE), "oboe");
        assert!(near(&woodwind(0.55, 0.21, 0.0), &SAX), "saxophone");
        assert!(near(&woodwind(0.9, 0.285, 0.0), &BASSOON), "bassoon");
        assert!(near(&woodwind(0.45, 0.435, 1.0), &CLARINET), "clarinet");
        // the saxophone's shelf and its quick buzz stay its own
        assert!(woodwind(0.55, 0.21, 0.0).shelf > 0.99 && woodwind(0.15, 0.705, 0.0).shelf < 0.001 && woodwind(0.45, 0.435, 1.0).shelf == 0.0);
        assert!(woodwind(0.55, 0.21, 0.0).lag < 0.21 && woodwind(0.25, 0.06, 0.0).lag > 0.999 && brass(0.12).lag == 1.0);
        let (sax, oboe) = (woodwind(0.55, 0.21, 0.0), woodwind(0.25, 0.06, 0.0));
        assert!(sax.rasp > 0.99 && sax.scatter < 0.26 && sax.bloom < 0.01 && sax.sway_secs > 0.29, "{sax:?}");
        assert!(oboe.rasp < 0.01 && oboe.scatter > 0.999 && oboe.bloom > 0.999 && (oboe.sway_secs / 0.04).round() == 1.0, "{oboe:?}");
        assert!(brass(0.12).rasp == 0.0 && brass(0.12).scatter == 1.0 && brass(0.7).bloom == 1.0 && brass(0.7).sway == 1.0 && brass(0.7).settle_loud == 0.0);
        // in between: something of both
        let mid = brass(0.4);
        assert!(mid.knee_hz < FLUGELHORN.knee_hz && mid.knee_hz > TROMBONE.knee_hz);
    }
}
