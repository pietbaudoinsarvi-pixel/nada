//! The document a person, a model, and the renderer share.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use toml::Value;

use crate::devices::spec;
use crate::samaveda::PitchOrnament;

mod decode;
mod reference;
mod validate;
use decode::{Decode, Fields};
pub use reference::describe;

/// Declare the readable and writable field names, their types, and their defaults together.
/// Each field is decoded independently so a model gets all corrections in one response.
macro_rules! record {
    ($(#[$record_attr:meta])* $name:ident { $($(#[$attr:meta])* $field:ident : $ty:ty = $default:expr, $required:literal;)* }) => {
        #[derive(Clone, Debug, PartialEq, Serialize)]
        $(#[$record_attr])*
        pub struct $name { $($(#[$attr])* pub $field: $ty,)* }
        impl Default for $name {
            fn default() -> Self { Self { $($field: $default,)* } }
        }
        impl Decode for $name {
            fn decode(value: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
                let fields = Fields::new(value, path, errors)?;
                fields.check_names(&[$(stringify!($field)),*], errors);
                let mut result = Self::default();
                $(if let Some(v) = fields.read(stringify!($field), $required, errors) {
                    result.$field = v;
                })*
                Some(result)
            }
        }
    }
}

mod plan;
pub use plan::{GuidePlan, PartRole, PlanStep, PlanWorkform};

fn is_zero_f64(x: &f64) -> bool {
    *x == 0.0
}

fn is_one_f64(x: &f64) -> bool {
    *x == 1.0
}

fn is_default_warp_bars(x: &f64) -> bool {
    (*x - 16.0).abs() < 1e-9
}

/// File and editor representation of a single knob setting.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Setting {
    Number(f64),
    Switch(bool),
    Choice(String),
}
impl Default for Setting {
    fn default() -> Self {
        Self::Number(0.)
    }
}
impl Decode for Setting {
    fn decode(v: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        if let Some(b) = v.as_bool() {
            Some(Self::Switch(b))
        } else if let Some(s) = v.as_str() {
            Some(Self::Choice(s.to_owned()))
        } else {
            f64::decode(v, path, errors).map(Self::Number)
        }
    }
}
impl Setting {
    pub fn value(&self, p: &crate::devices::Param) -> Result<f64, String> {
        use crate::devices::Control;
        match (self, p.control) {
            (Self::Choice(w), Control::Choice(words)) => words
                .iter()
                .position(|x| x == w)
                .map(|i| i as f64)
                .ok_or_else(|| format!("choose one of {}", words.join(", "))),
            (Self::Number(n), Control::Choice(_)) if p.name == "tegenstem" && p.accepts(*n) => {
                Ok(*n)
            }
            (_, Control::Choice(words)) => Err(format!("choose one of {}", words.join(", "))),
            (Self::Switch(b), Control::Switch) => Ok(f64::from(*b)),
            (Self::Number(n), _) => Ok(*n),
            (_, Control::Switch) => Err("expected true or false".into()),
            _ => Err("expected a number".into()),
        }
    }
}
pub type Automation = BTreeMap<String, Vec<(f64, Setting)>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListenMode {
    #[default]
    Koptelefoon,
    Speakers,
}

impl ListenMode {
    pub fn from_slug(value: &str) -> Option<Self> {
        match value {
            "koptelefoon" => Some(Self::Koptelefoon),
            "speakers" => Some(Self::Speakers),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Koptelefoon => "koptelefoon",
            Self::Speakers => "speakers",
        }
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Decode for ListenMode {
    fn decode(value: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        value.as_str().and_then(Self::from_slug).or_else(|| {
            errors.push(format!("{path}: choose koptelefoon or speakers"));
            None
        })
    }
}

record!(
    #[derive(Copy, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    TrackSpace {
        angle_deg: f64 = 0.0, false;
        height_deg: f64 = 0.0, false;
        distance_m: f64 = 1.0, false;
        orbit: f64 = 0.0, false;
        doppler: f64 = 0.0, false;
    }
);

impl TrackSpace {
    pub(crate) fn coordinate(&mut self, slot: usize) -> Option<&mut f64> {
        use crate::devices::knobs::space::Slot;
        match slot {
            i if i == Slot::angle_deg as usize => Some(&mut self.angle_deg),
            i if i == Slot::height_deg as usize => Some(&mut self.height_deg),
            i if i == Slot::distance_m as usize => Some(&mut self.distance_m),
            i if i == Slot::orbit as usize => Some(&mut self.orbit),
            i if i == Slot::doppler as usize => Some(&mut self.doppler),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpacePreset {
    #[serde(rename = "oor")]
    LeftEar,
    #[serde(rename = "voor")]
    Front,
    #[serde(rename = "achter")]
    BehindShoulder,
    #[serde(rename = "boven")]
    AboveHead,
    #[serde(rename = "rondom")]
    AroundYou,
}

impl SpacePreset {
    pub const ALL: [Self; 5] = [
        Self::LeftEar,
        Self::Front,
        Self::BehindShoulder,
        Self::AboveHead,
        Self::AroundYou,
    ];

    pub fn from_slug(value: &str) -> Option<Self> {
        match value {
            "oor" => Some(Self::LeftEar),
            "voor" => Some(Self::Front),
            "achter" => Some(Self::BehindShoulder),
            "boven" => Some(Self::AboveHead),
            "rondom" => Some(Self::AroundYou),
            _ => None,
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::LeftEar => "Bij je linkeroor",
            Self::Front => "Recht voor je",
            Self::BehindShoulder => "Achter je schouder",
            Self::AboveHead => "Boven je hoofd",
            Self::AroundYou => "Om je heen",
        }
    }

    pub fn space(self) -> TrackSpace {
        let (angle_deg, height_deg, distance_m, orbit) = match self {
            Self::LeftEar => (-78.0, 0.0, 0.35, 0.0),
            Self::Front => (0.0, 0.0, 1.0, 0.0),
            Self::BehindShoulder => (-142.0, 0.0, 1.4, 0.0),
            Self::AboveHead => (0.0, 68.0, 1.6, 0.0),
            Self::AroundYou => (0.0, 0.0, 1.8, 0.42),
        };
        TrackSpace {
            angle_deg,
            height_deg,
            distance_m,
            orbit,
            doppler: 0.0,
        }
    }
}

impl Decode for crate::journey::JourneyKey {
    fn decode(value: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        value.as_str().and_then(|v| v.parse().ok()).or_else(|| {
            errors.push(format!("{path}: choose a journey from 1a to 7b"));
            None
        })
    }
}

record!(Project {
    #[serde(skip_serializing_if = "Option::is_none")]
    journey_key: Option<crate::journey::JourneyKey> = None, false;
    #[serde(default, skip_serializing_if = "ListenMode::is_default")]
    listen_mode: ListenMode = ListenMode::default(), false;
    tempo_bpm: f64 = 120.0, false;
    time_signature: [u8;2] = [4,4], false;
    key: String = String::new(), false;
    #[serde(skip_serializing_if = "Option::is_none")]
    story: Option<String> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan: Option<GuidePlan> = None, false;
    #[serde(skip_serializing_if = "is_one_f64")]
    light: f64 = 1.0, false;
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    alive: f64 = 0.0, false;
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    warp: f64 = 0.0, false;
    #[serde(default, skip_serializing_if = "is_default_warp_bars")]
    warp_bars: f64 = 16.0, false;
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    field_gravity: f64 = 0.0, false;
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tide: Vec<TidePoint> = Vec::new(), false;
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<WarpLink> = Vec::new(), false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tuning: Option<String> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chant_school: Option<String> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    raga: Option<String> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ascent: Option<f64> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tanpura: Option<TanpuraConfig> = None, false;
    order: Vec<String> = Vec::new(), false;
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sections: BTreeMap<String, Section> = BTreeMap::new(), false;
    sounds: BTreeMap<String, Sound> = BTreeMap::new(), false;
    tracks: BTreeMap<String, Track> = BTreeMap::new(), false;
    #[serde(skip_serializing_if = "Vec::is_empty")]
    return_order: Vec<String> = Vec::new(), false;
    returns: BTreeMap<String, Bus> = BTreeMap::new(), false;
    master: Bus = Bus::default(), false;
});

record!(TanpuraConfig {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    enabled: bool = false, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    string: Option<String> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    jawari: Option<f64> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level_db: Option<f64> = None, false;
});

record!(TidePoint {
    beat: f64 = 0., true;
    value: f64 = 0.5, true;
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    snap: bool = false, false;
});

record!(WarpLink {
    from: String = String::new(), true;
    to: String = String::new(), true;
    sound_warp: f64 = 0.5, false;
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    cadence_warp: f64 = 0.0, false;
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bidirectional: bool = false, false;
});

record!(Section {
    start_beats: f64 = 0., true;
    length_beats: f64 = 4., true;
    key: Option<String> = None, false;
});

record!(Sound {
    file: String = String::new(), true;
    prompt: Option<String> = None, false;
    provider: Option<String> = None, false;
    model: Option<String> = None, false;
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    share_microphone: bool = false, false;
    date: Option<String> = None, false;
    root_note: Option<u8> = None, false;
    source_tempo_bpm: Option<f64> = None, false;
    key: Option<String> = None, false;
});

impl Sound {
    const MICROPHONE_PROVIDER: &str = "Nada";
    const MICROPHONE_MODEL: &str = "microphone";

    pub fn is_microphone_recording(&self) -> bool {
        self.provider.as_deref() == Some(Self::MICROPHONE_PROVIDER)
            && self.model.as_deref() == Some(Self::MICROPHONE_MODEL)
    }

    /// Includes transport takes saved before recordings carried explicit provenance.
    pub fn is_microphone_source(&self) -> bool {
        self.is_microphone_recording()
            || self
                .file
                .strip_prefix("sounds/take-")
                .is_some_and(|name| name.ends_with(".wav") && !name.contains('/'))
    }

    pub fn mark_microphone_recording(&mut self) {
        self.provider = Some(Self::MICROPHONE_PROVIDER.into());
        self.model = Some(Self::MICROPHONE_MODEL.into());
    }
}

fn knob_default(device: &str, knob: &str) -> f64 {
    spec(device)
        .expect("built-in device")
        .params
        .iter()
        .find(|param| param.name == knob)
        .expect("built-in parameter")
        .default
}

record!(Track {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<TrackSpace> = None, false;
    gain_db: f64 = knob_default("mixer","gain_db"), false;
    pan: f64 = knob_default("mixer","pan"), false;
    mute: bool = knob_default("mixer","mute") != 0.0, false;
    solo: bool = knob_default("mixer","solo") != 0.0, false;
    #[serde(skip_serializing_if = "Option::is_none")]
    depth: Option<f64> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chaos: Option<f64> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tide_follow: Option<f64> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_x: Option<f64> = None, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_y: Option<f64> = None, false;
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    field_orbit: f64 = 0.0, false;
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shruti_follow: Option<f64> = None, false;
    instrument: Option<Device> = None, false;
    fx: Vec<Device> = Vec::new(), false;
    sends: BTreeMap<String,f64> = BTreeMap::new(), false;
    clips: Vec<Clip> = Vec::new(), false;
    #[serde(skip_serializing_if = "Option::is_none")]
    roll_accent: Option<RollAccent> = None, false;
    automation: Automation = BTreeMap::new(), false;
});

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RollAccent {
    pub source_track: String,
}

impl Decode for RollAccent {
    fn decode(value: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        let fields = Fields::new(value, path, errors)?;
        // Early Slag 3 files could also store the clip index and span on the lane.
        fields.check_names(
            &["source_track", "source_clip", "start_beats", "end_beats"],
            errors,
        );
        Some(Self {
            source_track: fields.read("source_track", true, errors)?,
        })
    }
}

impl Track {
    /// Amount of project-scale intonation applied in addition to the note's own cents.
    /// Bowl instruments carry an independent tuning. Percussion has a native response.
    pub fn effective_shruti_follow(&self) -> f64 {
        self.shruti_follow.unwrap_or_else(|| {
            let native = self.instrument.as_ref().is_some_and(|device| {
                matches!(device.kind.as_str(), "kit" | "drums" | "kala")
                    || crate::devices::sacred::SacredKind::from_id(&device.kind).is_some()
            });
            if native { 0. } else { 1. }
        })
    }
}

impl Project {
    /// Quarter-note beats in one bar according to `time_signature`.
    pub fn beats_per_bar(&self) -> f64 {
        f64::from(self.time_signature[0].max(1)) * 4.0 / f64::from(self.time_signature[1].max(1))
    }

    /// True whenever Order ↔ Chaos modulation is active via manual `[[tide]]` or continuous `warp`.
    pub fn has_tide_or_warp(&self) -> bool {
        !self.tide.is_empty() || self.warp > 0.0
    }

    /// True whenever cross-track Spectral/Cadence Field warping is active.
    pub fn has_field_warp(&self) -> bool {
        !self.links.is_empty() || self.field_gravity > 0.0
    }

    /// Base static `(x, y)` in `0..=1` for a track in the `Field` view (Structure↔Chaos × Ground↔Ether).
    pub fn track_field_base(&self, track_idx: usize, track: &Track) -> (f64, f64) {
        let count = self.order.len().max(1);
        let default_x = track.chaos.unwrap_or_else(|| {
            if count == 1 {
                0.5
            } else {
                0.18 + 0.64 * (track_idx as f64 / (count - 1) as f64)
            }
        });
        let default_y = match track.instrument.as_ref().map(|d| d.kind.as_str()) {
            Some("kit" | "drums" | "kala") => 0.22,
            Some("guitar" | "synth") => 0.48,
            Some("bansuri" | "chimera" | "texture") => 0.76,
            _ => 0.62,
        };
        // Gentle staggered spiral offset when multiple tracks share a default band.
        let phi = 0.5 * (1.0 + 5.0_f64.sqrt());
        let spread = ((track_idx as f64 * phi).fract() - 0.5) * 0.16;
        (
            track.field_x.unwrap_or(default_x).clamp(0.05, 0.95),
            track
                .field_y
                .unwrap_or((default_y + spread).clamp(0.10, 0.90))
                .clamp(0.05, 0.95),
        )
    }

    /// Live `(x, y)` in `0..=1` for a track including any autonomous neural-attractor orbit motion.
    pub fn track_field_pos(
        &self,
        track_idx: usize,
        track: &Track,
        beat: f64,
        attractor_x: f64,
        attractor_y: f64,
    ) -> (f64, f64) {
        let (bx, by) = self.track_field_base(track_idx, track);
        let orb = track.field_orbit.clamp(0.0, 1.0);
        if orb <= 0.0 {
            return (bx, by);
        }
        let phi = 0.5 * (1.0 + 5.0_f64.sqrt());
        let seed = (track_idx as f64 + 1.0) * 1.37;
        let radius = 0.22 * orb;
        let speed = 0.14 + 0.05 * ((track_idx as f64 * phi).fract());
        let ox = (beat * speed + seed).cos() * radius + attractor_x * 0.12 * orb;
        let oy = (beat * speed * phi + seed * 0.7).sin() * radius + attractor_y * 0.12 * orb;
        ((bx + ox).clamp(0.05, 0.95), (by + oy).clamp(0.05, 0.95))
    }

    /// Evaluate the global Order↔Chaos Tide curve at `beat` (`0.0` grounded ↔ `1.0` alien),
    /// combining any drawn `[[tide]]` wave with optional continuous `warp` fluctuation.
    pub fn tide_at_beat(&self, beat: f64) -> f64 {
        tide_with_warp(
            &self.tide,
            beat,
            self.warp,
            self.warp_bars,
            self.beats_per_bar(),
        )
    }

    /// Effective chaos (`0.0..=1.0`) for a track at `beat`, or `None` when Tide/Chaos/Warp is inactive.
    /// Positive `tide_follow` moves Structure → Chaos with the wave; negative `tide_follow`
    /// counter-warps (Chaos → Structure) so layers continuously trade places.
    pub fn track_chaos_at(&self, track: &Track, beat: f64) -> Option<f64> {
        let active = self.has_tide_or_warp();
        if !active && track.chaos.is_none() && track.tide_follow.is_none() {
            return None;
        }
        let global = self.tide_at_beat(beat);
        let follow = track.tide_follow.unwrap_or(if active { 1.0 } else { 0.0 });
        let target = if follow < 0.0 { 1.0 - global } else { global };
        let weight = follow.abs().clamp(0.0, 1.0);
        let base = track.chaos.unwrap_or(if active { target } else { 0.5 });
        Some((base * (1.0 - weight) + target * weight).clamp(0.0, 1.0))
    }
}

/// Evaluate a sorted `TidePoint` curve at `beat` blended with optional continuous `warp`
/// (`0.0` = off, `1.0` = full Structure ↔ Chaos organic breathing). Uses irrational multi-harmonic
/// phase ratios (golden ratio & `√2 - 1`) so Structure continuously warps into Chaos and back
/// without mechanical repetition.
pub fn tide_with_warp(
    points: &[TidePoint],
    beat: f64,
    warp: f64,
    warp_bars: f64,
    beats_per_bar: f64,
) -> f64 {
    let w = warp.clamp(0.0, 1.0);
    if w <= 0.0 {
        return tide_value(points, beat);
    }
    let cycle_beats = (warp_bars.clamp(1.0, 256.0) * beats_per_bar.max(1.0)).max(1.0);
    let phase = std::f64::consts::TAU * beat.max(0.0) / cycle_beats;
    // Starts grounded (-cos(0) = -1) -> swells smoothly into Chaos (+1) -> melts back into Structure.
    let primary = -phase.cos();
    let phi = 0.5 * (1.0 + 5.0_f64.sqrt());
    let golden = 0.30 * (phase * phi + 0.65).sin();
    let drift = 0.18 * (phase * (std::f64::consts::SQRT_2 - 1.0) - 1.1).sin();
    let wave = (0.5 + 0.5 * ((primary + golden + drift) / 1.48)).clamp(0.0, 1.0);
    if points.is_empty() {
        (0.5 * (1.0 - w) + wave * w).clamp(0.0, 1.0)
    } else {
        let base = tide_value(points, beat);
        (base + (wave - 0.5) * w * 0.85).clamp(0.0, 1.0)
    }
}

/// Evaluate a sorted `TidePoint` curve at `beat`. Points with `snap = true` hold the previous
/// level until their exact beat and jump cleanly (a musical threshold moment); otherwise segments
/// breathe with a smooth cosine ease.
pub fn tide_value(points: &[TidePoint], beat: f64) -> f64 {
    let Some(first) = points.first() else {
        return 0.5;
    };
    if beat <= first.beat || points.len() == 1 {
        return first.value.clamp(0.0, 1.0);
    }
    let idx = points.partition_point(|p| p.beat <= beat);
    let left = &points[idx - 1];
    let Some(right) = points.get(idx) else {
        return left.value.clamp(0.0, 1.0);
    };
    if right.snap {
        return left.value.clamp(0.0, 1.0);
    }
    let span = (right.beat - left.beat).max(1e-9);
    let t = ((beat - left.beat) / span).clamp(0.0, 1.0);
    let ease = 0.5 - 0.5 * (std::f64::consts::PI * t).cos();
    (left.value + (right.value - left.value) * ease).clamp(0.0, 1.0)
}

record!(Bus {
    #[serde(skip_serializing_if = "Option::is_none")]
    room_feel: Option<String> = None, false;
    gain_db: f64 = knob_default("mixer","gain_db"), false;
    pan: f64 = knob_default("mixer","pan"), false;
    mute: bool = knob_default("mixer","mute") != 0.0, false;
    solo: bool = knob_default("mixer","solo") != 0.0, false;
    fx: Vec<Device> = Vec::new(), false;
    automation: Automation = BTreeMap::new(), false;
});

record!(Device {
    name: Option<String> = None, false;
    sidechain: Option<String> = None, false;
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    bypass: bool = false, false;
    kind: String = String::new(), true;
    sound: Option<String> = None, false;
    #[serde(skip_serializing_if = "Vec::is_empty")]
    corners: Vec<String> = Vec::new(), false;
    model_a: Option<String> = None, false;
    model_b: Option<String> = None, false;
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pads: BTreeMap<String,Pad> = BTreeMap::new(), false;
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    params: BTreeMap<String,Setting> = BTreeMap::new(), false;
});

record!(Pad {
    decay_ms: f64 = knob_default("pad","decay_ms"), false;
    choke_group: u8 = knob_default("pad","choke_group") as u8, false;
    sound: String = String::new(), true;
    gain_db: f64 = knob_default("pad","gain_db"), false;
    pitch_semitones: f64 = knob_default("pad","pitch_semitones"), false;
    pan: f64 = knob_default("pad","pan"), false;
});

record!(AudioClip {
    start_beats: f64 = 0., true;
    length_beats: f64 = 1., true;
    sound: String = String::new(), true;
    offset_s: f64 = 0., false;
    loop_on: bool = false, false;
    gain_db: f64 = 0., false;
    fade_in_ms: f64 = 0., false;
    fade_out_ms: f64 = 0., false;
    reverse: bool = false, false;
    transpose_semitones: f64 = 0., false;
    tempo_fit: bool = false, false;
});
record!(NoteClip {
    start_beats: f64 = 0., true;
    length_beats: f64 = 1., true;
    notes: String = String::new(), true;
    loop_beats: Option<f64> = None, false;
});

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Clip {
    Audio(AudioClip),
    Notes(NoteClip),
}
impl Decode for Clip {
    fn decode(value: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        let fields = Fields::new(value, path, errors)?;
        let kind = fields.read::<String>("kind", true, errors)?;
        let mut data = value.clone();
        data.as_table_mut()?.remove("kind");
        match kind.as_str() {
            "audio" => AudioClip::decode(&data, path, errors).map(Self::Audio),
            "notes" => NoteClip::decode(&data, path, errors).map(Self::Notes),
            _ => {
                errors.push(format!("{path}.kind: {kind:?} must be audio or notes"));
                None
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start_beats: f64,
    pub pitch: u8,
    pub length_beats: f64,
    pub velocity: f64,
}

/// Looped clips may represent up to 2^53 frames without expanding. A document
/// edit that writes individual timeline events must stay within an interactive
/// memory budget (about 4 MB of note events per command).
pub const MAX_WRITTEN_EVENTS: usize = 100_000;

/// A note event including continuous per-note microtonal detune in cents (`-1200..=1200`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct TunedNote {
    #[serde(default, skip_serializing_if = "PitchOrnament::is_none")]
    pub ornament: PitchOrnament,
    pub start_beats: f64,
    pub pitch: u8,
    pub cents: f32,
    pub length_beats: f64,
    pub velocity: f64,
}

impl TunedNote {
    /// Lossless text representation shared by clip transformations and editors.
    pub fn to_line(&self) -> String {
        let pitch = if self.cents != 0. {
            format!("{}{:+}c", self.pitch, self.cents)
        } else {
            self.pitch.to_string()
        };
        let mut line = format!(
            "{} {pitch} {} {}",
            self.start_beats, self.length_beats, self.velocity
        );
        if !self.ornament.is_none() {
            line.push(' ');
            line.push_str(&self.ornament.token());
        }
        line
    }
}

/// MIDI 60 = C4; a single sharp or flat may follow a letter.
pub fn pitch(text: &str) -> Option<u8> {
    if let Ok(n) = text.parse::<u8>() {
        return (n <= 127).then_some(n);
    }
    let bytes = text.as_bytes();
    let semitone = match bytes.first()?.to_ascii_uppercase() {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let (accidental, skip) = match bytes.get(1) {
        Some(b'#') => (1, 2),
        Some(b'b') => (-1, 2),
        _ => (0, 1),
    };
    let octave: i8 = text.get(skip..)?.parse().ok()?;
    let midi = (i16::from(octave) + 1) * 12 + semitone + accidental;
    (0..128).contains(&midi).then_some(midi as u8)
}

/// Parse a pitch token with an optional inline continuous cent offset, e.g.
/// `D4+35c`, `A4-50c`, `60+18.5c`, or plain `C4` / `60`. Cents must be in `-1200..=1200`.
pub fn parse_pitch_cents(text: &str) -> Option<(u8, f32)> {
    if let Some(body) = text.strip_suffix('c') {
        let sign_pos = body.rfind(['+', '-'])?;
        let base = &body[..sign_pos];
        let offset = &body[sign_pos..];
        let p = pitch(base)?;
        let cents: f32 = offset.parse().ok()?;
        if !cents.is_finite() || !(-1200.0..=1200.0).contains(&cents) {
            return None;
        }
        return Some((p, cents));
    }
    pitch(text).map(|p| (p, 0.0))
}

fn read_notes(
    text: &str,
    path: &str,
    errors: &mut Vec<String>,
    mut visit: impl FnMut(usize, TunedNote, &mut Vec<String>),
) {
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let line_nr = i + 1;
        let parts: Vec<_> = line.split_whitespace().collect();
        if !(4..=5).contains(&parts.len()) {
            errors.push(format!("{path}[line {line_nr}]: expected four fields: start_beats pitch length_beats velocity, with an optional fifth ornament"));
            continue;
        }
        let ornament = match parts.get(4) {
            None => PitchOrnament::None,
            Some(token) => match PitchOrnament::from_token(token) {
                Some(ornament) => ornament,
                None => {
                    errors.push(format!(
                        "{path}[line {line_nr}].ornament: invalid contour {token:?}"
                    ));
                    continue;
                }
            },
        };
        let number = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
        let start = number(parts[0]).filter(|v| *v >= 0.);
        let key = parse_pitch_cents(parts[1]);
        let length = number(parts[2]).filter(|v| *v > 0.);
        let velocity = number(parts[3]).filter(|v| (0.0..=1.0).contains(v));
        for (invalid, name, allowed, token) in [
            (
                start.is_none(),
                "start_beats",
                "a finite number >= 0",
                parts[0],
            ),
            (
                key.is_none(),
                "pitch",
                "a note name (C4 = 60) or MIDI 0..127 with optional +/-Nc cents (-1200..1200)",
                parts[1],
            ),
            (
                length.is_none(),
                "length_beats",
                "a finite number > 0",
                parts[2],
            ),
            (
                velocity.is_none(),
                "velocity",
                "a finite number in 0..1",
                parts[3],
            ),
        ] {
            if invalid {
                errors.push(format!(
                    "{path}[line {line_nr}].{name}: {token:?} must be {allowed}"
                ));
            }
        }
        if let (Some(start_beats), Some((pitch, cents)), Some(length_beats), Some(velocity)) =
            (start, key, length, velocity)
        {
            visit(
                line_nr,
                TunedNote {
                    ornament,
                    start_beats,
                    pitch,
                    cents,
                    length_beats,
                    velocity,
                },
                errors,
            );
        }
    }
}

pub fn parse_notes(text: &str) -> Result<Vec<Note>, String> {
    let mut notes = Vec::new();
    let mut errors = Vec::new();
    read_notes(text, "notes", &mut errors, |_, n, _| {
        notes.push(Note {
            start_beats: n.start_beats,
            pitch: n.pitch,
            length_beats: n.length_beats,
            velocity: n.velocity,
        });
    });
    if errors.is_empty() {
        Ok(notes)
    } else {
        Err(errors.join("\n"))
    }
}

/// Parse a notes block preserving optional per-note microtonal cent offsets.
pub use parse_ornamented_notes as parse_tuned_notes;

pub fn parse_ornamented_notes(text: &str) -> Result<Vec<TunedNote>, String> {
    let mut notes = Vec::new();
    let mut errors = Vec::new();
    read_notes(text, "notes", &mut errors, |_, n, _| notes.push(n));
    if errors.is_empty() {
        Ok(notes)
    } else {
        Err(errors.join("\n"))
    }
}

impl Project {
    /// Every instrument and insert with its project path, e.g. `tracks.lead.fx[0]`.
    pub fn devices(&self) -> impl Iterator<Item = (String, &Device)> {
        let tracks = self.tracks.iter().flat_map(|(name, t)| {
            let path = format!("tracks.{name}");
            t.instrument
                .iter()
                .map(move |d| (format!("tracks.{name}.instrument"), d))
                .chain(fx_paths(path, &t.fx))
        });
        let returns = self
            .returns
            .iter()
            .flat_map(|(name, b)| fx_paths(format!("returns.{name}"), &b.fx));
        tracks
            .chain(returns)
            .chain(fx_paths("master".into(), &self.master.fx))
    }

    pub fn ordered_returns(&self) -> impl Iterator<Item = &String> {
        self.return_order.iter().chain(
            self.return_order
                .is_empty()
                .then(|| self.returns.keys())
                .into_iter()
                .flatten(),
        )
    }

    /// An explicit section key applies from its start up to its end.
    pub fn key_at(&self, beat: f64) -> &str {
        self.sections
            .values()
            .filter(|s| s.start_beats <= beat && beat < s.start_beats + s.length_beats)
            .max_by(|a, b| a.start_beats.total_cmp(&b.start_beats))
            .and_then(|s| s.key.as_deref())
            .unwrap_or(&self.key)
    }

    /// Recover as many independent diagnostics as possible from well-formed TOML.
    /// Only use the partial model for further diagnostics when errors are present.
    pub(crate) fn inspect(text: &str) -> Result<(Self, Vec<String>), String> {
        let table: toml::Table = toml::from_str(text).map_err(|e| format!("project.toml: {e}"))?;
        let mut errors = Vec::new();
        let p = Self::decode(&Value::Table(table), "", &mut errors).expect("root is a table");
        p.problems(&mut errors);
        Ok((p, errors))
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let (p, errors) = Self::inspect(text)?;
        if errors.is_empty() {
            Ok(p)
        } else {
            Err(errors.join("\n"))
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let mut errors = Vec::new();
        self.problems(&mut errors);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n"))
        }
    }
    pub fn to_text(&self) -> Result<String, String> {
        self.validate()?;
        toml::to_string_pretty(self).map_err(|e| e.to_string())
    }
}

fn fx_paths(path: String, fx: &[Device]) -> impl Iterator<Item = (String, &Device)> {
    fx.iter()
        .enumerate()
        .map(move |(i, d)| (format!("{path}.fx[{i}]"), d))
}

pub use validate::{Target, resolve_target};

impl Default for Clip {
    fn default() -> Self {
        Self::Audio(AudioClip::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadence_only_warp_link_round_trips() {
        let project = Project::parse(
            r#"
order = ["a", "b"]
[[links]]
from = "a"
to = "b"
sound_warp = 0.0
cadence_warp = 0.7
[tracks.a]
[tracks.b]
"#,
        )
        .unwrap();
        let round_trip = Project::parse(&project.to_text().unwrap()).unwrap();
        assert_eq!(round_trip.links, project.links);
    }

    #[test]
    fn story_light_and_depth_round_trip_and_omit_defaults() {
        let legacy = "order = [\"wood\"]\n[tracks.wood]\n";
        let project = Project::parse(legacy).unwrap();
        assert_eq!(project.light, 1.0);
        assert!(project.story.is_none());
        assert!(project.tracks["wood"].depth.is_none());
        let canonical = project.to_text().unwrap();
        for field in ["story", "light", "depth"] {
            assert!(!canonical.contains(&format!("{field} =")));
        }
        let text = format!("story = \"A quiet return\"\nlight = 0.2\n{legacy}depth = 0.65");
        let project = Project::parse(&text).unwrap();
        assert_eq!(project.story.as_deref(), Some("A quiet return"));
        assert_eq!(project.light, 0.2);
        assert_eq!(project.tracks["wood"].depth, Some(0.65));
        assert_eq!(
            Project::parse(&project.to_text().unwrap()).unwrap(),
            project
        );
        let invalid = text.replace("0.2", "nan").replace("0.65", "inf");
        let error = Project::parse(&invalid).unwrap_err();
        assert!(error.contains("light:") && error.contains("tracks.wood.depth:"));
    }

    #[test]
    fn all_bundled_projects_keep_omitted_defaults_and_round_trip_canonically() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let books = ["examples", "songs"].into_iter().flat_map(|dir| {
            std::fs::read_dir(root.join(dir))
                .unwrap()
                .map(|entry| entry.unwrap().path().join(crate::PROJECT_FILE))
        });
        let mut checked = 0;
        for path in books.filter(|path| path.is_file()) {
            let before = std::fs::read_to_string(&path).unwrap();
            let project = Project::parse(&before)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let source: Value = toml::from_str(&before).unwrap();
            if source.get("story").is_none() {
                assert!(project.story.is_none());
            }
            if source.get("light").is_none() {
                assert_eq!(project.light, 1.0);
            }
            for (name, track) in &project.tracks {
                if source["tracks"][name.as_str()].get("depth").is_none() {
                    assert!(track.depth.is_none());
                }
            }
            let canonical = project.to_text().unwrap();
            let serialized: Value = toml::from_str(&canonical).unwrap();
            for key in ["tuning", "raga", "ascent", "tanpura"] {
                if source.get(key).is_none() {
                    assert!(serialized.get(key).is_none(), "{}: {key}", path.display());
                }
            }
            for name in project.tracks.keys() {
                if source["tracks"][name.as_str()]
                    .get("shruti_follow")
                    .is_none()
                {
                    assert!(
                        serialized["tracks"][name.as_str()]
                            .get("shruti_follow")
                            .is_none()
                    );
                }
            }
            let round_trip = Project::parse(&canonical).unwrap();
            assert_eq!(round_trip, project);
            assert_eq!(round_trip.to_text().unwrap(), canonical);
            checked += 1;
        }
        assert!(checked >= 10, "checked {checked} projects");
    }

    #[test]
    fn yoga_config_rejects_noncanonical_slugs_ranges_and_unknown_knobs() {
        let invalid = r#"
tuning = "equal"
raga = "warm_hart"
ascent = nan
order = ["lead"]
[tracks.lead]
shruti_follow = 1.01
[tanpura]
enabled = false
string = "pa"
jawari = -0.01
level_db = 7
extra = 1
"#;
        let error = Project::parse(invalid).unwrap_err();
        for path in [
            "tuning",
            "raga",
            "ascent",
            "tracks.lead.shruti_follow",
            "tanpura.string",
            "tanpura.jawari",
            "tanpura.level_db",
            "tanpura.extra",
        ] {
            assert!(error.contains(path), "{path}: {error}");
        }

        let enabled = Project::parse(
            r#"
tuning = "22_shruti"
raga = "malkauns"
ascent = 0.25
order = ["lead"]
[tracks.lead]
shruti_follow = 0.8
[tanpura]
enabled = true
string = "sa_ma"
jawari = 0.52
level_db = -16
"#,
        )
        .unwrap();
        assert_eq!(
            Project::parse(&enabled.to_text().unwrap()).unwrap(),
            enabled
        );
    }

    #[test]
    fn named_sections_round_trip_and_change_key_only_inside_their_range() {
        let text = r#"
key = "D Dorian"
[sections.opening]
start_beats = 0
length_beats = 8
[sections.bridge]
start_beats = 8
length_beats = 4
key = "F minor"
"#;
        let project = Project::parse(text).unwrap();
        assert_eq!(project.key_at(7.99), "D Dorian");
        assert_eq!(project.key_at(8.), "F minor");
        assert_eq!(project.key_at(12.), "D Dorian");
        assert_eq!(
            Project::parse(&project.to_text().unwrap()).unwrap(),
            project
        );
        assert!(
            Project::parse(&text.replace("length_beats = 4", "length_beats = 0"))
                .unwrap_err()
                .contains("sections.bridge.length_beats")
        );
    }

    #[test]
    fn reference_example_is_complete_and_canonical_round_trip_is_exact() {
        let reference = describe();
        let text = reference
            .split_once("COMPLETE SYNTH EXAMPLE\n")
            .unwrap()
            .1
            .split_once("\nKNOB TABLES")
            .unwrap()
            .0;
        let p = Project::parse(text).unwrap();
        let once = p.to_text().unwrap();
        assert_eq!(Project::parse(&once).unwrap().to_text().unwrap(), once);
        assert!(once.contains("0 D3 1 0.8\n2 A3 1.5 0.65"));
        assert_eq!(pitch("Db4"), Some(61));
        assert_eq!(pitch("C-1"), Some(0));
        assert_eq!(pitch("G9"), Some(127));
    }

    #[test]
    fn continuous_warp_breathes_between_structure_and_chaos_and_supports_counter_warp() {
        let mut p = Project {
            warp: 0.9,
            warp_bars: 8.0,
            order: vec!["lead".into(), "bed".into()],
            ..Project::default()
        };
        p.tracks.insert(
            "lead".into(),
            Track {
                tide_follow: Some(1.0),
                ..Track::default()
            },
        );
        p.tracks.insert(
            "bed".into(),
            Track {
                tide_follow: Some(-1.0),
                ..Track::default()
            },
        );
        let serialized = p.to_text().unwrap();
        let parsed = Project::parse(&serialized).unwrap();
        assert_eq!(parsed, p);

        // Over 32 beats (8 bars) the continuous warp should sweep from grounded (<0.25)
        // up into chaos (>0.75) and return back down without flatlining.
        let mut lo = 1.0_f64;
        let mut hi = 0.0_f64;
        for step in 0..=64 {
            let beat = step as f64 * 0.5;
            let v = parsed.tide_at_beat(beat);
            lo = lo.min(v);
            hi = hi.max(v);
            let lead_c = parsed.track_chaos_at(&parsed.tracks["lead"], beat).unwrap();
            let bed_c = parsed.track_chaos_at(&parsed.tracks["bed"], beat).unwrap();
            assert!((lead_c + bed_c - 1.0).abs() < 1e-6);
        }
        assert!(lo < 0.25, "expected grounded trough < 0.25, got {lo}");
        assert!(hi > 0.75, "expected chaotic crest > 0.75, got {hi}");

        // Off by default (warp = 0): tide_at_beat stays 0.5 and track_chaos_at is None.
        let default_proj = Project::default();
        assert!(!default_proj.has_tide_or_warp());
        assert_eq!(default_proj.tide_at_beat(12.0), 0.5);
        assert!(
            default_proj
                .track_chaos_at(&Track::default(), 12.0)
                .is_none()
        );
    }
    #[test]
    fn aggregates_types_names_knob_ranges_and_multiple_note_errors() {
        let text = r#"
order = ["riff"]
time_signature = [4, "x"]
bogus = false
[tracks.riff]
pan = 2
mute = "yes"
[tracks.riff.instrument]
kind = "sampler"
sound = "missing"
params = { voices = 3.5, unknowable = 6 }
[[tracks.riff.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = '''
0 R2 1 3
2 C4 1 0.5
'''
[tracks.riff.automation]
"fx.0.mix" = [[0, 1]]
"#;
        let errors = Project::parse(text).unwrap_err();
        for expected in [
            "time_signature[1]",
            "bogus:",
            "tracks.riff.pan:",
            "tracks.riff.mute:",
            "tracks.riff.instrument.sound: no sound named",
            "tracks.riff.instrument.params.voices:",
            "tracks.riff.instrument.params.unknowable:",
            "tracks.riff.clips[0].notes[line 1].pitch:",
            "tracks.riff.clips[0].notes[line 1].velocity:",
            "tracks.riff.clips[0].notes[line 2].length_beats:",
            "tracks.riff.automation.\"fx.0.mix\":",
        ] {
            assert!(
                errors.contains(expected),
                "{expected} missing from {errors}"
            )
        }
    }
    #[test]
    fn sampler_region_constraints_include_automation_breakpoints() {
        let text = r#"
order = ["lead"]
[sounds.pluck]
file = "sounds/pluck.wav"
[tracks.lead.instrument]
kind = "sampler"
sound = "pluck"
[tracks.lead.automation]
"instrument.start" = [[2, 0.8]]
"instrument.end" = [[0, 1], [4, 0.5]]
"#;
        let errors = Project::parse(text).unwrap_err();
        assert!(
            errors.contains("near beat 4, start must be below end"),
            "{errors}"
        );
    }
}
