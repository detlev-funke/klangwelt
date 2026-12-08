//! Sound workshop: instruments (pluck, organ, harpsichord, bass, synth, brass, woodwinds, drums) with their
//! controls, fields (character, timbre, room), progressions, sound generation,
//! preview patterns and measurements.
//!
//! The description of the instruments ([`specs`]) is the shared source for the
//! UI (controls, presets) and the agent (MCP tools).

use klang_core::{Instrument, InstrumentKind, Note};
use klang_dsp::bass::{render_bass, BassParams};
use klang_dsp::drums::{self, ClapParams, DrumKit, HatParams, KickParams, SnareParams, TomParams};
use klang_dsp::features::analyze_sound;
use klang_dsp::distortion::{Kind, KINDS};
use klang_dsp::live::{self, Distortion, Patch, Shaping};
use klang_dsp::keys::{render_harpsichord, render_organ, HarpsichordParams, OrganParams};
use klang_dsp::pad::{render_synth, SynthParams, Verlauf, VERLAUF_PRESETS};
use klang_dsp::pitch::{detect_pitch, hit_pitches, YinConfig};
use klang_dsp::synth::{NoteSpec, PluckParams};
use klang_dsp::util::median;
use klang_dsp::wind::{render_wind, WindParams};
use klang_i18n::{tid, tk, tr, trn};
use serde::{Serialize, Serializer};
use std::collections::BTreeMap;

// ---------------------------------------------------------------- translation
//
// The description of the instruments is written as keys (`tk!`, English) in
// tables; it is translated only on output to the UI and the agent. Names that
// are identifiers as well (groups, starting points, envelopes) stay German (`tid!`).

/// Serde: translate the key on output.
pub(crate) fn ser_tr<S: Serializer>(key: &&str, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&klang_i18n::translate(key))
}

fn ser_tr_words<S: Serializer>(words: &[&str; 4], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(words.iter().map(|w| klang_i18n::translate(w)))
}

// ---------------------------------------------------------------- Description

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamSpec {
    pub key: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub label: &'static str,
    /// Group in the sound tab (e.g. "Bassdrum") – also an identifier in the UI, stays German.
    pub group: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    #[serde(serialize_with = "ser_tr")]
    pub left: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub right: &'static str,
    /// Value is a MIDI pitch (shown as a note name).
    pub note: bool,
    #[serde(serialize_with = "ser_tr")]
    pub meaning: &'static str,
    /// No control of its own (field position, progression).
    pub hidden: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PresetSpec {
    /// Identifier (starting point in the character field), stays German.
    pub name: &'static str,
    pub params: BTreeMap<&'static str, f32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PreviewSpec {
    pub key: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub label: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySpec {
    pub midi: u8,
    pub short: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub name: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentSpec {
    pub kind: InstrumentKind,
    #[serde(serialize_with = "ser_tr")]
    pub name: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub description: &'static str,
    pub params: Vec<ParamSpec>,
    pub presets: Vec<PresetSpec>,
    pub previews: Vec<PreviewSpec>,
    /// Key mapping (drums only).
    pub keys: Vec<KeySpec>,
    /// Fields for shaping: character, timbre, room.
    pub fields: Vec<FieldSpec>,
    /// Templates for the progression over time (synth only).
    pub verlauf: Vec<VerlaufSpec>,
    /// Kinds of distortion and their presets (the same for every instrument).
    pub distortion: DistortionSpec,
}

#[allow(clippy::too_many_arguments)]
fn p(key: &'static str, label: &'static str, group: &'static str, default: f32, left: &'static str, right: &'static str, meaning: &'static str) -> ParamSpec {
    ParamSpec { key, label, group, min: 0.0, max: 1.0, default, left, right, note: false, meaning, hidden: false }
}

#[allow(clippy::too_many_arguments)]
fn pn(key: &'static str, label: &'static str, group: &'static str, min: f32, max: f32, default: f32, meaning: &'static str) -> ParamSpec {
    ParamSpec { key, label, group, min, max, default, left: tk!("low"), right: tk!("high"), note: true, meaning, hidden: false }
}

/// Default value of a parameter according to the instrument's description.
fn spec_default(kind: InstrumentKind, key: &str) -> f32 {
    spec(kind).params.iter().find(|p| p.key == key).map(|p| p.default).unwrap_or(0.0)
}

fn pv(key: &'static str, label: &'static str) -> PreviewSpec {
    PreviewSpec { key, label }
}

// ---------------------------------------------------------------- Fields
//
// Three fields for shaping, each with two axes and its own starting points:
// * **Character** (per instrument, e.g. weight × complexity) – sets the
//   instrument's controls by a fixed mapping ([`charakter_params`]).
// * **Timbre** (dark ↔ bright × smooth ↔ rough) = controls `farbe`, `rauheit`.
// * **Room** (narrow ↔ wide × near ↔ far) = controls `breite`, `raum`.
// Each field sets only its own controls – a starting point in one field
// changes nothing in the others.

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AxisSpec {
    /// Control that the axis sets (for character `charakter.x`/`charakter.y`).
    pub param: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub label: &'static str,
    /// Four words, left to right and bottom to top respectively.
    #[serde(serialize_with = "ser_tr_words")]
    pub words: [&'static str; 4],
}

#[derive(Clone, Debug, Serialize)]
pub struct FieldPreset {
    /// Identifier (named by the UI, the agent, templates and the instrument preset), stays German.
    pub name: &'static str,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldSpec {
    /// "charakter", "klangfarbe" or "raum"
    pub key: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub name: &'static str,
    pub x: AxisSpec,
    pub y: AxisSpec,
    pub presets: Vec<FieldPreset>,
    /// Controls that the field sets (as an explanation for human and agent).
    pub sets: Vec<&'static str>,
}

/// Template for the progression over time (synth).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerlaufSpec {
    /// Identifier (named by the agent and song templates), stays German.
    pub name: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub beschreibung: &'static str,
    pub laut: Vec<[f32; 2]>,
    pub hell: Vec<[f32; 2]>,
    pub ausklang: f32,
    pub puls: u8,
    pub pulstiefe: f32,
}

const CHARAKTER_X: &str = "charakter.x";
const CHARAKTER_Y: &str = "charakter.y";

fn fp(name: &'static str, x: f32, y: f32) -> FieldPreset {
    FieldPreset { name, x, y }
}

fn axis(param: &'static str, label: &'static str, words: [&'static str; 4]) -> AxisSpec {
    AxisSpec { param, label, words }
}

/// Axes and starting points of the character field per instrument. The names of
/// the starting points are identifiers and are not translated; `tid!` still makes
/// them keys, so that the UI can translate them for display.
fn charakter_field(kind: InstrumentKind) -> (AxisSpec, AxisSpec, Vec<FieldPreset>) {
    let (x, y) = (CHARAKTER_X, CHARAKTER_Y);
    match kind {
        InstrumentKind::Drums => (
            axis(x, tk!("Weight"), [tk!("crisp"), tk!("juicy"), tk!("full"), tk!("powerful")]),
            axis(y, tk!("Complexity"), [tk!("simple"), tk!("catchy"), tk!("layered"), tk!("complex")]),
            vec![fp(tid!("Techno"), 0.22, 0.42), fp(tid!("House"), 0.42, 0.28), fp(tid!("Lo-Fi"), 0.33, 0.08), fp(tid!("Rock"), 0.58, 0.62), fp(tid!("Disco"), 0.48, 0.45), fp(tid!("808"), 0.84, 0.18), fp(tid!("Trap"), 0.95, 0.55), fp(tid!("Hardstyle"), 1.0, 0.92)],
        ),
        InstrumentKind::Synth => (
            axis(x, tk!("Fullness"), [tk!("delicate"), tk!("soft"), tk!("wide"), tk!("powerful")]),
            axis(y, tk!("Complexity"), [tk!("pure"), tk!("lively"), tk!("shimmering"), tk!("iridescent")]),
            vec![fp(tid!("Glas"), 0.15, 0.75), fp(tid!("Wärme"), 0.5, 0.2), fp(tid!("Puls"), 0.3, 0.62), fp(tid!("Streicher"), 0.6, 0.45), fp(tid!("Chor"), 0.62, 0.68), fp(tid!("Ozean"), 0.82, 0.58), fp(tid!("Kathedrale"), 0.92, 0.4), fp(tid!("Nebel"), 0.78, 0.92)],
        ),
        InstrumentKind::Pluck => (
            axis(x, tk!("Fullness"), [tk!("short"), tk!("delicate"), tk!("full"), tk!("sustained")]),
            axis(y, tk!("Shine"), [tk!("soft"), tk!("round"), tk!("bright"), tk!("brilliant")]),
            vec![fp(tid!("Gedämpft"), 0.12, 0.15), fp(tid!("Warm"), 0.72, 0.32), fp(tid!("Harfe"), 0.85, 0.55), fp(tid!("Hell"), 0.35, 0.82), fp(tid!("Kristall"), 0.6, 0.97)],
        ),
        InstrumentKind::Organ => (
            axis(x, tk!("Weight"), [tk!("delicate"), tk!("quiet"), tk!("strong"), tk!("Plenum")]),
            axis(y, tk!("Overtones"), [tk!("fundamental"), tk!("round"), tk!("overtone-rich"), tk!("gleaming")]),
            vec![fp(tid!("Flöten"), 0.25, 0.3), fp(tid!("Prinzipal"), 0.5, 0.12), fp(tid!("Cornet"), 0.6, 0.65), fp(tid!("Pedal"), 0.92, 0.1), fp(tid!("Plenum"), 0.95, 0.9)],
        ),
        InstrumentKind::Harpsichord => (
            axis(x, tk!("Fullness"), [tk!("muted"), tk!("lean"), tk!("full"), tk!("majestic")]),
            axis(y, tk!("Brilliance"), [tk!("soft"), tk!("round"), tk!("pointed"), tk!("brilliant")]),
            vec![fp(tid!("Laute"), 0.08, 0.25), fp("8′", 0.43, 0.5), fp("8′+4′", 0.8, 0.6), fp(tid!("Brillant"), 0.75, 0.95)],
        ),
        InstrumentKind::Bass => (
            axis(x, tk!("Weight"), [tk!("crisp"), tk!("tight"), tk!("rich"), tk!("powerful")]),
            axis(y, tk!("Bite"), [tk!("clean"), tk!("round"), tk!("biting"), tk!("aggressive")]),
            vec![fp(tid!("Finger"), 0.4, 0.3), fp(tid!("Pluck-Bass"), 0.22, 0.6), fp(tid!("Acid"), 0.3, 0.92), fp(tid!("Growl"), 0.82, 0.8), fp(tid!("Sub-Bass"), 0.95, 0.06)],
        ),
        InstrumentKind::Brass => (
            axis(x, tk!("Size"), [tk!("small"), tk!("slender"), tk!("broad"), tk!("massive")]),
            axis(y, tk!("Blare"), [tk!("soft"), tk!("round"), tk!("brilliant"), tk!("blaring")]),
            vec![fp(tid!("Trompete"), 0.12, 0.72), fp(tid!("Flügelhorn"), 0.28, 0.18), fp(tid!("Posaune"), 0.55, 0.62), fp(tid!("Horn"), 0.7, 0.28), fp(tid!("Tuba"), 0.95, 0.35), fp(tid!("Big Band"), 0.2, 0.96)],
        ),
        InstrumentKind::Woodwind => (
            axis(x, tk!("Size"), [tk!("small"), tk!("slender"), tk!("broad"), tk!("massive")]),
            axis(y, tk!("Reed"), [tk!("airy"), tk!("pure"), tk!("reedy"), tk!("nasal")]),
            vec![fp(tid!("Flöte"), 0.15, 0.06), fp(tid!("Klarinette"), 0.45, 0.42), fp(tid!("Oboe"), 0.25, 0.92), fp(tid!("Saxofon"), 0.55, 0.72), fp(tid!("Fagott"), 0.9, 0.62)],
        ),
    }
}

/// Home position of the character point per instrument (the defaults derive from it).
fn charakter_default(kind: InstrumentKind) -> (f32, f32) {
    match kind {
        InstrumentKind::Drums => (0.45, 0.4),
        InstrumentKind::Synth => (0.5, 0.4),
        InstrumentKind::Pluck => (0.45, 0.5),
        InstrumentKind::Organ => (0.55, 0.3),
        InstrumentKind::Harpsichord => (0.43, 0.5),
        InstrumentKind::Bass => (0.42, 0.5),
        InstrumentKind::Brass => (0.12, 0.72),
        InstrumentKind::Woodwind => (0.15, 0.06),
    }
}

fn c01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// Controls of the instrument for a point in the character field (x, y each 0…1).
pub fn charakter_params(kind: InstrumentKind, x: f32, y: f32) -> Vec<(&'static str, f32)> {
    let (x, y) = (c01(x), c01(y));
    match kind {
        InstrumentKind::Drums => vec![
            ("kick.grundton", 36.0 - 7.0 * x),
            ("kick.punch", c01(0.85 - 0.45 * x + 0.1 * y)),
            ("kick.laenge", c01(0.2 + 0.75 * x)),
            ("kick.klick", c01(0.75 - 0.6 * x + 0.15 * y)),
            ("kick.waerme", c01(0.1 + 0.5 * x + 0.3 * y)),
            ("snare.kessel", 56.7 - 6.0 * x),
            ("snare.teppich", c01(0.35 + 0.5 * y)),
            ("snare.laenge", c01(0.2 + 0.5 * x)),
            ("snare.schaerfe", c01(0.4 + 0.45 * y - 0.15 * x)),
            ("clap.helligkeit", c01(0.35 + 0.4 * y)),
            ("clap.laenge", c01(0.25 + 0.5 * x)),
            ("hat.helligkeit", c01(0.45 + 0.4 * y)),
            ("hat.laenge", c01(0.18 + 0.25 * x)),
            ("hat.offen", c01(0.35 + 0.4 * x)),
            ("tom.grundton", 47.0 - 9.0 * x),
            ("tom.laenge", c01(0.3 + 0.55 * x)),
        ],
        InstrumentKind::Synth => vec![
            ("stimmen", c01(0.15 + 0.85 * x)),
            ("sub", c01(0.75 * x * x)),
            ("verstimmung", c01(0.1 + 0.2 * x + 0.6 * y)),
            ("wellenform", c01(0.2 + 0.6 * y)),
            ("schimmer", c01(0.55 * y * (1.0 - 0.4 * x))),
            ("filter", c01(0.38 + 0.15 * y + 0.07 * x)),
            ("resonanz", c01(0.05 + 0.45 * y)),
            ("bewegung", c01(0.05 + 0.75 * y)),
            ("tempo", c01(0.15 + 0.45 * y)),
        ],
        InstrumentKind::Pluck => vec![
            ("helligkeit", c01(0.15 + 0.8 * y)),
            ("anschlag", c01(0.2 + 0.7 * y)),
            ("abklingen", c01(0.15 + 0.8 * x)),
            ("koerper", c01(0.15 + 0.7 * x - 0.15 * y)),
        ],
        InstrumentKind::Organ => vec![
            ("subbass", c01((x - 0.55) / 0.45) * 0.9),
            ("prinzipal", c01(0.25 + 0.75 * x)),
            ("floete", c01(0.7 - 0.35 * x + 0.1 * y)),
            ("oktave", c01(0.05 + 0.5 * y + 0.35 * x * y)),
            ("quinte", c01((y - 0.45) * 1.6) * (0.4 + 0.6 * x)),
            ("mixtur", c01((y - 0.55) * 2.2) * (0.3 + 0.7 * x)),
            ("chiff", c01(0.25 + 0.35 * y)),
        ],
        InstrumentKind::Harpsichord => vec![
            ("achtfuss", 1.0),
            ("laute", c01(1.0 - 3.0 * x)),
            ("vierfuss", c01((x - 0.5) * 2.0)),
            ("nachklang", c01(0.2 + 0.7 * x)),
            ("kiel", c01(0.2 + 0.8 * y)),
        ],
        InstrumentKind::Bass => vec![
            ("sub", c01(0.05 + 0.85 * x)),
            ("abklingen", c01(0.2 + 0.7 * x)),
            ("filter", c01(0.4 - 0.15 * x + 0.15 * y)),
            ("wellenform", c01(0.1 + 0.7 * y)),
            ("resonanz", c01(0.05 + 0.85 * y * y)),
            ("biss", c01(0.8 * y * y + 0.1 * x * y)),
            ("anschlag", c01(0.35 + 0.55 * y - 0.1 * x)),
        ],
        // x: trumpet ↔ tuba, y: soft ↔ blaring
        InstrumentKind::Brass => vec![
            ("koerper", x),
            ("schmettern", c01(0.15 + 0.85 * y)),
            ("helligkeit", c01(0.35 - 0.2 * x + 0.5 * y)),
            ("ansatz", c01(0.35 + 0.5 * y - 0.2 * x)),
            ("vibrato", c01(0.04 + 0.1 * (1.0 - y))),
            ("hohl", c01(0.05 + 0.15 * x * (1.0 - y))),
            ("luft", c01(0.04 + 0.1 * (1.0 - y))),
        ],
        // x: flute ↔ bassoon, y: airy ↔ nasal; the clarinet's hollow sound lives around its place
        InstrumentKind::Woodwind => {
            let to_clarinet = ((x - 0.45).powi(2) + (y - 0.42).powi(2)).sqrt();
            vec![
                ("koerper", x),
                ("luft", c01(0.75 - 0.75 * y)),
                ("hohl", c01(1.0 - 3.0 * to_clarinet)),
                ("helligkeit", c01(0.15 + 0.6 * y - 0.15 * x)),
                ("schmettern", c01(0.1 + 0.5 * y)),
                ("ansatz", c01(0.4 + 0.4 * y)),
                ("vibrato", c01(0.26 - 0.16 * x)),
            ]
        }
    }
}

/// The three fields of an instrument.
pub fn fields(kind: InstrumentKind) -> Vec<FieldSpec> {
    let (cx, cy, cp) = charakter_field(kind);
    let sets = charakter_params(kind, 0.5, 0.5).into_iter().map(|(k, _)| k).collect();
    vec![
        FieldSpec { key: "charakter", name: tk!("Character"), x: cx, y: cy, presets: cp, sets },
        FieldSpec {
            key: "klangfarbe",
            name: tk!("Timbre"),
            x: axis("farbe", tk!("Color"), [tk!("dark"), tk!("warm"), tk!("clear"), tk!("bright")]),
            y: axis("rauheit", tk!("Roughness"), [tk!("smooth"), tk!("velvety"), tk!("grainy"), tk!("rough")]),
            presets: vec![fp(tid!("Samt"), 0.25, 0.12), fp(tid!("Neutral"), 0.5, 0.04), fp(tid!("Glanz"), 0.85, 0.1), fp(tid!("Röhre"), 0.4, 0.45), fp(tid!("Staub"), 0.18, 0.72), fp(tid!("Kante"), 0.75, 0.62), fp(tid!("Fuzz"), 0.55, 0.95)],
            sets: vec!["farbe", "rauheit"],
        },
        FieldSpec {
            key: "raum",
            name: tk!("Room"),
            x: axis("breite", tk!("Width"), [tk!("narrow"), tk!("centered"), tk!("wide"), tk!("vast")]),
            y: axis("raum", tk!("Distance"), [tk!("near"), tk!("direct"), tk!("spacious"), tk!("far")]),
            presets: vec![fp(tid!("Mono"), 0.0, 0.05), fp(tid!("Studio"), 0.3, 0.12), fp(tid!("Bühne"), 0.55, 0.35), fp(tid!("Saal"), 0.75, 0.6), fp(tid!("Kirche"), 0.85, 0.9), fp(tid!("Weit"), 1.0, 0.45)],
            sets: vec!["breite", "raum"],
        },
    ]
}

/// Sets a point in a field: only the controls of that field change.
pub fn apply_field(inst: &mut Instrument, field: &str, x: f32, y: f32) -> Result<(), String> {
    let (x, y) = (c01(x), c01(y));
    match field {
        "charakter" => {
            inst.params.insert(CHARAKTER_X.into(), x);
            inst.params.insert(CHARAKTER_Y.into(), y);
            for (k, v) in charakter_params(inst.kind, x, y) {
                inst.params.insert(k.into(), v);
            }
        }
        "klangfarbe" => {
            inst.params.insert("farbe".into(), x);
            inst.params.insert("rauheit".into(), y);
        }
        "raum" => {
            inst.params.insert("breite".into(), x);
            inst.params.insert("raum".into(), y);
        }
        _ => return Err(tr!("Unknown field \"{field}\" (charakter, klangfarbe, raum)", field = field)),
    }
    Ok(())
}

/// Starting point of a field by name (case-insensitive).
pub fn field_preset(kind: InstrumentKind, field: &str, name: &str) -> Result<(f32, f32), String> {
    let f = fields(kind).into_iter().find(|f| f.key == field).ok_or_else(|| tr!("Unknown field \"{field}\"", field = field))?;
    f.presets.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim())).map(|p| (p.x, p.y)).ok_or_else(|| {
        tr!("No starting point \"{name}\" in field {field} (available: {list})",
            name = name,
            field = klang_i18n::translate(f.name),
            list = f.presets.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")
        )
    })
}

fn verlauf_specs() -> Vec<VerlaufSpec> {
    VERLAUF_PRESETS
        .iter()
        .map(|p| VerlaufSpec { name: p.name, beschreibung: p.beschreibung, laut: p.laut.to_vec(), hell: p.hell.to_vec(), ausklang: p.ausklang, puls: p.puls, pulstiefe: p.pulstiefe })
        .collect()
}

/// Sets a progression template (synth only): curves and progression controls.
pub fn apply_verlauf(inst: &mut Instrument, name: &str) -> Result<(), String> {
    if inst.kind != InstrumentKind::Synth {
        return Err(tr!("Envelopes are only available for the synth."));
    }
    let p = VERLAUF_PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim())).ok_or_else(|| {
        tr!("No envelope \"{name}\" (available: {list})", name = name, list = VERLAUF_PRESETS.iter().map(|p| p.name).collect::<Vec<_>>().join(", "))
    })?;
    inst.curves.insert("laut".into(), p.laut.to_vec());
    inst.curves.insert("hell".into(), p.hell.to_vec());
    inst.params.insert("verlauf.ausklang".into(), p.ausklang);
    inst.params.insert("verlauf.puls".into(), p.puls as f32);
    inst.params.insert("verlauf.pulstiefe".into(), p.pulstiefe);
    Ok(())
}

/// Validates drawn curves: "laut"/"hell", 2–24 points, time 0–12 s ascending, values 0…1.
pub fn validate_curves(given: &BTreeMap<String, Vec<[f32; 2]>>) -> Result<BTreeMap<String, Vec<[f32; 2]>>, String> {
    let mut out = BTreeMap::new();
    for (k, pts) in given {
        if k != "laut" && k != "hell" {
            return Err(tr!("Unknown curve \"{curve}\" (laut, hell)", curve = k));
        }
        if pts.len() < 2 || pts.len() > 24 {
            return Err(tr!("Curve \"{curve}\": 2 to 24 points", curve = k));
        }
        let mut last = -1.0f32;
        let mut clean = Vec::with_capacity(pts.len());
        for [t, v] in pts {
            if !t.is_finite() || !v.is_finite() {
                return Err(tr!("Curve \"{curve}\": numbers only", curve = k));
            }
            let t = t.clamp(0.0, 12.0).max(last);
            last = t;
            clean.push([t, v.clamp(0.0, 1.0)]);
        }
        out.insert(k.clone(), clean);
    }
    Ok(out)
}

// ---------------------------------------------------------------- Instruments

/// Warmth and detuning (sound shaping), color and roughness (timbre), width
/// and distance (room) – the same controls everywhere, so they are easy to remember.
fn shaping(waerme: f32, schwebung: f32, raum: f32, breite: f32) -> Vec<ParamSpec> {
    let mut v = vec![
        p("waerme", tk!("Warmth"), tid!("Klangformung"), waerme, tk!("clear"), tk!("warm"), tk!("Fullness in the low mids, softer highs and gentle tube saturation")),
        p("schwebung", tk!("Detuning"), tid!("Klangformung"), schwebung, tk!("pure"), tk!("wavering"), tk!("Slightly detuned copies (chorus): wider and livelier, like several strings")),
    ];
    v.extend(colour_and_space(raum, breite));
    v
}

/// Timbre and room (for drums too).
fn colour_and_space(raum: f32, breite: f32) -> Vec<ParamSpec> {
    vec![
        p("farbe", tk!("Color"), tid!("Klangfarbe"), 0.5, tk!("dark"), tk!("bright"), tk!("Tilt filter: dark lowers the highs, bright raises them (center = neutral)")),
        p("rauheit", tk!("Roughness"), tid!("Klangfarbe"), 0.0, tk!("smooth"), tk!("rough"), tk!("Fast flutter of volume, saturation and grain – clean ↔ dirty")),
        p("breite", tk!("Width"), tid!("Raum"), breite, tk!("narrow"), tk!("wide"), tk!("Stereo width; the lows stay in the center")),
        p("raum", tk!("Distance"), tid!("Raum"), raum, tk!("near"), tk!("far"), tk!("Amount of reverb; from a distance also quieter and duller – from studio to church")),
    ]
}

/// Invisible controls: point in the character field.
fn karte(kind: InstrumentKind) -> Vec<ParamSpec> {
    let (x, y) = charakter_default(kind);
    let mut a = p(CHARAKTER_X, tk!("Character (horizontal)"), tid!("Karte"), x, "", "", tk!("Horizontal position in the Character field"));
    let mut b = p(CHARAKTER_Y, tk!("Character (vertical)"), tid!("Karte"), y, "", "", tk!("Vertical position in the Character field"));
    a.hidden = true;
    b.hidden = true;
    vec![a, b]
}

/// Drums: how the keys play (no slider – a switch of its own in the Sound window).
pub const KEYS_MODE: &str = "tasten";

fn keys_mode() -> ParamSpec {
    let mut p = p(
        KEYS_MODE,
        tk!("Keys"),
        tid!("Tasten"),
        0.0,
        tk!("drum kit"),
        tk!("pitch"),
        tk!("How the keys play: 0 = drum kit (each drum key its drum, every other key a tuned drum), 1 = pitch (every key a tuned drum at its pitch). Tuned drums: kick drum below C3, tom up to B4, snare from C5"),
    );
    p.hidden = true;
    p
}

fn hidden(key: &'static str, label: &'static str, min: f32, max: f32, default: f32, meaning: &'static str) -> ParamSpec {
    ParamSpec { key, label, group: tid!("Verlauf"), min, max, default, left: "", right: "", note: false, meaning, hidden: true }
}

// ---------------------------------------------------------------- Distortion
//
// The first stage of the sound shaping (`klang_dsp::distortion`): a kind and four
// controls, stored as the instrument's controls `verzerrer.*` – saved with the project,
// undone like every sound change, in "My sounds". No sliders in the fine-tuning: the
// Sound window has a box of its own with the kinds and the presets.

pub const DIST_ART: &str = "verzerrer.art";
pub const DIST_DRIVE: &str = "verzerrer.drive";
pub const DIST_TON: &str = "verzerrer.ton";
pub const DIST_MIX: &str = "verzerrer.mix";
pub const DIST_FORM: &str = "verzerrer.form";

fn distortion_params() -> Vec<ParamSpec> {
    let g = tid!("Verzerrer");
    let mut v = vec![
        ParamSpec {
            key: DIST_ART,
            label: tk!("Distortion"),
            group: g,
            min: 0.0,
            max: KINDS as f32,
            default: 0.0,
            left: tk!("off"),
            right: "",
            note: false,
            meaning: tk!("Kind of distortion: 0 off, 1 tube, 2 fuzz, 3 wavefolder, 4 bitcrusher, 5 filter sweep, 6 octave shimmer"),
            hidden: true,
        },
        p(DIST_DRIVE, tk!("Drive"), g, 0.5, tk!("gentle"), tk!("hot"), tk!("How hard the distortion is driven – the loudness stays the same")),
        p(DIST_TON, tk!("Tone"), g, 0.5, tk!("dark"), tk!("bright"), tk!("Brightness after the distortion (filter sweep: where the filter wanders)")),
        p(DIST_MIX, tk!("Mix"), g, 1.0, tk!("dry"), tk!("wet"), tk!("Share of the distorted sound; 0 = off")),
        p(DIST_FORM, tk!("Shape"), g, 0.5, "", "", tk!("Depends on the kind: tube asymmetry, fuzz octave, wavefolder shift, bitcrusher sample rate, filter sweep speed, shimmer amount")),
    ];
    for p in &mut v {
        p.hidden = true;
    }
    v
}

/// A kind of distortion as the Sound window and the agent see it: its controls'
/// names and the words at their ends.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DistortionKindSpec {
    pub art: u8,
    #[serde(serialize_with = "ser_tr")]
    pub name: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub description: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub drive: &'static str,
    #[serde(serialize_with = "ser_tr_pair")]
    pub drive_words: [&'static str; 2],
    #[serde(serialize_with = "ser_tr_pair")]
    pub tone_words: [&'static str; 2],
    #[serde(serialize_with = "ser_tr")]
    pub form: &'static str,
    #[serde(serialize_with = "ser_tr_pair")]
    pub form_words: [&'static str; 2],
}

/// A distortion that sounds like something right away.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DistortionPreset {
    /// Identifier, stays German (like the starting points of the fields).
    pub name: &'static str,
    #[serde(serialize_with = "ser_tr")]
    pub description: &'static str,
    pub art: u8,
    pub drive: f32,
    pub ton: f32,
    pub mix: f32,
    pub form: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct DistortionSpec {
    pub kinds: Vec<DistortionKindSpec>,
    pub presets: Vec<DistortionPreset>,
}

fn ser_tr_pair<S: Serializer>(words: &[&str; 2], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(words.iter().map(|w| klang_i18n::translate(w)))
}

pub fn distortion_kinds() -> Vec<DistortionKindSpec> {
    let k = |art: Kind, name, description, drive, drive_words, tone_words, form, form_words| DistortionKindSpec {
        art: art as u8,
        name,
        description,
        drive,
        drive_words,
        tone_words,
        form,
        form_words,
    };
    let (gentle, dark) = ([tk!("gentle"), tk!("hot")], [tk!("dark"), tk!("bright")]);
    vec![
        k(Kind::Tube, tk!("Tube"), tk!("Warm saturation like a tube amp: fuller and rounder, gently compressed"), tk!("Drive"), gentle, dark, tk!("Asymmetry"), [tk!("symmetric"), tk!("lopsided")]),
        k(Kind::Fuzz, tk!("Fuzz"), tk!("Hard, woolly distortion with long sustain; the tone scoops the mids"), tk!("Sustain"), [tk!("moderate"), tk!("extreme")], dark, tk!("Octave"), [tk!("plain"), tk!("octave up")]),
        k(Kind::Fold, tk!("Wavefolder"), tk!("Folds the wave back on itself: glassy, metallic overtones that grow with the drive"), tk!("Folds"), [tk!("few"), tk!("many")], dark, tk!("Shift"), [tk!("round"), tk!("hollow")]),
        k(Kind::Crush, tk!("Bitcrusher"), tk!("Fewer bits and a lower sample rate: grainy lo-fi"), tk!("Crush"), [tk!("fine"), tk!("coarse")], dark, tk!("Sample rate"), [tk!("high"), tk!("low")]),
        k(Kind::Sweep, tk!("Filter sweep"), tk!("Saturation into a resonant filter that wanders slowly up and down: pads that breathe"), tk!("Drive"), gentle, [tk!("low"), tk!("high")], tk!("Speed"), [tk!("slow"), tk!("fast")]),
        k(Kind::Shimmer, tk!("Octave shimmer"), tk!("Saturation with an octave above that keeps climbing: a glowing halo above chords"), tk!("Drive"), gentle, dark, tk!("Halo"), [tk!("subtle"), tk!("lavish")]),
    ]
}

/// Presets: (name, description, kind, drive, tone, mix, form).
const DISTORTION_PRESETS: &[(&str, &str, Kind, f32, f32, f32, f32)] = &[
    (tid!("Röhrenglut"), tk!("Warm tube glow: fuller chords that stay clear"), Kind::Tube, 0.35, 0.45, 1.0, 0.6),
    (tid!("Heiße Röhre"), tk!("Driven tube: crunchy and singing"), Kind::Tube, 0.75, 0.55, 0.9, 0.85),
    (tid!("Fuzzwand"), tk!("A wall of fuzz for shoegaze chords"), Kind::Fuzz, 0.8, 0.35, 0.8, 0.0),
    (tid!("Oktavfuzz"), tk!("Fuzz with the octave above: biting and bright"), Kind::Fuzz, 0.6, 0.65, 0.85, 0.9),
    (tid!("Glasfalter"), tk!("Glassy, bell-like overtones blended into the sound"), Kind::Fold, 0.3, 0.6, 0.6, 0.15),
    (tid!("Metallfalter"), tk!("Hollow, metallic folds"), Kind::Fold, 0.85, 0.45, 0.75, 0.6),
    (tid!("8-Bit"), tk!("Retro game console"), Kind::Crush, 0.75, 0.7, 1.0, 0.55),
    (tid!("Alter Sampler"), tk!("Grainy and dark, like an old sampler"), Kind::Crush, 0.42, 0.3, 0.9, 0.3),
    (tid!("Atmende Fläche"), tk!("Slow filter sweep: the pad breathes"), Kind::Sweep, 0.3, 0.45, 0.9, 0.25),
    (tid!("Wah-Welle"), tk!("A faster sweep that sings like a voice"), Kind::Sweep, 0.55, 0.6, 1.0, 0.7),
    (tid!("Lichtkranz"), tk!("A glowing octave halo above the chords"), Kind::Shimmer, 0.2, 0.65, 0.75, 0.7),
    (tid!("Glanzwolke"), tk!("A dense cloud climbing octave after octave"), Kind::Shimmer, 0.5, 0.45, 0.85, 1.0),
];

pub fn distortion_presets() -> Vec<DistortionPreset> {
    DISTORTION_PRESETS
        .iter()
        .map(|&(name, description, kind, drive, ton, mix, form)| DistortionPreset { name, description, art: kind as u8, drive, ton, mix, form })
        .collect()
}

pub fn distortion_spec() -> DistortionSpec {
    DistortionSpec { kinds: distortion_kinds(), presets: distortion_presets() }
}

/// Kind of distortion by number or name (German or English, any case): 0 = off.
pub fn distortion_kind(name: &str) -> Option<u8> {
    let n = name.trim();
    if let Ok(v) = n.parse::<u8>() {
        return (v <= KINDS).then_some(v);
    }
    let low = n.to_lowercase();
    if ["off", "aus", "0", "none", "keiner", "keine"].contains(&low.as_str()) {
        return Some(0);
    }
    let words: [(&str, Kind); 12] = [
        ("tube", Kind::Tube), ("röhre", Kind::Tube), ("fuzz", Kind::Fuzz), ("wavefolder", Kind::Fold), ("falter", Kind::Fold),
        ("bitcrusher", Kind::Crush), ("filter sweep", Kind::Sweep), ("filter-sweep", Kind::Sweep), ("sweep", Kind::Sweep),
        ("octave shimmer", Kind::Shimmer), ("oktav-shimmer", Kind::Shimmer), ("shimmer", Kind::Shimmer),
    ];
    words.iter().find(|(w, _)| *w == low).map(|(_, k)| *k as u8).or_else(|| {
        distortion_kinds().iter().find(|k| klang_i18n::translate(k.name).to_lowercase() == low).map(|k| k.art)
    })
}

/// Sets a distortion preset (by name, any case) – only the distortion's controls change.
pub fn apply_distortion(inst: &mut Instrument, name: &str) -> Result<(), String> {
    let &(_, _, kind, drive, ton, mix, form) = DISTORTION_PRESETS.iter().find(|p| p.0.eq_ignore_ascii_case(name.trim()) || p.0.to_lowercase() == name.trim().to_lowercase()).ok_or_else(|| {
        tr!("No distortion preset \"{name}\" (available: {list})", name = name, list = DISTORTION_PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", "))
    })?;
    for (k, v) in [(DIST_ART, kind as u8 as f32), (DIST_DRIVE, drive), (DIST_TON, ton), (DIST_MIX, mix), (DIST_FORM, form)] {
        inst.params.insert(k.into(), v);
    }
    Ok(())
}

/// The track's distortion (missing controls: off, drive 0.5, tone 0.5, mix 1, shape 0.5).
pub fn distortion_of(inst: Option<&Instrument>) -> Distortion {
    let v = |k: &str, d: f32| {
        let x = param(inst, k, d);
        if x.is_finite() { x.clamp(0.0, 1.0) } else { d }
    };
    let art = param(inst, DIST_ART, 0.0);
    Distortion {
        art: if art.is_finite() { art.round().clamp(0.0, KINDS as f32) as u8 } else { 0 },
        drive: v(DIST_DRIVE, 0.5),
        ton: v(DIST_TON, 0.5),
        mix: v(DIST_MIX, 1.0),
        form: v(DIST_FORM, 0.5),
    }
}

/// Instrument description without fields (controls, preview, keys).
fn base_spec(kind: InstrumentKind) -> InstrumentSpec {
    let keyboard_previews = || vec![pv("akkord", tk!("Chord")), pv("tonleiter", tk!("Scale")), pv("einzelton", tk!("Single note"))];
    let (name, description, params, previews, keys): (&'static str, &'static str, Vec<ParamSpec>, Vec<PreviewSpec>, Vec<KeySpec>) = match kind {
        InstrumentKind::Pluck => (
            tk!("Pluck"),
            tk!("Plucked string (Karplus-Strong): guitar, harp, finger bass"),
            [
                p("helligkeit", tk!("Brightness"), tid!("Klang"), 0.55, tk!("dark"), tk!("bright"), tk!("Damping of the high partials in the string")),
                p("abklingen", tk!("Decay"), tid!("Klang"), 0.5, tk!("short"), tk!("long"), tk!("How long the note rings out")),
                p("koerper", tk!("Body"), tid!("Klang"), 0.4, tk!("thin"), tk!("warm"), tk!("Strength of the body resonances (air, wood, sheen)")),
                p("anschlag", tk!("Velocity"), tid!("Klang"), 0.5, tk!("soft"), tk!("hard"), tk!("Excitation: finger/felt at the middle of the string ↔ pick close to the bridge")),
            ]
            .into_iter()
            .chain(shaping(0.35, 0.25, 0.3, 0.35))
            .collect(),
            keyboard_previews(),
            vec![],
        ),
        InstrumentKind::Drums => (
            tk!("Drums"),
            tk!("Synthetic drum kit – each key is a drum (C2 kick drum, D2 snare, D♯2 clap, F♯2/A♯2 hi-hat, F2/A2/C3 toms), every other key a tuned drum at its pitch"),
            [
                keys_mode(),
                pn("kick.grundton", tk!("Fundamental"), tid!("Bassdrum"), 24.0, 52.0, 33.0, tk!("Pitch the kick drum settles on – choose one that fits the key of the bass")),
                p("kick.punch", tk!("Punch"), tid!("Bassdrum"), 0.6, tk!("soft"), tk!("punchy"), tk!("Amount and speed of the pitch drop")),
                p("kick.laenge", tk!("Length"), tid!("Bassdrum"), 0.5, tk!("short"), tk!("long"), tk!("Decay time")),
                p("kick.klick", tk!("Click"), tid!("Bassdrum"), 0.4, tk!("round"), tk!("clicky"), tk!("Attack noise of the beater")),
                p("kick.waerme", tk!("Warmth"), tid!("Bassdrum"), 0.3, tk!("clean"), tk!("driven"), tk!("Saturation")),
                pn("snare.kessel", tk!("Shell tone"), tid!("Snare"), 45.0, 67.0, 54.0, tk!("Tuning of the snare shell")),
                p("snare.teppich", tk!("Snare wires"), tid!("Snare"), 0.6, tk!("dry"), tk!("rattling"), tk!("Amount of rattle from the snare wires")),
                p("snare.laenge", tk!("Length"), tid!("Snare"), 0.4, tk!("short"), tk!("long"), tk!("Decay time")),
                p("snare.schaerfe", tk!("Sharpness"), tid!("Snare"), 0.5, tk!("dull"), tk!("sharp"), tk!("Frequency range of the rattle")),
                p("clap.helligkeit", tk!("Brightness"), tid!("Clap"), 0.5, tk!("dark"), tk!("bright"), tk!("Timbre of the clap")),
                p("clap.laenge", tk!("Length"), tid!("Clap"), 0.4, tk!("short"), tk!("long"), tk!("Decay/room")),
                p("hat.helligkeit", tk!("Brightness"), tid!("Hi-Hat"), 0.6, tk!("dark"), tk!("bright"), tk!("Timbre of the cymbals")),
                p("hat.laenge", tk!("Length closed"), tid!("Hi-Hat"), 0.3, tk!("short"), tk!("long"), tk!("Closed hi-hat")),
                p("hat.offen", tk!("Length open"), tid!("Hi-Hat"), 0.5, tk!("short"), tk!("long"), tk!("Open hi-hat (choked by the next hi-hat)")),
                pn("tom.grundton", tk!("Fundamental"), tid!("Toms"), 36.0, 55.0, 43.0, tk!("Low tom; mid +5, high +10 semitones")),
                p("tom.laenge", tk!("Length"), tid!("Toms"), 0.5, tk!("short"), tk!("long"), tk!("Decay time of the toms")),
            ]
            .into_iter()
            .chain(colour_and_space(0.12, 0.15))
            .collect(),
            vec![
                pv("beat", tk!("Beat")), pv("kick", tk!("Kick drum")), pv("snare", tk!("Snare")), pv("clap", tk!("Clap")),
                pv("hihat", tk!("Hi-hat")), pv("hihat-offen", tk!("Open hi-hat")), pv("toms", tk!("Toms")),
            ],
            [
                drums::KICK, drums::RIM, drums::SNARE, drums::CLAP, drums::TOM_LOW, drums::HAT_CLOSED, drums::TOM_MID, drums::HAT_OPEN, drums::TOM_HIGH,
                drums::CRASH, drums::RIDE, drums::COWBELL, drums::SHAKER,
            ]
                .iter()
                // names like "Kick", "Closed hi-hat": their keys are in the preview patterns and rhythm rows
                .filter_map(|&m| drums::piece_name(m).map(|(short, name)| KeySpec { midi: m, short, name }))
                .collect(),
        ),
        InstrumentKind::Bass => (
            tk!("Bass"),
            tk!("Bass synthesizer: oscillator, sub-oscillator, resonant low-pass with envelope, saturation, glide"),
            [
                p("wellenform", tk!("Waveform"), tid!("Oszillator"), 0.5, tk!("round"), tk!("sharp"), tk!("Sine ↔ saw ↔ square")),
                p("sub", tk!("Sub"), tid!("Oszillator"), 0.4, tk!("thin"), tk!("low"), tk!("Sine one octave lower")),
                p("filter", tk!("Filter"), tid!("Filter"), 0.35, tk!("dark"), tk!("bright"), tk!("Cutoff frequency of the low-pass")),
                p("resonanz", tk!("Resonance"), tid!("Filter"), 0.3, tk!("soft"), tk!("quacky"), tk!("Emphasis at the cutoff frequency")),
                p("anschlag", tk!("Velocity"), tid!("Hüllkurve"), 0.5, tk!("soft"), tk!("crisp"), tk!("Filter envelope and attack")),
                p("abklingen", tk!("Decay"), tid!("Hüllkurve"), 0.5, tk!("short"), tk!("long"), tk!("Decay time and sustain level")),
                p("biss", tk!("Bite"), tid!("Charakter"), 0.2, tk!("clean"), tk!("distorted"), tk!("Saturation/distortion")),
                p("glide", tk!("Glide"), tid!("Charakter"), 0.0, tk!("off"), tk!("gliding"), tk!("Glide between legato notes")),
            ]
            .into_iter()
            .chain(shaping(0.3, 0.0, 0.05, 0.0))
            .collect(),
            vec![pv("basslinie", tk!("Bassline")), pv("einzelton", tk!("Single note"))],
            vec![],
        ),
        InstrumentKind::Organ => (
            tk!("Organ"),
            tk!("Pipe organ (additive): stops 16′, 8′, 4′, 2⅔′, 2′ and mixture, pipe speech, tremulant – for chorales and fugues"),
            [
                p("subbass", tk!("Subbass 16′"), tid!("Register"), 0.0, tk!("off"), tk!("full"), tk!("Stop one octave lower – the foundation in the pedal")),
                p("prinzipal", tk!("Principal 8′"), tid!("Register"), 0.8, tk!("off"), tk!("full"), tk!("The organ's foundation stop: strong tone with overtones")),
                p("floete", tk!("Flute 4′"), tid!("Register"), 0.5, tk!("off"), tk!("full"), tk!("Soft flute one octave higher")),
                p("quinte", tk!("Quint 2⅔′"), tid!("Register"), 0.0, tk!("off"), tk!("full"), tk!("Third partial – adds a horn-like color")),
                p("oktave", tk!("Octave 2′"), tid!("Register"), 0.3, tk!("off"), tk!("full"), tk!("Two octaves higher – shine")),
                p("mixtur", tk!("Mixture"), tid!("Register"), 0.0, tk!("off"), tk!("gleaming"), tk!("High overtone series – the crown of the plenum")),
                p("chiff", tk!("Chiff"), tid!("Ansprache"), 0.4, tk!("soft"), tk!("chiffy"), tk!("Breath noise as the pipes start to speak")),
                p("tremulant", tk!("Tremulant"), tid!("Ansprache"), 0.0, tk!("calm"), tk!("trembling"), tk!("Fluctuation of the wind (gentle trembling)")),
            ]
            .into_iter()
            .chain(shaping(0.2, 0.15, 0.5, 0.45))
            .collect(),
            keyboard_previews(),
            vec![],
        ),
        InstrumentKind::Harpsichord => (
            tk!("Harpsichord"),
            tk!("Quill instrument: plucked strings with 8′ and 4′ choirs and a lute stop – the sound of the Well-Tempered Clavier"),
            [
                p("achtfuss", tk!("8′ choir"), tid!("Register"), 1.0, tk!("off"), tk!("full"), tk!("String choir at normal pitch")),
                p("vierfuss", tk!("4′ choir"), tid!("Register"), 0.0, tk!("off"), tk!("full"), tk!("String choir one octave higher – silvery, fuller")),
                p("laute", tk!("Lute stop"), tid!("Register"), 0.0, tk!("off"), tk!("muted"), tk!("Felt on the strings: short and soft like a lute")),
                p("kiel", tk!("Quill"), tid!("Klang"), 0.6, tk!("soft"), tk!("pointed"), tk!("Pluck of the quill: soft ↔ brilliant")),
                p("nachklang", tk!("Sustain"), tid!("Klang"), 0.5, tk!("short"), tk!("long"), tk!("How long the string rings")),
            ]
            .into_iter()
            .chain(shaping(0.15, 0.15, 0.35, 0.4))
            .collect(),
            keyboard_previews(),
            vec![],
        ),
        InstrumentKind::Brass | InstrumentKind::Woodwind => {
            let brass = kind == InstrumentKind::Brass;
            let mut params = vec![
                p("helligkeit", tk!("Brightness"), tid!("Klang"), 0.5, tk!("dark"), tk!("bright"), tk!("How many overtones sound when played softly")),
                p("schmettern", tk!("Blare"), tid!("Klang"), 0.5, tk!("round"), tk!("blaring"), tk!("How much brighter and edgier the tone gets the louder it is played")),
                p("hohl", tk!("Hollow"), tid!("Klang"), 0.1, tk!("full"), tk!("hollow"), tk!("Odd overtones like a clarinet (cylindrical bore)")),
                p("luft", tk!("Breath"), tid!("Klang"), 0.1, tk!("clean"), tk!("airy"), tk!("Breath noise in the tone")),
                p("koerper", tk!("Size"), tid!("Klang"), 0.25, tk!("small"), tk!("large"), tk!("Body and response: small and bright like a trumpet or flute ↔ large and dark like a tuba or bassoon")),
                p("ansatz", tk!("Response"), tid!("Ansprache"), 0.55, tk!("soft"), tk!("crisp"), if brass {
                    tk!("How fast the note speaks – the lips start slightly flat and settle on the pitch")
                } else {
                    tk!("How fast the note speaks – with a puff of air at the start")
                }),
                p("vibrato", tk!("Vibrato"), tid!("Ansprache"), 0.1, tk!("none"), tk!("wide"), tk!("Vibrato that sets in after the attack")),
            ];
            if brass {
                params.push(p("daempfer", tk!("Brass mute"), tid!("Ansprache"), 0.0, tk!("open bell"), tk!("muted"), tk!("A mute in the bell: thin and nasal, like a muted trumpet")));
            }
            (
                if brass { tk!("Brass") } else { tk!("Woodwinds") },
                if brass {
                    tk!("Brass instruments: trumpet, flugelhorn, trombone, horn, tuba – buzzing lips, the tone gets brighter and brassier the louder it is played")
                } else {
                    tk!("Woodwinds: flute, clarinet, oboe, saxophone, bassoon – from airy to reedy, with breath and vibrato")
                },
                // a single wind instrument: no detuned copies by default, a little warmer, a little more room
                params.into_iter().chain(shaping(0.35, 0.0, 0.42, 0.3)).collect(),
                vec![pv("tonleiter", tk!("Scale")), pv("akkord", tk!("Chord")), pv("einzelton", tk!("Single note"))],
                vec![],
            )
        }
        InstrumentKind::Synth => (
            tk!("Synth"),
            tk!("Synthesizer for pads and long sounds: detuned oscillators, sub and shimmer, filter – with a drawn envelope (volume, brightness, pulse in time)"),
            [
                p("stimmen", tk!("Voices"), tid!("Oszillatoren"), 0.5, tk!("one"), tk!("seven"), tk!("Slightly detuned voices per note (unison)")),
                p("verstimmung", tk!("Detune"), tid!("Oszillatoren"), 0.35, tk!("pure"), tk!("wavering"), tk!("Spread of the voices, up to 30 cents")),
                p("wellenform", tk!("Waveform"), tid!("Oszillatoren"), 0.45, tk!("round"), tk!("sharp"), tk!("Sine ↔ saw ↔ square")),
                p("sub", tk!("Sub"), tid!("Oszillatoren"), 0.25, tk!("thin"), tk!("low"), tk!("Sine one octave lower")),
                p("schimmer", tk!("Shimmer"), tid!("Oszillatoren"), 0.15, tk!("matte"), tk!("gleaming"), tk!("Saw one octave higher")),
                p("filter", tk!("Filter"), tid!("Filter"), 0.45, tk!("dark"), tk!("bright"), tk!("Base setting of the low-pass – the \"Brightness\" curve acts on it")),
                p("resonanz", tk!("Resonance"), tid!("Filter"), 0.2, tk!("soft"), tk!("singing"), tk!("Emphasis at the cutoff frequency")),
                p("bewegung", tk!("Motion"), tid!("Bewegung"), 0.25, tk!("calm"), tk!("undulating"), tk!("Slow up and down in the filter")),
                p("tempo", tk!("Tempo"), tid!("Bewegung"), 0.3, tk!("slow"), tk!("fast"), tk!("Speed of the motion (0.05–6 Hz)")),
                hidden("verlauf.ausklang", tk!("Release"), 0.05, 6.0, 1.6, tk!("Seconds until silence after release")),
                hidden("verlauf.puls", tk!("Pulse"), 0.0, 3.0, 0.0, tk!("Pulse in time: 0 off, 1 quarters, 2 eighths, 3 sixteenths")),
                hidden("verlauf.pulstiefe", tk!("Pulse depth"), 0.0, 1.0, 0.0, tk!("How far the pulse lowers the volume")),
            ]
            .into_iter()
            .chain(shaping(0.2, 0.1, 0.45, 0.6))
            .collect(),
            vec![pv("akkord", tk!("Chord")), pv("folge", tk!("Chord progression")), pv("einzelton", tk!("Single note"))],
            vec![],
        ),
    };
    InstrumentSpec { kind, name, description, params, presets: vec![], previews, keys, fields: vec![], verlauf: vec![], distortion: DistortionSpec { kinds: vec![], presets: vec![] } }
}

pub fn spec(kind: InstrumentKind) -> InstrumentSpec {
    let mut s = base_spec(kind);
    s.params.extend(karte(kind));
    s.params.extend(distortion_params());
    s.distortion = distortion_spec();
    // Defaults of the character controls = mapping at the home position
    let (dx, dy) = charakter_default(kind);
    for (k, v) in charakter_params(kind, dx, dy) {
        if let Some(ps) = s.params.iter_mut().find(|p| p.key == k) {
            ps.default = (v * 100.0).round() / 100.0;
        }
    }
    s.fields = fields(kind);
    // Presets = starting points of the character field (with the values they set)
    s.presets = s.fields[0]
        .presets
        .iter()
        .map(|fp| PresetSpec {
            name: fp.name,
            params: charakter_params(kind, fp.x, fp.y).into_iter().chain([(CHARAKTER_X, fp.x), (CHARAKTER_Y, fp.y)]).collect(),
        })
        .collect();
    if kind == InstrumentKind::Synth {
        s.verlauf = verlauf_specs();
    }
    s
}

pub fn specs() -> Vec<InstrumentSpec> {
    [InstrumentKind::Pluck, InstrumentKind::Organ, InstrumentKind::Harpsichord, InstrumentKind::Bass, InstrumentKind::Synth, InstrumentKind::Brass, InstrumentKind::Woodwind, InstrumentKind::Drums]
        .into_iter()
        .map(spec)
        .collect()
}

/// Name of the instrument in the chosen language (for track names and messages).
pub fn kind_name(kind: InstrumentKind) -> String {
    klang_i18n::translate(base_spec(kind).name)
}

/// Instrument with default values.
pub fn default_instrument(kind: InstrumentKind) -> Instrument {
    let s = spec(kind);
    let mut inst = Instrument { kind, preset: "standard".into(), params: s.params.iter().map(|p| (p.key.to_string(), p.default)).collect(), curves: BTreeMap::new() };
    if kind == InstrumentKind::Synth {
        let v = Verlauf::default();
        inst.curves.insert("laut".into(), v.laut);
        inst.curves.insert("hell".into(), v.hell);
    }
    inst
}

/// Validates and clamps values for an instrument; unknown names are an error.
pub fn validate_params(kind: InstrumentKind, given: &BTreeMap<String, f32>) -> Result<BTreeMap<String, f32>, String> {
    let s = spec(kind);
    let mut out = BTreeMap::new();
    for (k, v) in given {
        let Some(ps) = s.params.iter().find(|p| p.key == k) else {
            let allowed: Vec<&str> = s.params.iter().map(|p| p.key).collect();
            return Err(tr!("Unknown parameter \"{param}\" for {instrument}. Allowed: {allowed}",
                param = k,
                instrument = klang_i18n::translate(s.name),
                allowed = allowed.join(", ")
            ));
        };
        if !v.is_finite() {
            return Err(tr!("\"{param}\" must be a number", param = k));
        }
        out.insert(k.clone(), v.clamp(ps.min, ps.max));
    }
    Ok(out)
}

fn param(inst: Option<&Instrument>, key: &str, default: f32) -> f32 {
    inst.and_then(|i| i.params.get(key).copied()).unwrap_or(default)
}

pub fn pluck_params(inst: Option<&Instrument>) -> PluckParams {
    let d = PluckParams::default();
    PluckParams {
        brightness: param(inst, "helligkeit", d.brightness),
        decay: param(inst, "abklingen", d.decay),
        body: param(inst, "koerper", d.body),
        attack: param(inst, "anschlag", d.attack),
    }
}

pub fn drum_kit(inst: Option<&Instrument>) -> DrumKit {
    let d = DrumKit::default();
    let v = |k: &str, def: f32| param(inst, k, def);
    DrumKit {
        kick: KickParams {
            grundton: v("kick.grundton", d.kick.grundton),
            punch: v("kick.punch", d.kick.punch),
            laenge: v("kick.laenge", d.kick.laenge),
            klick: v("kick.klick", d.kick.klick),
            waerme: v("kick.waerme", d.kick.waerme),
        },
        snare: SnareParams {
            kessel: v("snare.kessel", d.snare.kessel),
            teppich: v("snare.teppich", d.snare.teppich),
            laenge: v("snare.laenge", d.snare.laenge),
            schaerfe: v("snare.schaerfe", d.snare.schaerfe),
        },
        clap: ClapParams { helligkeit: v("clap.helligkeit", d.clap.helligkeit), laenge: v("clap.laenge", d.clap.laenge) },
        hat: HatParams { helligkeit: v("hat.helligkeit", d.hat.helligkeit), laenge: v("hat.laenge", d.hat.laenge), offen: v("hat.offen", d.hat.offen) },
        tom: TomParams { grundton: v("tom.grundton", d.tom.grundton), laenge: v("tom.laenge", d.tom.laenge) },
        pitched: drums_pitched(inst),
    }
}

/// Whether a drum track plays every key by pitch (instead of a drum per drum key).
pub fn drums_pitched(inst: Option<&Instrument>) -> bool {
    kind_of(inst) == InstrumentKind::Drums && param(inst, KEYS_MODE, 0.0) >= 0.5
}

/// Sound of a brass or woodwind track (missing controls: the instrument's defaults).
pub fn wind_params(inst: Option<&Instrument>) -> WindParams {
    let kind = kind_of(inst);
    let v = |k: &str| param(inst, k, spec_default(kind, k));
    WindParams {
        brass: kind != InstrumentKind::Woodwind,
        helligkeit: v("helligkeit"),
        schmettern: v("schmettern"),
        hohl: v("hohl"),
        luft: v("luft"),
        ansatz: v("ansatz"),
        vibrato: v("vibrato"),
        koerper: v("koerper"),
        daempfer: if kind == InstrumentKind::Brass { v("daempfer") } else { 0.0 },
    }
}

pub fn bass_params(inst: Option<&Instrument>) -> BassParams {
    let d = BassParams::default();
    let v = |k: &str, def: f32| param(inst, k, def);
    BassParams {
        wellenform: v("wellenform", d.wellenform),
        filter: v("filter", d.filter),
        resonanz: v("resonanz", d.resonanz),
        anschlag: v("anschlag", d.anschlag),
        abklingen: v("abklingen", d.abklingen),
        sub: v("sub", d.sub),
        biss: v("biss", d.biss),
        glide: v("glide", d.glide),
    }
}

pub fn organ_params(inst: Option<&Instrument>) -> OrganParams {
    let d = OrganParams::default();
    let v = |k: &str, def: f32| param(inst, k, def);
    OrganParams {
        subbass: v("subbass", d.subbass),
        prinzipal: v("prinzipal", d.prinzipal),
        floete: v("floete", d.floete),
        quinte: v("quinte", d.quinte),
        oktave: v("oktave", d.oktave),
        mixtur: v("mixtur", d.mixtur),
        chiff: v("chiff", d.chiff),
        tremulant: v("tremulant", d.tremulant),
    }
}

pub fn harpsichord_params(inst: Option<&Instrument>) -> HarpsichordParams {
    let d = HarpsichordParams::default();
    let v = |k: &str, def: f32| param(inst, k, def);
    HarpsichordParams {
        achtfuss: v("achtfuss", d.achtfuss),
        vierfuss: v("vierfuss", d.vierfuss),
        laute: v("laute", d.laute),
        kiel: v("kiel", d.kiel),
        nachklang: v("nachklang", d.nachklang),
    }
}

pub fn synth_params(inst: Option<&Instrument>) -> SynthParams {
    let d = SynthParams::default();
    let v = |k: &str, def: f32| param(inst, k, def);
    SynthParams {
        stimmen: v("stimmen", d.stimmen),
        verstimmung: v("verstimmung", d.verstimmung),
        wellenform: v("wellenform", d.wellenform),
        sub: v("sub", d.sub),
        schimmer: v("schimmer", d.schimmer),
        filter: v("filter", d.filter),
        resonanz: v("resonanz", d.resonanz),
        bewegung: v("bewegung", d.bewegung),
        tempo: v("tempo", d.tempo),
    }
}

/// Drawn progression of the synth (if anything is missing, "swell" applies).
pub fn verlauf(inst: Option<&Instrument>) -> Verlauf {
    let d = Verlauf::default();
    let curve = |k: &str, def: Vec<[f32; 2]>| inst.and_then(|i| i.curves.get(k)).filter(|c| !c.is_empty()).cloned().unwrap_or(def);
    Verlauf {
        laut: curve("laut", d.laut),
        hell: curve("hell", d.hell),
        ausklang: param(inst, "verlauf.ausklang", d.ausklang).clamp(0.05, 6.0),
        puls: param(inst, "verlauf.puls", 0.0).round().clamp(0.0, 3.0) as u8,
        pulstiefe: param(inst, "verlauf.pulstiefe", 0.0).clamp(0.0, 1.0),
    }
}

pub fn kind_of(inst: Option<&Instrument>) -> InstrumentKind {
    inst.map(|i| i.kind).unwrap_or_default()
}

/// Whether the track transposition changes the pitch (for the drum kit the key
/// selects the drum; drums played by pitch transpose).
pub fn transposes(inst: Option<&Instrument>) -> bool {
    kind_of(inst) != InstrumentKind::Drums || drums_pitched(inst)
}

/// Tuning the track's pitch gives every hit of a drum track in the drum kit (semitones):
/// there the keys are the drums, so the track's pitch tunes them instead of moving them.
pub fn kit_tune(inst: Option<&Instrument>, pitch_semitones: f32) -> f32 {
    if transposes(inst) { 0.0 } else { pitch_semitones }
}

/// Value of a sound-shaping control (if missing, the instrument's default applies).
fn shaping_value(inst: Option<&Instrument>, key: &str) -> f32 {
    let kind = kind_of(inst);
    let has = spec(kind).params.iter().any(|p| p.key == key);
    if has { param(inst, key, spec_default(kind, key)).clamp(0.0, 1.0) } else { 0.0 }
}

/// Share that the engine sends into the reverb (control "Room").
pub fn reverb_send(inst: Option<&Instrument>) -> f32 {
    reverb_send_at(shaping_value(inst, "raum"))
}

/// Share into the reverb for a "Room" value (0 near … 1 far) – also the distance in the room.
pub fn reverb_send_at(raum: f32) -> f32 {
    raum.clamp(0.0, 1.0) * 0.6
}

/// The track's sound generator for the live mixer.
pub fn patch(inst: Option<&Instrument>) -> Patch {
    match kind_of(inst) {
        InstrumentKind::Pluck => Patch::Pluck(pluck_params(inst)),
        InstrumentKind::Drums => Patch::Drums(drum_kit(inst)),
        InstrumentKind::Bass => Patch::Bass(bass_params(inst)),
        InstrumentKind::Organ => Patch::Organ(organ_params(inst)),
        InstrumentKind::Harpsichord => Patch::Harpsichord(harpsichord_params(inst)),
        InstrumentKind::Synth => Patch::Synth(synth_params(inst), verlauf(inst)),
        InstrumentKind::Brass | InstrumentKind::Woodwind => Patch::Wind(wind_params(inst)),
    }
}

/// The track's sound shaping: distortion, warmth, shimmer, roughness, color, distance and width
/// (the reverb is added by the engine, see [`reverb_send`]).
pub fn shaping_of(inst: Option<&Instrument>) -> Shaping {
    Shaping {
        waerme: shaping_value(inst, "waerme"),
        schwebung: shaping_value(inst, "schwebung"),
        rauheit: shaping_value(inst, "rauheit"),
        farbe: shaping_value(inst, "farbe"),
        raum: shaping_value(inst, "raum"),
        breite: shaping_value(inst, "breite"),
        verzerrer: distortion_of(inst),
    }
}

/// Rendered track: mid and – with width – side (stereo, see `PlacedClip`).
pub struct Rendered {
    pub mid: Vec<f32>,
    pub side: Option<Vec<f32>>,
}

/// Renders notes with the track's sound generator and sound shaping – the same
/// voices the mixer plays live (for previews and the wave view). `spb` =
/// seconds per beat (pulse of the synth).
pub fn render_track(inst: Option<&Instrument>, notes: &[NoteSpec], total_secs: f32, sr: f32, spb: f32) -> Rendered {
    let (mid, side) = live::render(&patch(inst), &shaping_of(inst), notes, total_secs, sr, spb);
    Rendered { mid, side }
}

/// Like [`render_track`], but only the mid (mono) – for previews without stereo.
pub fn render_instrument(inst: Option<&Instrument>, notes: &[NoteSpec], total_secs: f32, sr: f32) -> Vec<f32> {
    render_track(inst, notes, total_secs, sr, 0.5).mid
}

/// Waveform overview for the UI: test sound of the instrument,
/// per column (minimum, maximum).
#[derive(Clone, Debug, Serialize)]
pub struct WaveView {
    pub secs: f32,
    pub peaks: Vec<[f32; 2]>,
    /// End of the held note (decay follows), seconds
    pub held: f32,
    pub testton: String,
}

pub fn wave_view(inst: &Instrument, spb: f32, columns: usize) -> WaveView {
    let (notes, secs, held, testton): (Vec<NoteSpec>, f32, f32, String) = match inst.kind {
        InstrumentKind::Drums => (vec![NoteSpec::new(0.0, 0.5, drums::KICK as f32, 0.95)], 1.2, 0.5, tr!("Kick drum")),
        InstrumentKind::Synth => {
            let v = verlauf(Some(inst));
            let last = v.laut.last().map(|p| p[0]).unwrap_or(0.0).max(v.hell.last().map(|p| p[0]).unwrap_or(0.0));
            let held = (last + 0.8).clamp(2.0, 8.0);
            let notes = [57.0, 60.0, 64.0].iter().map(|&m| NoteSpec::new(0.0, held, m, 0.85)).collect();
            (notes, held, held, tr!("A minor chord, held"))
        }
        InstrumentKind::Bass => (vec![NoteSpec::new(0.0, 1.2, 33.0, 0.95)], 1.6, 1.2, tr!("Note {note}", note = "A1")),
        InstrumentKind::Organ => (vec![NoteSpec::new(0.0, 1.5, 60.0, 0.85)], 2.0, 1.5, tr!("Note {note}", note = "c′")),
        InstrumentKind::Brass => (vec![NoteSpec::new(0.0, 1.5, 58.0, 0.85)], 2.0, 1.5, tr!("Note {note}", note = "B♭3")),
        InstrumentKind::Woodwind => (vec![NoteSpec::new(0.0, 1.5, 67.0, 0.8)], 2.0, 1.5, tr!("Note {note}", note = "G4")),
        _ => (vec![NoteSpec::new(0.0, 2.0, 57.0, 0.9)], 2.6, 2.0, tr!("Note {note}", note = "A3")),
    };
    // Overview: half the sample rate is enough (all filters lie below it)
    let sr = 24_000.0;
    let r = render_track(Some(inst), &notes, secs, sr, spb);
    let x = &r.mid;
    let total = (x.len() as f32 / sr).max(0.1);
    let per = (x.len() / columns.max(1)).max(1);
    let peaks = x
        .chunks(per)
        .map(|c| [c.iter().copied().fold(0.0f32, f32::min), c.iter().copied().fold(0.0f32, f32::max)])
        .collect();
    WaveView { secs: total, peaks, held, testton }
}

// ---------------------------------------------------------------- Patterns

/// One bar to try out (beats relative to the start of the bar).
pub fn pattern(kind: InstrumentKind) -> Vec<Note> {
    let n = |pitch: u8, start: f64, len: f64, vel: u8| Note::new(pitch, start, len, vel);
    match kind {
        InstrumentKind::Drums => {
            let mut v = vec![n(drums::KICK, 0.0, 0.25, 120), n(drums::KICK, 1.75, 0.25, 100), n(drums::KICK, 2.5, 0.25, 110),
                n(drums::SNARE, 1.0, 0.25, 115), n(drums::SNARE, 3.0, 0.25, 115)];
            for i in 0..8 {
                let t = i as f64 * 0.5;
                if t == 3.5 {
                    v.push(n(drums::HAT_OPEN, t, 0.25, 90));
                } else {
                    v.push(n(drums::HAT_CLOSED, t, 0.25, if i % 2 == 0 { 95 } else { 70 }));
                }
            }
            v
        }
        InstrumentKind::Bass => vec![
            n(33, 0.0, 0.5, 115), n(33, 0.75, 0.25, 90), n(45, 1.0, 0.5, 105), n(33, 1.5, 0.5, 100),
            n(36, 2.0, 0.75, 110), n(38, 3.0, 0.5, 105), n(31, 3.5, 0.5, 100),
        ],
        InstrumentKind::Pluck => vec![
            n(60, 0.0, 0.5, 100), n(64, 0.5, 0.5, 90), n(67, 1.0, 0.5, 95), n(72, 1.5, 0.5, 90),
            n(67, 2.0, 0.5, 95), n(64, 2.5, 0.5, 90), n(60, 3.0, 1.0, 100),
        ],
        // Chorale-like cadence in half notes (bass, tenor, alto, soprano): C – G/H
        InstrumentKind::Organ => vec![
            n(48, 0.0, 2.0, 90), n(55, 0.0, 2.0, 85), n(64, 0.0, 2.0, 85), n(72, 0.0, 2.0, 90),
            n(47, 2.0, 2.0, 90), n(55, 2.0, 2.0, 85), n(62, 2.0, 2.0, 85), n(67, 2.0, 2.0, 90),
        ],
        // Sustained chord (A minor)
        InstrumentKind::Synth => vec![n(57, 0.0, 3.8, 85), n(60, 0.0, 3.8, 80), n(64, 0.0, 3.8, 80)],
        // A fanfare: rising triad, held top note
        InstrumentKind::Brass => vec![
            n(58, 0.0, 0.45, 100), n(62, 0.5, 0.45, 95), n(65, 1.0, 0.7, 105), n(62, 1.75, 0.25, 90), n(65, 2.0, 0.45, 100), n(70, 2.5, 1.4, 115),
        ],
        // A flowing line in eighths
        InstrumentKind::Woodwind => vec![
            n(67, 0.0, 0.5, 90), n(69, 0.5, 0.5, 85), n(71, 1.0, 0.5, 90), n(74, 1.5, 0.5, 88), n(72, 2.0, 0.5, 85), n(71, 2.5, 0.5, 85), n(69, 3.0, 1.0, 90),
        ],
        // Broken chords as in a prelude
        InstrumentKind::Harpsichord => vec![
            n(48, 0.0, 2.0, 90), n(52, 0.25, 1.75, 85), n(55, 0.5, 0.25, 85), n(60, 0.75, 0.25, 85), n(64, 1.0, 0.25, 90),
            n(55, 1.25, 0.25, 85), n(60, 1.5, 0.25, 85), n(64, 1.75, 0.25, 85),
            n(48, 2.0, 2.0, 90), n(52, 2.25, 1.75, 85), n(55, 2.5, 0.25, 85), n(60, 2.75, 0.25, 85), n(64, 3.0, 0.25, 90),
            n(55, 3.25, 0.25, 85), n(60, 3.5, 0.25, 85), n(64, 3.75, 0.25, 85),
        ],
    }
}

/// One bar for drums played by pitch: an 808 bass line, a tom melody and two
/// high snares (C minor) – all three ranges of the tuned drums.
pub fn tuned_drum_pattern() -> Vec<Note> {
    let n = |pitch: u8, start: f64, vel: u8| Note::new(pitch, start, 0.25, vel);
    vec![
        n(36, 0.0, 120), n(36, 0.75, 95), n(43, 1.5, 110), n(39, 2.5, 105), n(34, 3.25, 100),
        n(60, 0.5, 90), n(63, 1.0, 95), n(67, 2.0, 95), n(70, 3.0, 100), n(67, 3.5, 85),
        n(72, 1.0, 105), n(75, 3.0, 110),
    ]
}

/// One bar to try out for a track's instrument (drums by pitch: [`tuned_drum_pattern`]).
pub fn pattern_for(inst: Option<&Instrument>) -> Vec<Note> {
    if drums_pitched(inst) { tuned_drum_pattern() } else { pattern(kind_of(inst)) }
}

/// Pattern repeated over several bars (for new tracks). The synth plays
/// a chord progression (Am – F – C – G), one chord per bar.
pub fn pattern_bars(kind: InstrumentKind, bars: usize, beats_per_bar: f64) -> Vec<Note> {
    if kind == InstrumentKind::Synth {
        const FOLGE: [[u8; 3]; 4] = [[57, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]];
        return (0..bars)
            .flat_map(|b| FOLGE[b % 4].iter().map(move |&m| Note::new(m, b as f64 * beats_per_bar, beats_per_bar * 0.95, 85)))
            .collect();
    }
    let one = pattern(kind);
    (0..bars)
        .flat_map(|b| one.iter().map(move |n| Note { start_beats: n.start_beats + b as f64 * beats_per_bar, ..n.clone() }))
        .collect()
}

/// Note (beats) → note to play (seconds) with expression.
pub fn note_spec(n: &Note, spb: f32, shift: f32) -> NoteSpec {
    NoteSpec {
        start_secs: n.start_beats as f32 * spb,
        dur_secs: n.length_beats as f32 * spb,
        midi: n.pitch as f32 + shift,
        velocity: n.velocity as f32 / 127.0,
        vibrato: n.vibrato,
        brightness: n.brightness,
        bend: n.bend,
        tune: n.tune,
    }
}

fn notes_to_specs(notes: &[Note], spb: f32, shift: f32) -> Vec<NoteSpec> {
    notes.iter().map(|n| note_spec(n, spb, shift)).collect()
}

/// Preview pattern: notes in seconds and total length.
pub fn preview_notes(inst: Option<&Instrument>, key: &str, bpm: f64, shift: f32) -> (Vec<NoteSpec>, f32) {
    let spb = (60.0 / bpm) as f32;
    let one = |midi: u8, secs: f32| (vec![NoteSpec::new(0.0, secs * 0.8, midi as f32, 0.95)], secs);
    match kind_of(inst) {
        InstrumentKind::Pluck | InstrumentKind::Organ | InstrumentKind::Harpsichord | InstrumentKind::Brass | InstrumentKind::Woodwind => {
            let base = match kind_of(inst) {
                InstrumentKind::Organ => 60.0,
                InstrumentKind::Brass => 58.0 - 12.0 * (param(inst, "koerper", 0.25) >= 0.8) as u8 as f32,
                InstrumentKind::Woodwind => 67.0 - 12.0 * (param(inst, "koerper", 0.15) >= 0.75) as u8 as f32,
                _ => 57.0,
            };
            let n = |start: f32, dur: f32, iv: f32, vel: f32| NoteSpec::new(start, dur, base + shift + iv, vel);
            match key {
                "akkord" => {
                    let mut v: Vec<NoteSpec> = [0.0, 4.0, 7.0, 12.0].iter().enumerate().map(|(i, &iv)| n(i as f32 * 0.22, 0.5, iv, 0.8)).collect();
                    v.extend([0.0, 4.0, 7.0, 12.0].iter().map(|&iv| n(1.0, 1.6, iv, 0.7)));
                    (v, 3.0)
                }
                "tonleiter" => {
                    let steps = [0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0, 12.0];
                    (steps.iter().enumerate().map(|(i, &iv)| n(i as f32 * 0.25, 0.3, iv, 0.8)).collect(), 2.6)
                }
                _ => (vec![n(0.0, 1.8, 0.0, 0.9)], 2.4),
            }
        }
        // By pitch: kick drum, snare and toms in their ranges of the keyboard, the beat as a tuned riff.
        InstrumentKind::Drums if drums_pitched(inst) => {
            let n = |start: f32, m: f32| NoteSpec::new(start, 0.25, m + shift, 0.9);
            match key {
                "kick" => (vec![n(0.0, 36.0)], 1.2),
                "snare" => (vec![n(0.0, 74.0)], 0.8),
                "toms" => (vec![n(0.0, 67.0), n(0.3, 64.0), n(0.6, 60.0)], 1.8),
                _ => {
                    let riff: Vec<Note> = (0..2).flat_map(|b| tuned_drum_pattern().into_iter().map(move |x| Note { start_beats: x.start_beats + b as f64 * 4.0, ..x })).collect();
                    (notes_to_specs(&riff, spb, shift), 8.0 * spb + 1.2)
                }
            }
        }
        InstrumentKind::Drums => match key {
            "kick" => one(drums::KICK, 1.2),
            "snare" => one(drums::SNARE, 0.8),
            "clap" => one(drums::CLAP, 0.8),
            "hihat" => one(drums::HAT_CLOSED, 0.5),
            "hihat-offen" => one(drums::HAT_OPEN, 1.0),
            "toms" => (
                [drums::TOM_HIGH, drums::TOM_MID, drums::TOM_LOW]
                    .iter()
                    .enumerate()
                    .map(|(i, &m)| NoteSpec::new(i as f32 * 0.3, 0.25, m as f32, 0.9))
                    .collect(),
                1.8,
            ),
            _ => (notes_to_specs(&pattern_bars(InstrumentKind::Drums, 2, 4.0), spb, 0.0), 8.0 * spb + 0.6),
        },
        InstrumentKind::Bass => match key {
            "einzelton" => (vec![NoteSpec::new(0.0, 1.5, 33.0 + shift, 0.95)], 1.8),
            _ => (notes_to_specs(&pattern_bars(InstrumentKind::Bass, 2, 4.0), spb, shift), 8.0 * spb + 0.3),
        },
        InstrumentKind::Synth => {
            let n = |start: f32, dur: f32, m: f32| NoteSpec::new(start, dur, m + shift, 0.8);
            match key {
                "folge" => (notes_to_specs(&pattern_bars(InstrumentKind::Synth, 4, 4.0), spb, shift), 16.0 * spb + 1.5),
                "einzelton" => (vec![n(0.0, 2.5, 57.0)], 4.0),
                _ => (vec![n(0.0, 3.0, 57.0), n(0.0, 3.0, 60.0), n(0.0, 3.0, 64.0)], 4.6),
            }
        }
    }
}

/// All preview patterns of all instruments (for the MCP schema).
pub fn all_preview_keys() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for k in specs().iter().flat_map(|s| s.previews.iter().map(|p| p.key)) {
        if !v.contains(&k) {
            v.push(k);
        }
    }
    v
}

// ---------------------------------------------------------------- Measurements

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "H"];

pub fn note_name(midi: u8) -> String {
    format!("{}{}", NOTE_NAMES[midi as usize % 12], midi as i32 / 12 - 1)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Messung {
    pub label: String,
    pub wort: String,
    /// 0…1 for the bar display
    pub wert: f32,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundReport {
    #[serde(serialize_with = "ser_tr")]
    pub instrument: &'static str,
    pub params: BTreeMap<String, f32>,
    /// Measurements for UI and agent (word + number).
    pub anzeige: Vec<Messung>,
    /// Short description: property → word.
    pub beschreibung: BTreeMap<String, String>,
    pub testton: String,
}

fn bucket(v: f32, edges: [f32; 2], words: [&'static str; 3]) -> &'static str {
    if v < edges[0] {
        words[0]
    } else if v < edges[1] {
        words[1]
    } else {
        words[2]
    }
}

fn word3(v: f32, words: [&'static str; 3]) -> &'static str {
    bucket(v, [0.34, 0.67], words)
}

/// A measurement; name and word are keys (`tk!`) and are translated here
/// (note names as words stay as they are).
fn messung(label: &str, wort: &str, wert: f32, detail: String) -> Messung {
    Messung { label: klang_i18n::translate(label), wort: klang_i18n::translate(wort), wert: wert.clamp(0.0, 1.0), detail }
}

fn hz(midi: f32) -> f32 {
    klang_dsp::notes::midi_to_hz(midi)
}

const SR: f32 = 48_000.0;

/// Measures the sound of the instrument on test notes.
pub fn report(inst: &Instrument) -> SoundReport {
    let kind = inst.kind;
    let s = spec(kind);
    let params: BTreeMap<String, f32> = s
        .params
        .iter()
        .map(|p| (p.key.to_string(), (param(Some(inst), p.key, p.default) * 100.0).round() / 100.0))
        .collect();
    let (anzeige, testton) = match kind {
        InstrumentKind::Pluck => report_pluck(&pluck_params(Some(inst))),
        InstrumentKind::Drums => report_drums(&drum_kit(Some(inst))),
        InstrumentKind::Bass => report_bass(&bass_params(Some(inst))),
        InstrumentKind::Organ => report_organ(&organ_params(Some(inst))),
        InstrumentKind::Harpsichord => report_harpsichord(&harpsichord_params(Some(inst))),
        InstrumentKind::Synth => report_synth(&synth_params(Some(inst)), &verlauf(Some(inst))),
        InstrumentKind::Brass | InstrumentKind::Woodwind => report_wind(&wind_params(Some(inst))),
    };
    let beschreibung = anzeige.iter().map(|m| (m.label.clone(), m.wort.clone())).collect();
    SoundReport { instrument: s.name, params, anzeige, beschreibung, testton }
}

fn report_pluck(p: &PluckParams) -> (Vec<Messung>, String) {
    const TEST_HZ: f32 = 220.0;
    let x = klang_dsp::synth::pluck(TEST_HZ, 2.5, 1.0, SR, p, 7);
    let f = analyze_sound(&x, SR);
    let rel = f.centroid_hz / TEST_HZ;
    let onset_rel = f.onset_centroid_hz / TEST_HZ;
    // Thresholds calibrated with `cargo test -p klang-dsp print_calibration_grid -- --ignored --nocapture`.
    (
        vec![
            messung(tk!("Brightness"), bucket(rel, [2.4, 3.6], [tk!("dark"), tk!("balanced"), tk!("bright")]), (rel - 1.8) / 5.0, format!("{:.0} Hz", f.centroid_hz)),
            messung(
                tk!("Warmth"),
                bucket(f.low_share, [0.52, 0.61], [tk!("thin"), tk!("medium"), tk!("warm")]),
                (f.low_share - 0.44) / 0.22,
                tr!("{pct}% lows", pct = format!("{:.1}", f.low_share * 100.0)),
            ),
            messung(tk!("Velocity"), bucket(onset_rel, [5.0, 9.0], [tk!("soft"), tk!("medium"), tk!("hard")]), (onset_rel - 1.5) / 12.0, format!("{:.0} Hz", f.onset_centroid_hz)),
            messung(tk!("Decay"), bucket(f.decay_s, [0.6, 1.6], [tk!("short"), tk!("medium"), tk!("long")]), f.decay_s / 3.0, format!("{:.2} s", f.decay_s)),
        ],
        tr!("Test tone {note} ({hz} Hz)", note = "A3", hz = 220),
    )
}

fn report_drums(kit: &DrumKit) -> (Vec<Messung>, String) {
    let kick = drums::kick(SR, &kit.kick, 1.0, 3);
    let kick_pitch = hit_pitches(&kick, SR, &[0.0])[0].midi;
    let kick_f = analyze_sound(&kick, SR);
    let snare = drums::snare(SR, &kit.snare, 1.0, 5);
    let snare_pitch = hit_pitches(&snare, SR, &[0.0])[0].midi;
    let hat = drums::hat(SR, &kit.hat, false, 1.0, 9);
    let hat_f = analyze_sound(&hat, SR);
    let name = |m: Option<f32>| m.map(|m| note_name(m.round().clamp(0.0, 127.0) as u8)).unwrap_or_else(|| "–".into());
    let detail_hz = |m: Option<f32>| m.map(|m| tr!("measured {hz} Hz", hz = format!("{:.1}", hz(m)))).unwrap_or_else(|| tr!("not measurable"));
    (
        vec![
            messung(tk!("Kick pitch"), &name(kick_pitch), (kick_pitch.unwrap_or(24.0) - 24.0) / 28.0, detail_hz(kick_pitch)),
            messung(
                tk!("Kick punch"),
                word3(kit.kick.punch, [tk!("soft"), tk!("medium"), tk!("punchy")]),
                kit.kick.punch,
                tr!("Attack {hz} Hz", hz = format!("{:.0}", kick_f.onset_centroid_hz)),
            ),
            messung(tk!("Kick length"), bucket(kick_f.decay_s, [0.35, 0.8], [tk!("short"), tk!("medium"), tk!("long")]), kick_f.decay_s / 1.3, format!("{:.2} s", kick_f.decay_s)),
            messung(tk!("Snare shell"), &name(snare_pitch), (snare_pitch.unwrap_or(45.0) - 45.0) / 22.0, detail_hz(snare_pitch)),
            messung(
                tk!("Snare wires"),
                word3(kit.snare.teppich, [tk!("dry"), tk!("medium"), tk!("rattling")]),
                kit.snare.teppich,
                tr!("Sharpness {pct}%", pct = format!("{:.0}", kit.snare.schaerfe * 100.0)),
            ),
            messung(tk!("Hi-hat"), word3(kit.hat.helligkeit, [tk!("dark"), tk!("medium"), tk!("bright")]), kit.hat.helligkeit, format!("{:.0} Hz", hat_f.centroid_hz)),
        ],
        tr!("Single hits (kick, snare, hi-hat)"),
    )
}

fn report_organ(p: &OrganParams) -> (Vec<Messung>, String) {
    let x = render_organ(&[NoteSpec::new(0.0, 1.2, 60.0, 0.8)], 1.5, SR, p);
    let f = analyze_sound(&x, SR);
    let rel = f.centroid_hz / 261.6;
    let registers = [("16′", p.subbass), ("8′", p.prinzipal), ("4′", p.floete), ("2⅔′", p.quinte), ("2′", p.oktave), (tk!("Mixture"), p.mixtur)];
    let drawn: Vec<String> = registers.iter().filter(|r| r.1 > 0.05).map(|r| klang_i18n::translate(r.0)).collect();
    let weight = registers.iter().map(|r| r.1).sum::<f32>();
    let tiefe = (p.subbass * 1.0 + p.prinzipal * 0.3) / 1.3;
    (
        vec![
            messung(
                tk!("Registration"),
                bucket(weight, [1.2, 2.6], [tk!("faint"), tk!("medium"), tk!("full organ")]),
                weight / 4.5,
                if drawn.is_empty() { tr!("no stops") } else { drawn.join(" + ") },
            ),
            messung(tk!("Brightness"), bucket(rel, [2.2, 4.5], [tk!("dark"), tk!("balanced"), tk!("gleaming")]), (rel - 1.0) / 7.0, format!("{:.0} Hz", f.centroid_hz)),
            messung(tk!("Depth"), word3(tiefe, [tk!("lean"), tk!("medium"), tk!("stately")]), tiefe, tr!("Subbass {pct}%", pct = format!("{:.0}", p.subbass * 100.0))),
            messung(
                tk!("Speech"),
                word3(p.chiff, [tk!("soft"), tk!("medium"), tk!("chiffy")]),
                p.chiff,
                if p.tremulant > 0.05 { tr!("Tremulant {pct}%", pct = format!("{:.0}", p.tremulant * 100.0)) } else { tr!("no tremulant") },
            ),
        ],
        tr!("Test tone {note} ({hz} Hz)", note = "c'", hz = 262),
    )
}

fn report_harpsichord(p: &HarpsichordParams) -> (Vec<Messung>, String) {
    let x = render_harpsichord(&[NoteSpec::new(0.0, 2.0, 57.0, 0.8)], 2.4, SR, p);
    let f = analyze_sound(&x, SR);
    let rel = f.centroid_hz / 220.0;
    let chor = match (p.achtfuss > 0.05, p.vierfuss > 0.05) {
        (true, true) => "8′ + 4′",
        (true, false) => "8′",
        (false, true) => "4′",
        _ => tk!("no choir"),
    };
    (
        vec![
            messung(
                tk!("Stops"),
                chor,
                (p.achtfuss + p.vierfuss) / 2.0,
                if p.laute > 0.05 { tr!("Lute stop {pct}%", pct = format!("{:.0}", p.laute * 100.0)) } else { tr!("no lute stop") },
            ),
            messung(tk!("Brilliance"), bucket(rel, [5.0, 9.0], [tk!("soft"), tk!("medium"), tk!("brilliant")]), (rel - 2.0) / 10.0, format!("{:.0} Hz", f.centroid_hz)),
            messung(tk!("Sustain"), bucket(f.decay_s, [0.5, 1.2], [tk!("short"), tk!("medium"), tk!("long")]), f.decay_s / 2.0, format!("{:.2} s", f.decay_s)),
        ],
        tr!("Test tone {note} ({hz} Hz)", note = "A3", hz = 220),
    )
}

fn report_synth(p: &SynthParams, v: &Verlauf) -> (Vec<Messung>, String) {
    let notes: Vec<NoteSpec> = [57.0, 60.0, 64.0].iter().map(|&m| NoteSpec::new(0.0, 3.0, m, 0.85)).collect();
    let x = render_synth(&notes, 3.0, SR, p, v, 0.5);
    let f = analyze_sound(&x[(1.0 * SR) as usize..(2.8 * SR) as usize], SR);
    let rel = f.centroid_hz / 220.0;
    // Attack: until the volume curve reaches 90 % of its maximum (within 6 s)
    let peak = (0..600).map(|i| klang_dsp::pad::curve_at(&v.laut, i as f32 * 0.01)).fold(0.0f32, f32::max).max(1e-3);
    let rise = (0..600).map(|i| i as f32 * 0.01).find(|&t| klang_dsp::pad::curve_at(&v.laut, t) >= 0.9 * peak).unwrap_or(6.0);
    let fuelle = (p.stimmen + p.sub) / 2.0;
    let puls = match v.puls {
        1 => tr!("quarters"),
        2 => tr!("eighths"),
        3 => tr!("sixteenths"),
        _ => tr!("no pulse"),
    };
    let stimmen = 1 + (p.stimmen * 6.0).round() as u32;
    (
        vec![
            messung(tk!("Brightness"), bucket(rel, [3.0, 6.0], [tk!("dark"), tk!("balanced"), tk!("bright")]), (rel - 1.5) / 8.0, format!("{:.0} Hz", f.centroid_hz)),
            messung(tk!("Fullness"), word3(fuelle, [tk!("thin"), tk!("medium"), tk!("wide")]), fuelle, trn!(stimmen, "{n} voice per note", "{n} voices per note")),
            messung(tk!("Motion"), word3(p.bewegung, [tk!("calm"), tk!("animated"), tk!("undulating")]), p.bewegung, format!("{:.1} Hz", 0.05 + 5.95 * p.tempo * p.tempo)),
            messung(tk!("Attack"), bucket(rise, [0.15, 1.0], [tk!("instant"), tk!("soft"), tk!("slow")]), (rise / 3.0).min(1.0), format!("{rise:.2} s")),
            messung(tk!("Release"), bucket(v.ausklang, [0.6, 2.0], [tk!("short"), tk!("medium"), tk!("long")]), (v.ausklang / 4.0).min(1.0), format!("{:.1} s · {puls}", v.ausklang)),
        ],
        tr!("A minor chord (held for 3 s)"),
    )
}

/// Wind: brightness soft and loud (the blare is the difference), breath, how fast it speaks.
fn report_wind(p: &WindParams) -> (Vec<Messung>, String) {
    let (midi, name) = if p.brass { (58.0, "B♭3") } else { (67.0, "G4") };
    let f0 = klang_dsp::notes::midi_to_hz(midi);
    let play = |vel: f32| render_wind(&[NoteSpec::new(0.0, 1.0, midi, vel)], 1.0, SR, p);
    let (soft, loud) = (play(0.35), play(1.0));
    let body = |x: &[f32]| analyze_sound(&x[(0.3 * SR) as usize..(0.9 * SR) as usize], SR);
    let (fs, fl) = (body(&soft), body(&loud));
    let attack = analyze_sound(&loud, SR).attack_ms;
    let bright = fl.centroid_hz / f0;
    let blare = fl.centroid_hz / fs.centroid_hz.max(1.0);
    (
        vec![
            messung(tk!("Brightness"), bucket(bright, [2.2, 3.6], [tk!("dark"), tk!("balanced"), tk!("bright")]), (bright - 1.0) / 5.0, format!("{:.0} Hz", fl.centroid_hz)),
            messung(tk!("Blare"), bucket(blare, [1.25, 1.7], [tk!("even"), tk!("growing"), tk!("blaring")]), (blare - 1.0) / 1.5, tr!("soft {soft} Hz → loud {loud} Hz", soft = format!("{:.0}", fs.centroid_hz), loud = format!("{:.0}", fl.centroid_hz))),
            messung(tk!("Breath"), word3(p.luft, [tk!("clean"), tk!("slightly airy"), tk!("airy")]), p.luft, format!("{:.0}%", fl.flatness * 100.0)),
            messung(tk!("Response"), bucket(attack, [25.0, 60.0], [tk!("crisp"), tk!("medium"), tk!("soft")]), 1.0 - attack / 120.0, format!("{attack:.0} ms")),
        ],
        tr!("Test tone {note} ({hz} Hz)", note = name, hz = format!("{f0:.0}")),
    )
}

fn report_bass(p: &BassParams) -> (Vec<Messung>, String) {
    let note = NoteSpec::new(0.0, 1.5, 33.0, 0.95);
    let x = render_bass(&[note], 1.8, SR, p);
    let f = analyze_sound(&x, SR);
    // Measure pitch without sub: the sub oscillator otherwise doubles the period (an octave lower).
    let no_sub = render_bass(&[note], 1.8, SR, &BassParams { sub: 0.0, ..*p });
    let mut pitches: Vec<f32> = detect_pitch(&no_sub[..(1.4 * SR) as usize], SR, &YinConfig::default()).iter().filter_map(|f| f.freq).collect();
    let measured = if pitches.is_empty() { None } else { Some(median(&mut pitches)) };
    (
        vec![
            messung(
                tk!("Fundamental"),
                &measured.map(|h| note_name(klang_dsp::notes::hz_to_midi(h).round() as u8)).unwrap_or_else(|| "–".into()),
                0.3,
                measured.map(|h| tr!("measured {hz} Hz", hz = format!("{h:.1}"))).unwrap_or_else(|| tr!("not measurable")),
            ),
            messung(tk!("Brightness"), word3(p.filter, [tk!("dark"), tk!("medium"), tk!("bright")]), p.filter, format!("{:.0} Hz", f.centroid_hz)),
            messung(tk!("Depth"), word3(p.sub, [tk!("thin"), tk!("medium"), tk!("low")]), p.sub, tr!("Sub-oscillator {pct}%", pct = format!("{:.0}", p.sub * 100.0))),
            messung(
                tk!("Bite"),
                word3(p.biss, [tk!("clean"), tk!("slightly driven"), tk!("distorted")]),
                p.biss,
                tr!("Resonance {pct}%", pct = format!("{:.0}", p.resonanz * 100.0)),
            ),
            messung(
                tk!("Decay"),
                word3(p.abklingen, [tk!("short"), tk!("medium"), tk!("long")]),
                p.abklingen,
                tr!("Decay {secs} s, sustain {pct}%",
                    secs = format!("{:.2}", 0.05 + 0.8 * p.abklingen),
                    pct = format!("{:.0}", (0.3 + 0.6 * p.abklingen) * 100.0)
                ),
            ),
        ],
        tr!("Test tone {note} ({hz} Hz)", note = "A1", hz = 55),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pluck_inst(params: &[(&str, f32)]) -> Instrument {
        let mut i = default_instrument(InstrumentKind::Pluck);
        for (k, v) in params {
            i.params.insert((*k).into(), *v);
        }
        i
    }

    #[test]
    fn calibration_extremes_get_opposite_words() {
        let mid = [("helligkeit", 0.5), ("abklingen", 0.5), ("koerper", 0.5), ("anschlag", 0.5)];
        for (key, label, lo_word, hi_word) in [
            ("helligkeit", "Brightness", "dark", "bright"),
            ("koerper", "Warmth", "thin", "warm"),
            ("anschlag", "Velocity", "soft", "hard"),
            ("abklingen", "Decay", "short", "long"),
        ] {
            let mut lo = mid.to_vec();
            let mut hi = mid.to_vec();
            for (k, v) in lo.iter_mut().chain(hi.iter_mut()) {
                if *k == key {
                    *v = 0.0;
                }
            }
            for (k, v) in hi.iter_mut() {
                if *k == key {
                    *v = 1.0;
                }
            }
            let (a, b) = (report(&pluck_inst(&lo)), report(&pluck_inst(&hi)));
            assert_eq!(a.beschreibung[label], lo_word, "{key} tief");
            assert_eq!(b.beschreibung[label], hi_word, "{key} hoch");
        }
    }

    #[test]
    fn drum_report_measures_the_set_fundamental() {
        let mut inst = default_instrument(InstrumentKind::Drums);
        inst.params.insert("kick.grundton".into(), 31.0); // G1
        let r = report(&inst);
        assert_eq!(r.beschreibung["Kick pitch"], "G1", "{:?}", r.anzeige);
        assert_eq!(r.beschreibung["Snare shell"], "F#3");
    }

    #[test]
    fn melody_on_drums_is_heard_and_the_keys_switch_plays_by_pitch() {
        let melody: Vec<NoteSpec> = [60.0f32, 64.0, 67.0, 72.0].iter().enumerate().map(|(k, &m)| NoteSpec::new(k as f32 * 0.5, 0.4, m, 0.8)).collect();
        let level = |inst: &Instrument| {
            let r = render_track(Some(inst), &melody, 2.0, 48_000.0, 0.5);
            klang_dsp::util::peak(&r.mid)
        };
        // Drum kit (default, rhythm grid and older projects): the melody plays tuned drums instead of silence.
        let mut inst = default_instrument(InstrumentKind::Drums);
        assert!(!drums_pitched(Some(&inst)) && !drum_kit(Some(&inst)).pitched && !transposes(Some(&inst)));
        assert!(level(&inst) > 0.1, "{}", level(&inst));
        // in the drum kit the track's pitch tunes the hits (it can't move them to other drums)
        assert_eq!(kit_tune(Some(&inst), 5.0), 5.0);
        assert_eq!(kit_tune(Some(&default_instrument(InstrumentKind::Bass)), 5.0), 0.0);
        // By pitch: the switch reaches the synthesis and the track transposes.
        inst.params.insert(KEYS_MODE.into(), 1.0);
        assert!(drums_pitched(Some(&inst)) && drum_kit(Some(&inst)).pitched && transposes(Some(&inst)));
        assert!(level(&inst) > 0.1);
        assert_eq!(kit_tune(Some(&inst), 5.0), 0.0, "by pitch the track transposes instead");
        // The switch is a control of the drums (hidden: it has a switch of its own) and only theirs.
        let spec = spec(InstrumentKind::Drums);
        assert!(spec.params.iter().any(|p| p.key == KEYS_MODE && p.hidden && p.default == 0.0));
        assert!(validate_params(InstrumentKind::Drums, &[(KEYS_MODE.to_string(), 1.0)].into_iter().collect()).is_ok());
        assert!(validate_params(InstrumentKind::Bass, &[(KEYS_MODE.to_string(), 1.0)].into_iter().collect()).is_err());
        let mut bass = default_instrument(InstrumentKind::Bass);
        bass.params.insert(KEYS_MODE.into(), 1.0);
        assert!(!drums_pitched(Some(&bass)));
        // By pitch the pattern and the previews use the three ranges of the tuned drums …
        let zones = |ps: &[f32]| [ps.iter().any(|&m| m < 48.0), ps.iter().any(|&m| (48.0..72.0).contains(&m)), ps.iter().any(|&m| m >= 72.0)];
        let riff: Vec<f32> = pattern_for(Some(&inst)).iter().map(|n| n.pitch as f32).collect();
        assert_eq!(zones(&riff), [true, true, true]);
        assert!(preview_notes(Some(&inst), "snare", 120.0, 0.0).0.iter().all(|n| n.midi >= 72.0));
        assert!(preview_notes(Some(&inst), "beat", 120.0, 2.0).0.iter().any(|n| n.midi == 38.0), "transposed riff");
        // … the drum kit keeps its beat on the drum keys.
        let kit = default_instrument(InstrumentKind::Drums);
        assert_eq!(pattern_for(Some(&kit)), pattern(InstrumentKind::Drums));
        assert!(preview_notes(Some(&kit), "snare", 120.0, 0.0).0.iter().all(|n| n.midi == drums::SNARE as f32));
    }

    #[test]
    fn bass_report_and_validation() {
        let r = report(&default_instrument(InstrumentKind::Bass));
        assert_eq!(r.beschreibung["Fundamental"], "A1", "{:?}", r.anzeige);
        let ok = validate_params(InstrumentKind::Bass, &[("filter".to_string(), 3.0)].into_iter().collect()).unwrap();
        assert_eq!(ok["filter"], 1.0);
        assert!(validate_params(InstrumentKind::Bass, &[("kick.punch".to_string(), 0.5)].into_iter().collect()).is_err());
    }

    #[test]
    fn each_field_sets_only_its_own_controls() {
        for s in specs() {
            assert_eq!(s.fields.iter().map(|f| f.key).collect::<Vec<_>>(), ["charakter", "klangfarbe", "raum"], "{}", s.name);
            // the controls of the fields do not overlap and all of them exist
            let mut all: Vec<&str> = s.fields.iter().flat_map(|f| f.sets.iter().copied()).collect();
            let n = all.len();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), n, "{}: Felder teilen sich Regler", s.name);
            for k in &all {
                assert!(s.params.iter().any(|p| p.key == *k), "{}: {k} fehlt", s.name);
            }
            for f in &s.fields {
                for preset in &f.presets {
                    let mut inst = default_instrument(s.kind);
                    let before = inst.params.clone();
                    apply_field(&mut inst, f.key, preset.x, preset.y).unwrap();
                    for (k, v) in &inst.params {
                        let own = f.sets.contains(&k.as_str()) || (f.key == "charakter" && k.starts_with("charakter."));
                        if !own {
                            assert_eq!(before.get(k), Some(v), "{} / {} / {}: {k} hat sich geändert", s.name, f.name, preset.name);
                        }
                    }
                    let (x, y) = field_preset(s.kind, f.key, &preset.name.to_lowercase()).unwrap();
                    assert_eq!((x, y), (preset.x, preset.y));
                }
            }
        }
        assert!(apply_field(&mut default_instrument(InstrumentKind::Bass), "farbraum", 0.5, 0.5).is_err());
    }

    #[test]
    fn character_axes_move_the_sound_the_named_way() {
        // Drums: powerful = longer, deeper bass drum, less click
        let kit = |x: f32| {
            let mut i = default_instrument(InstrumentKind::Drums);
            apply_field(&mut i, "charakter", x, 0.4).unwrap();
            drum_kit(Some(&i))
        };
        let (knackig, maechtig) = (kit(0.0), kit(1.0));
        assert!(maechtig.kick.laenge > knackig.kick.laenge + 0.5);
        assert!(maechtig.kick.grundton < knackig.kick.grundton - 5.0);
        assert!(maechtig.kick.klick < knackig.kick.klick);
        // Defaults = mapping at the home position
        let d = default_instrument(InstrumentKind::Synth);
        let (x, y) = (d.params["charakter.x"], d.params["charakter.y"]);
        for (k, v) in charakter_params(InstrumentKind::Synth, x, y) {
            assert!((d.params[k] - v).abs() < 0.01, "{k}: {} ≠ {v}", d.params[k]);
        }
    }

    #[test]
    fn synth_has_a_drawn_course_and_width_makes_stereo() {
        let mut inst = default_instrument(InstrumentKind::Synth);
        assert_eq!(inst.curves["laut"], VERLAUF_PRESETS[0].laut.to_vec());
        apply_verlauf(&mut inst, "pulsieren").unwrap();
        assert_eq!(verlauf(Some(&inst)).puls, 2);
        assert!(apply_verlauf(&mut default_instrument(InstrumentKind::Bass), "Glocke").is_err());
        let notes = [NoteSpec::new(0.0, 1.0, 57.0, 0.9)];
        let wide = render_track(Some(&inst), &notes, 1.5, SR, 0.5);
        assert!(wide.side.is_some(), "Synth ist von Haus aus breit");
        let mut narrow = inst.clone();
        narrow.params.insert("breite".into(), 0.0);
        assert!(render_track(Some(&narrow), &notes, 1.5, SR, 0.5).side.is_none());
        let w = wave_view(&inst, 0.5, 200);
        assert!(w.peaks.len() >= 190 && w.peaks.iter().any(|p| p[1] > 0.01), "Wellenform: {} Spalten", w.peaks.len());
        // Check curves
        let ok = validate_curves(&[("laut".to_string(), vec![[0.0, 0.0], [1.0, 2.0], [0.5, 0.3]])].into_iter().collect()).unwrap();
        assert_eq!(ok["laut"], vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.3]], "Werte begrenzt, Zeit nie rückwärts");
        assert!(validate_curves(&[("tief".to_string(), vec![[0.0, 0.0], [1.0, 1.0]])].into_iter().collect()).is_err());
        assert!(validate_curves(&[("hell".to_string(), vec![[0.0, 0.0]])].into_iter().collect()).is_err());
        assert_eq!(report(&inst).beschreibung.len(), 5);
    }

    #[test]
    fn previews_render_for_all_instruments() {
        for s in specs() {
            let inst = default_instrument(s.kind);
            for pvw in &s.previews {
                let (notes, secs) = preview_notes(Some(&inst), pvw.key, 110.0, 0.0);
                let x = render_instrument(Some(&inst), &notes, secs, SR);
                assert!(x.len() > (0.3 * SR) as usize && x.iter().all(|v| v.is_finite()), "{} / {}", s.name, pvw.key);
                assert!(klang_dsp::util::peak(&x) > 0.02, "{} / {} ist stumm", s.name, pvw.key);
            }
            assert!(!pattern(s.kind).is_empty());
        }
    }

    #[test]
    fn brass_and_woodwinds_have_their_instruments_as_starting_points() {
        let preset = |kind: InstrumentKind, name: &str| {
            let mut inst = default_instrument(kind);
            let (x, y) = field_preset(kind, "charakter", name).expect(name);
            apply_field(&mut inst, "charakter", x, y).unwrap();
            inst.preset = name.into();
            inst
        };
        let centroid = |inst: &Instrument, midi: f32| {
            let x = render_instrument(Some(inst), &[NoteSpec::new(0.0, 1.0, midi, 0.9)], 1.0, SR);
            analyze_sound(&x[(0.3 * SR) as usize..(0.8 * SR) as usize], SR).centroid_hz
        };
        // the same note: a trumpet is brighter than a tuba, an oboe brighter than a flute
        let (tp, tu) = (centroid(&preset(InstrumentKind::Brass, "Trompete"), 55.0), centroid(&preset(InstrumentKind::Brass, "Tuba"), 55.0));
        assert!(tp > 1.3 * tu, "trumpet {tp} Hz, tuba {tu} Hz");
        assert!(centroid(&preset(InstrumentKind::Woodwind, "Oboe"), 67.0) > 1.3 * centroid(&preset(InstrumentKind::Woodwind, "Flöte"), 67.0));
        // the clarinet is hollow, the mute only exists for brass
        assert!(wind_params(Some(&preset(InstrumentKind::Woodwind, "Klarinette"))).hohl > 0.9);
        assert!(validate_params(InstrumentKind::Brass, &[("daempfer".to_string(), 1.0)].into_iter().collect()).is_ok());
        assert!(validate_params(InstrumentKind::Woodwind, &[("daempfer".to_string(), 1.0)].into_iter().collect()).is_err());
        assert!(matches!(patch(Some(&default_instrument(InstrumentKind::Woodwind))), Patch::Wind(WindParams { brass: false, .. })));
        // the report measures a sounding note
        let r = report(&preset(InstrumentKind::Brass, "Trompete"));
        assert_eq!(r.anzeige.len(), 4);
        assert!(r.testton.contains("B♭3"));
    }

    /// Every wind starting point over the demo phrase: pitch, partials, steadiness from period to period.
    #[test]
    #[ignore]
    fn wind_presets_diag() {
        let list: [(InstrumentKind, &str, f32); 11] = [
            (InstrumentKind::Brass, "Trompete", 60.0), (InstrumentKind::Brass, "Flügelhorn", 60.0), (InstrumentKind::Brass, "Posaune", 48.0),
            (InstrumentKind::Brass, "Horn", 53.0), (InstrumentKind::Brass, "Tuba", 36.0), (InstrumentKind::Brass, "Big Band", 60.0),
            (InstrumentKind::Woodwind, "Flöte", 72.0), (InstrumentKind::Woodwind, "Klarinette", 60.0), (InstrumentKind::Woodwind, "Oboe", 67.0),
            (InstrumentKind::Woodwind, "Saxofon", 60.0), (InstrumentKind::Woodwind, "Fagott", 43.0),
        ];
        for (kind, name, base) in list {
            let mut inst = default_instrument(kind);
            let (x, y) = field_preset(kind, "charakter", name).expect(name);
            apply_field(&mut inst, "charakter", x, y).unwrap();
            let mut line = format!("{name:<11}");
            for (iv, vel) in [(0.0, 0.75), (7.0, 0.75), (12.0, 0.9), (-5.0, 0.75)] {
                let midi = base + iv;
                let x = render_instrument(Some(&inst), &[NoteSpec::new(0.0, 1.2, midi, vel)], 1.2, SR);
                let f0 = 440.0 * 2f32.powf((midi - 69.0) / 12.0);
                let seg = &x[(0.35 * SR) as usize..(1.0 * SR) as usize];
                let peak = seg.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                // steadiness: correlation of each period with the next (1 = perfectly periodic)
                let per = (SR / f0).round() as usize;
                let mut worst = 1.0f32;
                let mut k = 0;
                while k + 2 * per < seg.len() {
                    let (a, b) = (&seg[k..k + per], &seg[k + per..k + 2 * per]);
                    let (mut ab, mut aa, mut bb) = (0.0f32, 0.0f32, 0.0f32);
                    for i in 0..per {
                        ab += a[i] * b[i];
                        aa += a[i] * a[i];
                        bb += b[i] * b[i];
                    }
                    worst = worst.min(ab / (aa * bb).sqrt().max(1e-9));
                    k += per;
                }
                // partials (dB re the fundamental), Hann window
                let amp = |f: f32| {
                    let (mut re, mut im) = (0.0f32, 0.0f32);
                    let n = seg.len() as f32;
                    for (i, v) in seg.iter().enumerate() {
                        let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n).cos();
                        let ph = 2.0 * std::f32::consts::PI * f * i as f32 / SR;
                        re += w * v * ph.cos();
                        im += w * v * ph.sin();
                    }
                    (re * re + im * im).sqrt()
                };
                let h1 = amp(f0).max(1e-9);
                let parts: Vec<String> = (2..=8).map(|h| format!("{:.0}", 20.0 * (amp(h as f32 * f0) / h1).log10())).collect();
                let c = analyze_sound(seg, SR).centroid_hz;
                line += &format!(" | {midi:.0}: pk {peak:.2} st {worst:.3} c {c:.0} [{}]", parts.join(" "));
            }
            eprintln!("DIAG {line}");
        }
    }

    /// The demo phrase of every wind starting point: per note the share of what is not periodic
    /// above 4 kHz (residual against the period before) and how impulsive it is (crest).
    #[test]
    #[ignore]
    fn wind_phrase_diag() {
        let list: [(InstrumentKind, &str, f32); 11] = [
            (InstrumentKind::Brass, "Trompete", 60.0), (InstrumentKind::Brass, "Flügelhorn", 60.0), (InstrumentKind::Brass, "Posaune", 48.0),
            (InstrumentKind::Brass, "Horn", 53.0), (InstrumentKind::Brass, "Tuba", 36.0), (InstrumentKind::Brass, "Big Band", 60.0),
            (InstrumentKind::Woodwind, "Flöte", 72.0), (InstrumentKind::Woodwind, "Klarinette", 60.0), (InstrumentKind::Woodwind, "Oboe", 67.0),
            (InstrumentKind::Woodwind, "Saxofon", 60.0), (InstrumentKind::Woodwind, "Fagott", 43.0),
        ];
        let beat = 0.6f32;
        let phrase: [(f32, f32, f32); 7] = [(0.0, 0.0, 0.9), (1.0, 4.0, 0.9), (2.0, 7.0, 0.9), (3.0, 12.0, 1.8), (5.0, 11.0, 0.45), (5.5, 9.0, 0.45), (6.0, 7.0, 1.9)];
        for (kind, name, base) in list {
            let mut inst = default_instrument(kind);
            let (x, y) = field_preset(kind, "charakter", name).expect(name);
            apply_field(&mut inst, "charakter", x, y).unwrap();
            let notes: Vec<NoteSpec> = phrase.iter().map(|&(s, iv, l)| NoteSpec::new(s * beat, l * beat, base + iv, if s == 3.0 { 115.0 / 127.0 } else { 95.0 / 127.0 })).collect();
            let x = render_instrument(Some(&inst), &notes, 8.0 * beat, SR);
            if let Ok(dir) = std::env::var("KLANG_DIAG_WAV") {
                // 24-bit stereo WAV of the dry phrase, for the same analysis as the export
                let mut w: Vec<u8> = Vec::new();
                let n = x.len() as u32;
                let sr = SR as u32;
                w.extend_from_slice(b"RIFF");
                w.extend_from_slice(&(36 + n * 6).to_le_bytes());
                w.extend_from_slice(b"WAVEfmt ");
                w.extend_from_slice(&16u32.to_le_bytes());
                w.extend_from_slice(&1u16.to_le_bytes());
                w.extend_from_slice(&2u16.to_le_bytes());
                w.extend_from_slice(&sr.to_le_bytes());
                w.extend_from_slice(&(sr * 6).to_le_bytes());
                w.extend_from_slice(&6u16.to_le_bytes());
                w.extend_from_slice(&24u16.to_le_bytes());
                w.extend_from_slice(b"data");
                w.extend_from_slice(&(n * 6).to_le_bytes());
                for v in &x {
                    let q = ((v.clamp(-1.0, 1.0) * 8_388_607.0) as i32).to_le_bytes();
                    w.extend_from_slice(&q[..3]);
                    w.extend_from_slice(&q[..3]);
                }
                std::fs::write(format!("{dir}/dry-{}.wav", name.replace(" ", "")), w).unwrap();
            }
            // high-pass above ~4 kHz (two one-pole stages)
            let hp = |v: &[f32]| -> Vec<f32> {
                let a = (-2.0 * std::f32::consts::PI * 4000.0 / SR).exp();
                let mut out = v.to_vec();
                for _ in 0..2 {
                    let (mut x1, mut y1) = (0.0f32, 0.0f32);
                    for o in out.iter_mut() {
                        let y = a * (y1 + *o - x1);
                        x1 = *o;
                        y1 = y;
                        *o = y;
                    }
                }
                out
            };
            let mut line = format!("{name:<11}");
            for &(s, iv, l) in &phrase {
                let midi = base + iv;
                let f0 = 440.0 * 2f32.powf((midi - 69.0) / 12.0);
                let per = (SR / f0).round() as usize;
                let a = ((s * beat + 0.04) * SR) as usize;
                let e = (((s + l) * beat - 0.02) * SR) as usize;
                if e <= a + 4 * per {
                    continue;
                }
                let seg = &x[a..e];
                let h = hp(seg);
                let total: f32 = seg.iter().map(|v| v * v).sum::<f32>() / seg.len() as f32;
                // residual: what the period before doesn't explain
                let res: Vec<f32> = (per..h.len()).map(|i| h[i] - h[i - per]).collect();
                let rms = (res.iter().map(|v| v * v).sum::<f32>() / res.len() as f32).sqrt();
                let (pk_i, peak) = res.iter().enumerate().fold((0usize, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m });
                let hf = (h.iter().map(|v| v * v).sum::<f32>() / h.len() as f32).sqrt();
                line += &format!(" | {midi:.0}: hf {:.1}% res {:.2}% crest {:.1} @{:.3}", 100.0 * hf / total.sqrt(), 100.0 * rms / total.sqrt(), peak / rms.max(1e-9), (a + per + pk_i) as f32 / SR - s * beat);
            }
            eprintln!("PHRASE {line}");
        }
    }

    /// Phrases a wind instrument is heard by: a detached fanfare (mf, ff), short and soft, a slurred
    /// line, repeated tonguing, a little tune. (name, notes, seconds)
    fn trumpet_phrases() -> Vec<(&'static str, Vec<NoteSpec>, f32)> {
        let beat = 0.5f32;
        let line = |v: &[(f32, f32, f32, f32)]| -> (Vec<NoteSpec>, f32) {
            let notes: Vec<NoteSpec> = v.iter().map(|&(s, l, m, vel)| NoteSpec::new(s * beat, l * beat, m, vel)).collect();
            let end = v.iter().map(|&(s, l, _, _)| s + l).fold(0.0f32, f32::max);
            (notes, end * beat + 0.9)
        };
        let fanfare = |vel: f32, len: f32| -> Vec<(f32, f32, f32, f32)> {
            [(0.0, 0.9, 60.0), (1.0, 0.9, 64.0), (2.0, 0.9, 67.0), (3.0, 1.8, 72.0), (5.0, 0.45, 71.0), (5.5, 0.45, 69.0), (6.0, 1.9, 67.0)]
                .iter()
                .map(|&(s, l, m)| (s, if len > 0.0 { len } else { l }, m, if s == 3.0 { (vel + 0.08).min(1.0) } else { vel }))
                .collect()
        };
        let mut out = Vec::new();
        let (n, t) = line(&fanfare(0.7, 0.0));
        out.push(("fanfare mf", n, t));
        let (n, t) = line(&fanfare(0.97, 0.0));
        out.push(("fanfare ff", n, t));
        let (n, t) = line(&fanfare(0.42, 0.35));
        out.push(("short and soft", n, t));
        // slurred: every note reaches into the next one
        let slur: Vec<(f32, f32, f32, f32)> = [(0.0, 1.0, 67.0), (1.0, 0.5, 69.0), (1.5, 0.5, 71.0), (2.0, 1.0, 72.0), (3.0, 0.5, 74.0), (3.5, 0.5, 76.0), (4.0, 1.0, 74.0), (5.0, 0.5, 72.0), (5.5, 0.5, 71.0), (6.0, 2.5, 67.0)]
            .iter()
            .map(|&(s, l, m)| (s, if s < 6.0 { l + 0.07 } else { l }, m, 0.62))
            .collect();
        let (mut n, t) = line(&slur);
        n.last_mut().unwrap().vibrato = 0.25;
        out.push(("slurred line", n, t));
        // tongued without a gap: sixteenths, then triplets into a long note
        let mut rep: Vec<(f32, f32, f32, f32)> = (0..8).map(|k| (k as f32 * 0.25, 0.25, 67.0, if k % 4 == 0 { 0.85 } else { 0.7 })).collect();
        rep.push((2.0, 1.5, 72.0, 0.85));
        for k in 0..6 {
            rep.push((4.0 + k as f32 / 3.0, 1.0 / 3.0, if k < 3 { 67.0 } else { 71.0 }, 0.8));
        }
        rep.push((6.0, 2.0, 74.0, 0.92));
        let (n, t) = line(&rep);
        out.push(("repeated tonguing", n, t));
        // a little tune: tongued and slurred, soft to loud
        let tune: [(f32, f32, f32, f32); 15] = [
            (0.0, 0.75, 65.0, 0.6), (0.75, 0.25, 65.0, 0.55), (1.0, 1.0, 70.0, 0.7), (2.0, 0.56, 69.0, 0.62), (2.5, 0.5, 70.0, 0.62), (3.0, 1.0, 72.0, 0.75),
            (4.0, 0.56, 74.0, 0.8), (4.5, 0.56, 72.0, 0.75), (5.0, 0.5, 70.0, 0.7), (5.5, 0.5, 69.0, 0.7), (6.0, 1.5, 70.0, 0.8), (7.5, 0.5, 65.0, 0.65),
            (8.0, 1.0, 77.0, 0.95), (9.0, 1.0, 74.0, 0.85), (10.0, 3.0, 70.0, 0.8),
        ];
        let (mut n, t) = line(&tune);
        n.last_mut().unwrap().vibrato = 0.2;
        out.push(("a little tune", n, t));
        out
    }

    /// Every wind starting point as it sounds in the app (sound shaping, room), with the
    /// measured voices and with the waveguide voices they replaced: a fanfare (mf), a slurred
    /// line, repeated tonguing, a little tune – in the instrument's own register. Writes
    /// `blaeser-<name>-neu.wav` and `-alt.wav`, and checks every phrase for clicks (jumps in
    /// the highs, kinks, glitches between periods) and where the mix reaches the limiter.
    /// KLANG_DIAG_WAV=<folder> [KLANG_DIAG_ONLY=Horn] cargo test --release -p klang-app wind_compare -- --ignored --nocapture
    #[test]
    #[ignore]
    fn wind_compare() {
        let Ok(dir) = std::env::var("KLANG_DIAG_WAV") else { return };
        let only = std::env::var("KLANG_DIAG_ONLY").ok();
        let list: [(InstrumentKind, &str, f32); 11] = [
            (InstrumentKind::Brass, "Trompete", 0.0), (InstrumentKind::Brass, "Flügelhorn", -2.0), (InstrumentKind::Brass, "Posaune", -12.0),
            (InstrumentKind::Brass, "Horn", -7.0), (InstrumentKind::Brass, "Tuba", -24.0), (InstrumentKind::Brass, "Big Band", 0.0),
            (InstrumentKind::Woodwind, "Flöte", 12.0), (InstrumentKind::Woodwind, "Klarinette", -3.0), (InstrumentKind::Woodwind, "Oboe", 7.0),
            (InstrumentKind::Woodwind, "Saxofon", -3.0), (InstrumentKind::Woodwind, "Fagott", -19.0),
        ];
        let in_app = |mid: Vec<f32>, side: Option<Vec<f32>>, send: f32| -> (Vec<f32>, Vec<f32>) {
            let frames = mid.len() as u64;
            let clip = klang_engine::PlacedClip { start_frame: 0, data: mid.into(), side: side.map(Into::into), gain_l: 1.0, gain_r: 1.0, send, itd: 0.0 };
            klang_engine::render_offline(klang_engine::Arrangement { clips: vec![clip], notes: Vec::new() }, SR as u32, frames)
        };
        for (kind, name, shift) in list {
            if only.as_ref().is_some_and(|o| !name.eq_ignore_ascii_case(o)) {
                continue;
            }
            let mut inst = default_instrument(kind);
            let (x, y) = field_preset(kind, "charakter", name).unwrap();
            apply_field(&mut inst, "charakter", x, y).unwrap();
            let (send, shaping, params) = (reverb_send(Some(&inst)), shaping_of(Some(&inst)), wind_params(Some(&inst)));
            let file = name.to_lowercase().replace('ö', "oe").replace('ü', "ue").replace(' ', "");
            for new in [true, false] {
                // all phrases in one piece through the engine: the room rings on from one into the next
                let (mut dry, mut wide) = (Vec::new(), Vec::new());
                for (phrase, notes, secs) in trumpet_phrases().into_iter().filter(|p| ["fanfare mf", "slurred line", "repeated tonguing", "a little tune"].contains(&p.0)) {
                    let notes: Vec<NoteSpec> = notes.iter().map(|n| NoteSpec { midi: n.midi + shift, ..*n }).collect();
                    let (mid, side) = if new {
                        let r = render_track(Some(&inst), &notes, secs, SR, 0.5);
                        (r.mid, r.side)
                    } else {
                        let mut mid = klang_dsp::wind::render_bore(&notes, secs, SR, &params);
                        let side = klang_dsp::live::shape(&mut mid, &shaping, SR);
                        (mid, side)
                    };
                    let rms = (mid.iter().map(|v| v * v).sum::<f32>() / mid.len() as f32).sqrt();
                    let peak = mid.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    eprintln!("CMP {name:<11} {} {phrase:<18} rms {:6.1} dB peak {peak:.2}  jumps {} | {} | glitches {}", if new { "neu" } else { "alt" }, 20.0 * rms.log10(), hf_jumps(&mid), kinks(&mid), cycle_glitches(&mid, &notes));
                    let n = ((secs + 0.6) * SR) as usize;
                    let fit = |mut v: Vec<f32>| {
                        v.resize(n, 0.0);
                        v
                    };
                    dry.extend(fit(mid));
                    wide.extend(fit(side.unwrap_or_default()));
                }
                // the room dies away after the last note
                dry.resize(dry.len() + (2.5 * SR) as usize, 0.0);
                wide.resize(dry.len(), 0.0);
                let (l, r) = in_app(dry, Some(wide), send);
                let over = l.iter().zip(&r).filter(|(a, b)| a.abs().max(b.abs()) > 0.7).count();
                eprintln!("CMP {name:<11} {} whole, as in the app: peak {:.2}, {:.2} s above the limiter's knee  {}", if new { "neu" } else { "alt" }, l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs())), over as f32 / SR, kinks(&l));
                diag_wav_stereo(&format!("{dir}/blaeser-{file}-{}.wav", if new { "neu" } else { "alt" }), &l, &r);
            }
        }
    }

    /// Sudden jumps of the highs (above 5 kHz): the three strongest half-milliseconds against
    /// the 8 ms before them, "+dB to level @seconds" – a click shows as a jump of 25 dB or more.
    fn hf_jumps(x: &[f32]) -> String {
        let a = (-2.0 * std::f32::consts::PI * 5000.0 / SR).exp();
        let mut h = x.to_vec();
        for _ in 0..2 {
            let (mut x1, mut y1) = (0.0f32, 0.0f32);
            for o in h.iter_mut() {
                let y = a * (y1 + *o - x1);
                x1 = *o;
                y1 = y;
                *o = y;
            }
        }
        let frame = (0.0005 * SR) as usize;
        let e: Vec<f32> = h.chunks(frame).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
        let floor = 1e-4f32;
        let mut found: Vec<(f32, f32, f32)> = Vec::new();
        for i in 16..e.len() {
            let before = e[i - 16..i].iter().fold(0.0f32, |m, v| m.max(*v)).max(floor);
            let db = 20.0 * (e[i].max(floor) / before).log10();
            if db > 8.0 {
                found.push((db, i as f32 * frame as f32 / SR, 20.0 * e[i].max(floor).log10()));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(3);
        found.iter().map(|(db, t, at)| format!("+{db:.0} to {at:.0} dB @{t:.3}")).collect::<Vec<_>>().join(", ")
    }

    /// Kinks in the waveform: the three milliseconds whose sharpest bend (second difference)
    /// stands out most from the 25 ms around them, "×ratio @seconds" – a pulse train bends
    /// alike in every period, a click bends once. And the two strongest moments below 90 Hz
    /// (a trumpet has nothing there: what shows is a thump), dB below the loudest sample.
    fn kinks(x: &[f32]) -> String {
        let block = (0.001 * SR) as usize;
        let d2: Vec<f32> = (2..x.len()).map(|n| (x[n] - 2.0 * x[n - 1] + x[n - 2]).abs()).collect();
        let peak: Vec<f32> = d2.chunks(block).map(|c| c.iter().fold(0.0f32, |m, v| m.max(*v))).collect();
        let mut found: Vec<(f32, f32)> = Vec::new();
        for b in 0..peak.len() {
            if peak[b] < 2e-4 {
                continue;
            }
            let around = (b.saturating_sub(25)..b.saturating_sub(1)).chain(b + 2..(b + 26).min(peak.len())).map(|i| peak[i]).fold(1e-5f32, f32::max);
            if peak[b] > 1.6 * around {
                found.push((peak[b] / around, b as f32 * block as f32 / SR));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(3);
        let a = 1.0 - (-2.0 * std::f32::consts::PI * 90.0 / SR).exp();
        let mut z = [0.0f32; 4];
        let low: Vec<f32> = x.iter().map(|v| { let mut y = *v; for s in z.iter_mut() { *s += a * (y - *s); y = *s; } y }).collect();
        let top = x.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
        let slow = (0.005 * SR) as usize;
        let mut thumps: Vec<(f32, f32)> = low.chunks(slow).enumerate().map(|(i, c)| (c.iter().fold(0.0f32, |m, v| m.max(v.abs())) / top, i as f32 * slow as f32 / SR)).collect();
        thumps.sort_by(|a, b| b.0.total_cmp(&a.0));
        thumps.truncate(2);
        format!("kinks {} | low {}", found.iter().map(|(r, t)| format!("×{r:.1} @{t:.3}")).collect::<Vec<_>>().join(", "), thumps.iter().map(|(l, t)| format!("{:.0} dB @{t:.2}", 20.0 * l.max(1e-6).log10())).collect::<Vec<_>>().join(", "))
    }

    /// Glitches inside held notes: what one period does not share with the period before
    /// (each note at its own pitch, from 40 ms after its start to 30 ms before its end), in
    /// 1 ms steps; the three moments that stand out most from the note's median, "×ratio
    /// (dB below the note's peak) @seconds". Periods of a clean tone differ by a little noise only.
    fn cycle_glitches(x: &[f32], notes: &[NoteSpec]) -> String {
        let mut found: Vec<(f32, f32, f32)> = Vec::new();
        for n in notes {
            let period = SR / (440.0 * 2f32.powf((n.midi - 69.0) / 12.0));
            let (a, e) = (((n.start_secs + 0.04) * SR) as usize, (((n.start_secs + n.dur_secs - 0.03) * SR) as usize).min(x.len()));
            if e <= a + (0.03 * SR) as usize {
                continue;
            }
            let (whole, frac) = (period as usize, period.fract());
            let rest: Vec<f32> = (a..e).map(|i| x[i] - (x[i - whole] * (1.0 - frac) + x[i - whole - 1] * frac)).collect();
            let block = (0.001 * SR) as usize;
            let peaks: Vec<f32> = rest.chunks(block).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).collect();
            let mut sorted = peaks.clone();
            sorted.sort_by(f32::total_cmp);
            let median = sorted[sorted.len() / 2].max(1e-6);
            let top = x[a..e].iter().fold(1e-6f32, |m, v| m.max(v.abs()));
            for (b, p) in peaks.iter().enumerate() {
                if *p > 2.5 * median {
                    found.push((p / median, 20.0 * (p / top).log10(), (a + b * block) as f32 / SR));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<(f32, f32, f32)> = Vec::new();
        for f in found {
            if out.iter().all(|o| (o.2 - f.2).abs() > 0.01) {
                out.push(f);
            }
            if out.len() == 4 {
                break;
            }
        }
        out.iter().map(|(r, d, t)| format!("×{r:.1} ({d:.0} dB) @{t:.3}")).collect::<Vec<_>>().join(", ")
    }

    /// A 24-bit stereo WAV (for listening to diagnostics).
    /// A chord progression for pads (Am – F – C – G), `bar` seconds per chord.
    fn progression(bar: f32) -> Vec<NoteSpec> {
        let chords: [[f32; 4]; 4] = [[45.0, 57.0, 60.0, 64.0], [41.0, 57.0, 60.0, 65.0], [48.0, 55.0, 60.0, 64.0], [43.0, 55.0, 59.0, 62.0]];
        chords.iter().enumerate().flat_map(|(k, c)| c.iter().map(move |&m| NoteSpec::new(k as f32 * bar, bar * 0.96, m, 0.75))).collect()
    }

    fn harmony_pad() -> Instrument {
        let mut inst = default_instrument(InstrumentKind::Synth);
        let (x, y) = field_preset(InstrumentKind::Synth, "charakter", "Wärme").unwrap();
        apply_field(&mut inst, "charakter", x, y).unwrap();
        inst
    }

    #[test]
    fn distortion_presets_sound_and_keep_the_level() {
        // without the controls: off, and the sound is what it was
        let pad = harmony_pad();
        assert_eq!(distortion_of(Some(&pad)), Distortion { art: 0, drive: 0.5, ton: 0.5, mix: 1.0, form: 0.5 });
        assert!(!shaping_of(Some(&pad)).verzerrer.on());
        let notes = progression(1.0);
        let dry = render_instrument(Some(&pad), &notes, 4.0, SR);
        let rms = |x: &[f32]| (x[4800..(3.9 * SR) as usize].iter().map(|v| v * v).sum::<f32>() / ((3.9 * SR) as usize - 4800) as f32).sqrt();
        let r0 = rms(&dry);
        let spec = spec(InstrumentKind::Synth);
        assert_eq!(spec.distortion.kinds.len(), KINDS as usize);
        assert!(spec.distortion.presets.len() >= 2 * KINDS as usize);
        for kind in 1..=KINDS {
            assert!(spec.distortion.presets.iter().filter(|p| p.art == kind).count() >= 2, "two presets for kind {kind}");
        }
        for p in &spec.distortion.presets {
            let mut inst = pad.clone();
            apply_distortion(&mut inst, p.name).unwrap();
            let d = distortion_of(Some(&inst));
            assert_eq!((d.art, d.drive, d.mix), (p.art, p.drive, p.mix));
            // the other controls stay
            assert_eq!(inst.params.len(), pad.params.len() + 5 - pad.params.keys().filter(|k| k.starts_with("verzerrer.")).count());
            let wet = render_instrument(Some(&inst), &notes, 4.0, SR);
            assert!(wet.iter().all(|v| v.is_finite()), "{}", p.name);
            let db = 20.0 * (rms(&wet) / r0).log10();
            assert!(db.abs() < 4.5, "{}: {db:.1} dB", p.name);
            let diff = (wet.iter().zip(&dry).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() / dry.len() as f32).sqrt();
            assert!(diff > 0.1 * r0, "{} is heard", p.name);
        }
        // the controls are the instrument's: checked like every other control, in every instrument
        for s in specs() {
            let given = BTreeMap::from([(DIST_ART.to_string(), 9.0), (DIST_DRIVE.to_string(), 2.0), (DIST_MIX.to_string(), 0.3)]);
            let ok = validate_params(s.kind, &given).unwrap();
            assert_eq!((ok[DIST_ART], ok[DIST_DRIVE], ok[DIST_MIX]), (KINDS as f32, 1.0, 0.3));
        }
        assert!(apply_distortion(&mut pad.clone(), "Gibt es nicht").unwrap_err().contains("Röhrenglut"));
        assert!(apply_distortion(&mut pad.clone(), "röhrenglut").is_ok());
        for (name, art) in [("Fuzz", 2), ("röhre", 1), ("tube", 1), ("aus", 0), ("6", 6), ("Filter sweep", 5), ("bitcrusher", 4)] {
            assert_eq!(distortion_kind(name), Some(art), "{name}");
        }
        assert_eq!(distortion_kind("7"), None);
        assert_eq!(distortion_kind("Gitarre"), None);
    }

    /// Renders every distortion preset for listening: a pad progression (the harmony pad
    /// "Wärme"), then a plucked arpeggio, through the engine with the track's room. Writes
    /// `verzerrer-00-ohne.wav` (dry) and `verzerrer-<nn>-<preset>.wav`.
    /// KLANG_DIAG_WAV=<folder> cargo test --release -p klang-app distortion_demo -- --ignored --nocapture
    #[test]
    #[ignore]
    fn distortion_demo() {
        let Ok(dir) = std::env::var("KLANG_DIAG_WAV") else { return };
        let pad = harmony_pad();
        let mut pluck = default_instrument(InstrumentKind::Pluck);
        let (x, y) = field_preset(InstrumentKind::Pluck, "charakter", "Warm").unwrap();
        apply_field(&mut pluck, "charakter", x, y).unwrap();
        let arp: Vec<NoteSpec> = [57.0f32, 60.0, 64.0, 69.0, 64.0, 60.0, 53.0, 57.0, 60.0, 65.0, 60.0, 57.0, 48.0, 55.0, 60.0, 64.0]
            .iter()
            .enumerate()
            .map(|(k, &m)| NoteSpec::new(k as f32 * 0.22, 0.4, m, 0.8))
            .collect();
        let file = |s: &str| s.to_lowercase().replace('ö', "oe").replace('ä', "ae").replace('ü', "ue").replace('ß', "ss").replace(' ', "-");
        let mut list: Vec<(String, Option<&str>)> = vec![("00-ohne".into(), None)];
        for (k, p) in DISTORTION_PRESETS.iter().enumerate() {
            list.push((format!("{:02}-{}", k + 1, file(p.0)), Some(p.0)));
        }
        for (name, preset) in list {
            let (mut l, mut r) = (Vec::new(), Vec::new());
            for (base, notes, secs) in [(&pad, progression(2.2), 8.8f32), (&pluck, arp.clone(), 3.6)] {
                let mut inst = base.clone();
                if let Some(p) = preset {
                    apply_distortion(&mut inst, p).unwrap();
                }
                // room for the shimmer and the reverb to ring out
                let ring = secs + 2.0;
                let t = render_track(Some(&inst), &notes, ring, SR, 0.5);
                let n = (ring * SR) as usize;
                let mut mid = t.mid;
                mid.resize(n, 0.0);
                let side = t.side.map(|mut s| {
                    s.resize(n, 0.0);
                    s
                });
                let clip = klang_engine::PlacedClip { start_frame: 0, data: mid.into(), side: side.map(Into::into), gain_l: 1.0, gain_r: 1.0, send: reverb_send(Some(&inst)), itd: 0.0 };
                let (a, b) = klang_engine::render_offline(klang_engine::Arrangement { clips: vec![clip], notes: Vec::new() }, SR as u32, n as u64);
                l.extend(a);
                r.extend(b);
            }
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            let rms = (l.iter().map(|v| v * v).sum::<f32>() / l.len() as f32).sqrt();
            eprintln!("DIST {name:<24} rms {:6.1} dB  peak {peak:.2}", 20.0 * rms.log10());
            diag_wav_stereo(&format!("{dir}/verzerrer-{name}.wav"), &l, &r);
        }
    }

    fn diag_wav_stereo(path: &str, l: &[f32], r: &[f32]) {
        let mut w: Vec<u8> = Vec::new();
        let (n, sr) = (l.len().min(r.len()) as u32, SR as u32);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + n * 6).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&sr.to_le_bytes());
        w.extend_from_slice(&(sr * 6).to_le_bytes());
        w.extend_from_slice(&6u16.to_le_bytes());
        w.extend_from_slice(&24u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(n * 6).to_le_bytes());
        for i in 0..n as usize {
            for v in [l[i], r[i]] {
                let q = ((v.clamp(-1.0, 1.0) * 8_388_607.0) as i32).to_le_bytes();
                w.extend_from_slice(&q[..3]);
            }
        }
        std::fs::write(path, w).unwrap();
    }
}
