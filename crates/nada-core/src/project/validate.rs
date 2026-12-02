use super::decode::child;
use super::*;
use crate::devices::{Param, Spec, specs};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Mixer(usize),
    Instrument(usize),
    Effect(usize, usize),
    Send(usize),
    Space(usize),
    Pad(u8, usize),
}

fn names<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let list = names.into_iter().collect::<Vec<_>>().join(", ");
    if list.is_empty() {
        "(none)".into()
    } else {
        list
    }
}
fn knob(kind: &str, field: &str) -> Result<(usize, &'static Param), String> {
    let s = spec(kind).ok_or_else(|| format!("unknown device {kind:?}"))?;
    s.params
        .iter()
        .enumerate()
        .find(|(_, p)| p.name == field)
        .ok_or_else(|| {
            format!(
                "no {kind} knob named {field:?}; knobs are: {}",
                names(s.params.iter().map(|p| p.name))
            )
        })
}

pub fn resolve_target(
    path: &str,
    instrument: Option<&Device>,
    fx: &[Device],
    sends: &BTreeMap<String, f64>,
) -> Result<(Target, &'static Param), String> {
    let parts: Vec<_> = path.split('.').collect();
    let instrument = || instrument.ok_or_else(|| "this channel needs an instrument".to_string());
    match parts.as_slice() {
        [field] => knob("mixer", field).map(|(i, p)| (Target::Mixer(i), p)),
        ["space", field] => knob("space", field).map(|(i, p)| (Target::Space(i), p)),
        ["instrument", field] => knob(&instrument()?.kind, field).map(|(i, p)| (Target::Instrument(i), p)),
        ["fx", name, field] => {
            let i = fx.iter().position(|d| d.name.as_deref() == Some(*name)).ok_or_else(|| {
                let available = names(fx.iter().filter_map(|d| d.name.as_deref()));
                format!("no effect named {name:?}; effects are: {available}")
            })?;
            knob(&fx[i].kind, field).map(|(j, p)| (Target::Effect(i, j), p))
        }
        ["sends", name, "gain_db"] => {
            let i = sends.keys().position(|key| key == name).ok_or_else(|| {
                format!("no send named {name:?}; sends are: {}", names(sends.keys().map(String::as_str)))
            })?;
            knob("send", "gain_db").map(|(_, p)| (Target::Send(i), p))
        }
        ["instrument", "pads", key, field] => {
            let d = instrument()?;
            if d.kind != "drums" || !d.pads.contains_key(*key) {
                return Err(format!("expected a mapped drum pad; pads are: {}", names(d.pads.keys().map(String::as_str))));
            }
            let pitch = key.parse::<u8>().map_err(|_| "pad must be a MIDI number".to_string())?;
            knob("pad", field).map(|(i, p)| (Target::Pad(pitch, i), p))
        }
        _ => Err("expected a mixer knob, space.KNOB, instrument.KNOB, instrument.pads.NOTE.KNOB, fx.NAME.KNOB or sends.NAME.gain_db".into()),
    }
}

fn check_setting(path: &str, v: &Setting, p: &Param, errors: &mut Vec<String>) {
    match v.value(p) {
        Ok(n) => value_at(path, n, p, errors),
        Err(e) => errors.push(format!("{path}: {e}")),
    }
}
fn value_at(path: &str, v: f64, p: &Param, errors: &mut Vec<String>) {
    if p.accepts(v) {
        return;
    }
    let reason = if !v.is_finite() {
        format!("expected a finite number in {}..{}", p.min, p.max)
    } else if v < p.min {
        format!("{v} is below the minimum {}", p.min)
    } else if v > p.max {
        format!("{v} is above the maximum {}", p.max)
    } else {
        format!("{v} must be an integer in {}..{}", p.min, p.max)
    };
    errors.push(format!("{path}: {reason}"))
}

fn fixed_knobs(path: &str, kind: &str, values: &[(&str, f64)], errors: &mut Vec<String>) {
    for &(field, v) in values {
        value_at(
            &child(path, field),
            v,
            knob(kind, field).expect("built-in knob").1,
            errors,
        );
    }
}
fn optional_choice(path: &str, value: Option<&str>, choices: &[&str], errors: &mut Vec<String>) {
    if value.is_some_and(|value| !choices.contains(&value)) {
        errors.push(format!("{path}: choose one of {}", choices.join(", ")));
    }
}

fn optional_range(path: &str, value: Option<f64>, min: f64, max: f64, errors: &mut Vec<String>) {
    if value.is_some_and(|value| !(min..=max).contains(&value)) {
        errors.push(format!("{path}: expected a number in {min}..{max}"));
    }
}

fn check_name(path: &str, errors: &mut Vec<String>, name: &str) {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        errors.push(format!(
            "{path}: names use one or more ASCII letters, digits, underscores or hyphens"
        ))
    }
}

impl Project {
    fn check_sound(&self, path: &str, name: &str, errors: &mut Vec<String>) {
        if !self.sounds.contains_key(name) {
            errors.push(format!(
                "{path}: no sound named {name:?}; sounds are: {}",
                names(self.sounds.keys().map(String::as_str))
            ))
        }
    }
    fn check_device(&self, path: &str, d: &Device, is_instrument: bool, errors: &mut Vec<String>) {
        let allowed = |s: &&Spec| {
            if is_instrument {
                s.is_instrument()
            } else {
                s.is_effect()
            }
        };
        if !spec(&d.kind).is_some_and(|s| allowed(&s)) {
            errors.push(format!(
                "{path}.kind: {:?} must be one of: {}",
                d.kind,
                names(specs().iter().filter(allowed).map(|s| s.name))
            ));
        }
        for (field, v) in &d.params {
            let path = child(&format!("{path}.params"), field);
            match knob(&d.kind, field) {
                Ok((_, p)) => check_setting(&path, v, p, errors),
                Err(e) => errors.push(format!("{path}: {e}")),
            }
        }
        if let Some(name) = &d.sidechain {
            if !spec(&d.kind).is_some_and(Spec::supports_sidechain) {
                errors.push(format!(
                    "{path}.sidechain: only compressor, symbiosis and bridge accept a partner track"
                ));
            }
            if !self.tracks.contains_key(name) {
                errors.push(format!(
                    "{path}.sidechain: no track named {name:?}; choose {}",
                    names(self.tracks.keys().map(String::as_str))
                ));
            }
        }
        if is_instrument && d.name.is_some() {
            errors.push(format!("{path}.name: only inserts have a chain name"));
        }
        if is_instrument && d.bypass {
            errors.push(format!("{path}.bypass: bypass applies to effects"));
        }
        let needs_sound = matches!(d.kind.as_str(), "sampler" | "texture");
        match &d.sound {
            Some(name) if needs_sound => self.check_sound(&format!("{path}.sound"), name, errors),
            Some(_) => errors.push(format!(
                "{path}.sound: only sampler and texture take a sound"
            )),
            None if needs_sound => errors.push(format!(
                "{path}.sound: choose a sound from: {}",
                names(self.sounds.keys().map(String::as_str))
            )),
            None => {}
        }
        if !d.corners.is_empty() {
            if d.kind != "chimera" {
                errors.push(format!("{path}.corners: only chimera has corners"));
            } else if d.corners.len() != 4 {
                errors.push(format!(
                    "{path}.corners: list exactly four corners, A B C D, or omit the field"
                ));
            }
            for (i, corner) in d.corners.iter().enumerate() {
                if !self.sounds.contains_key(corner)
                    && crate::devices::chimera::Archetype::from_key(corner).is_none()
                {
                    errors.push(format!(
                        "{path}.corners[{i}]: {corner:?} is neither a sound nor an archetype; sounds are: {}; archetypes are: {}",
                        names(self.sounds.keys().map(String::as_str)),
                        names(crate::devices::chimera::Archetype::ALL.map(|a| a.key()))
                    ));
                }
            }
        }
        for (field, model) in [("model_a", &d.model_a), ("model_b", &d.model_b)] {
            match model {
                Some(_) if d.kind != "neural_amp" => {
                    errors.push(format!("{path}.{field}: only neural_amp loads amp models"))
                }
                Some(m) if m.trim().is_empty() => errors.push(format!(
                    "{path}.{field}: name a rig such as boutique_tube or a .nam file, or omit the field"
                )),
                _ => {}
            }
        }
        if !d.pads.is_empty() && d.kind != "drums" {
            errors.push(format!("{path}.pads: only drums have pads"))
        }
        for (key, pad) in &d.pads {
            let path = child(&format!("{path}.pads"), key);
            if !key
                .parse::<u8>()
                .is_ok_and(|n| n < 128 && n.to_string() == *key)
            {
                errors.push(format!(
                    "{path}: pad keys must be decimal MIDI numbers 0..127 without leading zeros"
                ))
            }
            self.check_sound(&format!("{path}.sound"), &pad.sound, errors);
            fixed_knobs(
                &path,
                "pad",
                &[
                    ("gain_db", pad.gain_db),
                    ("pan", pad.pan),
                    ("decay_ms", pad.decay_ms),
                    ("choke_group", f64::from(pad.choke_group)),
                    ("pitch_semitones", pad.pitch_semitones),
                ],
                errors,
            );
        }
    }
    fn frame_at(&self, beat: f64) -> u64 {
        (beat * (60. * f64::from(crate::SAMPLE_RATE) / self.tempo_bpm)).round() as u64
    }

    fn beat_valid(&self, beat: f64) -> bool {
        // The frame index must survive conversion to f64 in time-varying DSP.
        beat.is_finite()
            && beat >= 0.
            && beat * (60. * f64::from(crate::SAMPLE_RATE) / self.tempo_bpm) < (1u64 << 53) as f64
    }
    fn check_clip(&self, path: &str, clip: &Clip, inst: Option<&Device>, errors: &mut Vec<String>) {
        let (start, len) = match clip {
            Clip::Audio(c) => {
                self.check_sound(&format!("{path}.sound"), &c.sound, errors);
                if c.tempo_fit
                    && self
                        .sounds
                        .get(&c.sound)
                        .is_none_or(|s| s.source_tempo_bpm.is_none())
                {
                    errors.push(format!(
                        "{path}.tempo_fit: set source_tempo_bpm on the sound first"
                    ));
                }
                for (key, val, lo, hi) in [
                    ("offset_s", c.offset_s, 0., (1u64 << 53) as f64 / 48000.),
                    ("fade_in_ms", c.fade_in_ms, 0., 600000.),
                    ("fade_out_ms", c.fade_out_ms, 0., 600000.),
                    ("gain_db", c.gain_db, -96., 24.),
                    ("transpose_semitones", c.transpose_semitones, -48., 48.),
                ] {
                    if !(lo..=hi).contains(&val) {
                        errors.push(format!("{path}.{key}: expected {lo}..{hi}"));
                    }
                }
                (c.start_beats, c.length_beats)
            }
            Clip::Notes(NoteClip {
                start_beats,
                length_beats,
                notes,
                loop_beats,
            }) => {
                let pattern = loop_beats.unwrap_or(*length_beats);
                if !self.beat_valid(pattern) || self.frame_at(pattern) == 0 {
                    errors.push(format!("{path}.loop_beats: expected at least one frame"));
                }
                if inst.is_none() {
                    errors.push(format!(
                        "{path}.kind: a notes clip requires an instrument on its track"
                    ))
                }
                read_notes(notes, &format!("{path}.notes"), errors, |i, n, errors| {
                    if n.start_beats + n.length_beats
                        > pattern + f64::EPSILON * pattern.abs().max(1.) * 4.
                    {
                        errors.push(format!("{path}.notes[line {i}].length_beats: note must end within the pattern ({pattern} beats)"));
                    }
                    if self.frame_at(start_beats + n.start_beats + n.length_beats)
                        <= self.frame_at(start_beats + n.start_beats)
                    {
                        errors.push(format!("{path}.notes[line {i}].length_beats: note must last at least one frame after rounding"));
                    }
                    if let Some(d) = inst
                        && d.kind == "drums"
                        && !d.pads.contains_key(&n.pitch.to_string())
                    {
                        errors.push(format!(
                            "{path}.notes[line {i}].pitch: {} needs a mapped pad; pads are: {}",
                            n.pitch,
                            names(d.pads.keys().map(String::as_str))
                        ))
                    }
                });
                (*start_beats, *length_beats)
            }
        };
        self.check_range(path, start, len, errors);
    }
    fn check_range(&self, path: &str, start: f64, len: f64, errors: &mut Vec<String>) {
        if !self.beat_valid(start) {
            errors.push(format!(
                "{path}.start_beats: expected a nonnegative beat within the 2^53-frame timeline"
            ))
        }
        if !(len > 0.
            && self.beat_valid(len)
            && self.beat_valid(start + len)
            && self.frame_at(start + len) > self.frame_at(start))
        {
            errors.push(format!("{path}.length_beats: expected at least one frame after rounding, ending below frame 2^53"))
        }
    }
    fn check_channel(
        &self,
        path: &str,
        fx: &[Device],
        inst: Option<&Device>,
        sends: &BTreeMap<String, f64>,
        automation: &Automation,
        errors: &mut Vec<String>,
    ) {
        let mut seen = BTreeSet::new();
        for (i, e) in fx.iter().enumerate() {
            let location = format!("{path}.fx[{i}].name");
            match &e.name {
                None => errors.push(format!("{location}: every effect needs a name")),
                Some(name) => {
                    check_name(&location, errors, name);
                    if !seen.insert(name) {
                        errors.push(format!("{location}: repeated effect name {name:?}"));
                    }
                }
            }
            self.check_device(&format!("{path}.fx[{i}]"), e, false, errors);
        }
        if let Some(d) = inst {
            self.check_device(&format!("{path}.instrument"), d, true, errors);
        }
        for (target, points) in automation {
            let p = child(&format!("{path}.automation"), target);
            let param = match resolve_target(target, inst, fx, sends) {
                Ok((_, param)) => Some(param),
                Err(e) => {
                    errors.push(format!("{p}: {e}"));
                    None
                }
            };
            if target.starts_with("space.") && !path.starts_with("tracks.") {
                errors.push(format!("{p}: spatial automation belongs to a track"));
            }
            if path == "master" && target == "solo" {
                errors.push(format!("{p}: solo applies to tracks and returns"))
            }
            if points.is_empty() {
                errors.push(format!("{p}: expected at least one [beat, value] point"))
            }
            for (i, (time, v)) in points.iter().enumerate() {
                let t = *time;
                if !self.beat_valid(t)
                    || i > 0 && self.frame_at(t) <= self.frame_at(points[i - 1].0)
                {
                    errors.push(format!("{p}[{i}][0]: points must fall on strictly increasing nonnegative frames below 2^53"))
                }
                if let Some(param) = param {
                    check_setting(&format!("{p}[{i}][1]"), v, param, errors);
                }
            }
        }
        if let Some(d) = inst
            && d.kind == "sampler"
        {
            sampler_regions(path, d, automation, |beat| self.frame_at(beat), errors)
        }
    }

    pub(super) fn problems(&self, errors: &mut Vec<String>) {
        if let Some(plan) = &self.plan
            && let Err(error) = plan.validate()
        {
            errors.push(error);
        }
        use crate::nada_yoga::{RAGA_SLUGS, TANPURA_STRINGS, TUNING_SLUGS};
        optional_choice(
            "chant_school",
            self.chant_school.as_deref(),
            &crate::samaveda::ChantSchool::ALL.map(|s| s.slug()),
            errors,
        );
        optional_choice("tuning", self.tuning.as_deref(), &TUNING_SLUGS, errors);
        optional_choice("raga", self.raga.as_deref(), &RAGA_SLUGS, errors);
        optional_range("ascent", self.ascent, 0.0, 1.0, errors);
        if let Some(tanpura) = &self.tanpura {
            optional_choice(
                "tanpura.string",
                tanpura.string.as_deref(),
                &TANPURA_STRINGS,
                errors,
            );
            optional_range("tanpura.jawari", tanpura.jawari, 0.0, 1.0, errors);
            optional_range("tanpura.level_db", tanpura.level_db, -60.0, 6.0, errors);
        }
        if !(1.0..=999.).contains(&self.tempo_bpm) {
            errors.push("tempo_bpm: expected a number in 1..999 BPM".into());
        }
        if !(0.0..=1.).contains(&self.alive) {
            errors.push("alive: expected a number in 0..1".into());
        }
        if !(0.0..=1.0).contains(&self.light) {
            errors.push("light: expected a number in 0..1".into());
        }
        if !(0.0..=1.).contains(&self.warp) {
            errors.push("warp: expected a number in 0..1".into());
        }
        if !(1.0..=256.).contains(&self.warp_bars) {
            errors.push("warp_bars: expected a number in 1..256 bars".into());
        }
        if !(0.0..=1.).contains(&self.field_gravity) {
            errors.push("field_gravity: expected a number in 0..1".into());
        }
        for (i, link) in self.links.iter().enumerate() {
            if !self.tracks.contains_key(&link.from) {
                errors.push(format!(
                    "links[{i}].from: no track named {:?}; tracks are: {}",
                    link.from,
                    names(self.tracks.keys().map(String::as_str))
                ));
            }
            if !self.tracks.contains_key(&link.to) {
                errors.push(format!(
                    "links[{i}].to: no track named {:?}; tracks are: {}",
                    link.to,
                    names(self.tracks.keys().map(String::as_str))
                ));
            }
            if !link.from.is_empty() && link.from == link.to {
                errors.push(format!(
                    "links[{i}]: cannot warp a track into itself ({:?})",
                    link.from
                ));
            }
            if !(0.0..=1.0).contains(&link.sound_warp) {
                errors.push(format!("links[{i}].sound_warp: expected a number in 0..1"));
            }
            if !(0.0..=1.0).contains(&link.cadence_warp) {
                errors.push(format!(
                    "links[{i}].cadence_warp: expected a number in 0..1"
                ));
            }
        }
        for (i, pt) in self.tide.iter().enumerate() {
            if !self.beat_valid(pt.beat)
                || i > 0 && self.frame_at(pt.beat) <= self.frame_at(self.tide[i - 1].beat)
            {
                errors.push(format!(
                    "tide[{i}].beat: points must fall on strictly increasing nonnegative frames below 2^53"
                ));
            }
            if !(0.0..=1.0).contains(&pt.value) {
                errors.push(format!("tide[{i}].value: expected a number in 0..1"));
            }
        }
        if self.time_signature[0] == 0 {
            errors.push("time_signature[0]: expected a numerator in 1..255".into());
        }
        if !self.time_signature[1].is_power_of_two() {
            errors.push("time_signature[1]: expected a power of two in 1..128".into());
        }
        for (name, section) in &self.sections {
            let path = child("sections", name);
            check_name(&path, errors, name);
            self.check_range(&path, section.start_beats, section.length_beats, errors);
            if section.key.as_ref().is_some_and(|k| k.trim().is_empty()) {
                errors.push(format!("{path}.key: provide a key or omit the field"));
            }
        }
        if !self.return_order.is_empty() {
            let listed: BTreeSet<_> = self.return_order.iter().collect();
            if listed.len() != self.return_order.len()
                || listed.len() != self.returns.len()
                || self.returns.keys().any(|name| !listed.contains(name))
            {
                errors.push(
                    "return_order: include every return name exactly once or omit this field"
                        .into(),
                );
            }
        }
        for (name, s) in &self.sounds {
            let p = child("sounds", name);
            check_name(&p, errors, name);
            if s.file.is_empty()
                || s.file.contains(['\\', ':', '\0'])
                || s.file.starts_with('/')
                || s.file.split('/').any(|c| matches!(c, "" | "." | ".."))
            {
                errors.push(format!("{p}.file: expected a project-relative WAV path using / separators and no . or .. components"));
            }
            if s.root_note.is_some_and(|n| n > 127) {
                errors.push(format!("{p}.root_note: expected MIDI 0..127"));
            }
            if s.source_tempo_bpm
                .is_some_and(|n| !(1.0..=999.).contains(&n))
            {
                errors.push(format!(
                    "{p}.source_tempo_bpm: expected a number in 1..999 BPM"
                ));
            }
        }
        let mut seen = BTreeSet::new();
        for (i, name) in self.order.iter().enumerate() {
            if !self.tracks.contains_key(name) {
                errors.push(format!(
                    "order[{i}]: no track named {name:?}; tracks are: {}",
                    names(self.tracks.keys().map(String::as_str))
                ));
            }
            if !seen.insert(name) {
                errors.push(format!(
                    "order[{i}]: repeated track {name:?}; list each track exactly once"
                ));
            }
        }
        for (name, t) in &self.tracks {
            let p = child("tracks", name);
            check_name(&p, errors, name);
            if !seen.contains(name) {
                errors.push(format!("order: include track {name:?} exactly once"));
            }
            for (r, v) in &t.sends {
                let path = child(&format!("{p}.sends"), r);
                if !self.returns.contains_key(r) {
                    errors.push(format!(
                        "{path}: no return named {r:?}; returns are: {}",
                        names(self.returns.keys().map(String::as_str))
                    ));
                }
                value_at(&path, *v, knob("send", "gain_db").expect("send").1, errors);
            }
            if let Some(s) = t.space {
                fixed_knobs(
                    &format!("{p}.space"),
                    "space",
                    &[
                        ("angle_deg", s.angle_deg),
                        ("height_deg", s.height_deg),
                        ("distance_m", s.distance_m),
                        ("orbit", s.orbit),
                        ("doppler", s.doppler),
                    ],
                    errors,
                );
            }
            if let Some(depth) = t.depth
                && !(0.0..=1.0).contains(&depth)
            {
                errors.push(format!("{p}.depth: expected a number in 0..1"));
            }
            if let Some(c) = t.chaos
                && !(0.0..=1.0).contains(&c)
            {
                errors.push(format!("{p}.chaos: expected a number in 0..1"));
            }
            optional_range(
                &format!("{p}.shruti_follow"),
                t.shruti_follow,
                0.0,
                1.0,
                errors,
            );
            if let Some(f) = t.tide_follow
                && !(-1.0..=1.0).contains(&f)
            {
                errors.push(format!("{p}.tide_follow: expected a number in -1..1"));
            }
            if let Some(x) = t.field_x
                && !(0.0..=1.0).contains(&x)
            {
                errors.push(format!("{p}.field_x: expected a number in 0..1"));
            }
            if let Some(y) = t.field_y
                && !(0.0..=1.0).contains(&y)
            {
                errors.push(format!("{p}.field_y: expected a number in 0..1"));
            }
            if !(0.0..=1.0).contains(&t.field_orbit) {
                errors.push(format!("{p}.field_orbit: expected a number in 0..1"));
            }
            fixed_knobs(
                &p,
                "mixer",
                &[("gain_db", t.gain_db), ("pan", t.pan)],
                errors,
            );
            self.check_channel(
                &p,
                &t.fx,
                t.instrument.as_ref(),
                &t.sends,
                &t.automation,
                errors,
            );
            for (i, c) in t.clips.iter().enumerate() {
                self.check_clip(&format!("{p}.clips[{i}]"), c, t.instrument.as_ref(), errors);
            }
        }
        let empty = BTreeMap::new();
        let check_bus = |path: &str, b: &Bus, errors: &mut Vec<String>| {
            fixed_knobs(
                path,
                "mixer",
                &[("gain_db", b.gain_db), ("pan", b.pan)],
                errors,
            );
            if let Some(feel) = &b.room_feel
                && (path != "returns.kamerband"
                    || crate::room_band::RoomFeel::from_slug(feel).is_none())
            {
                errors.push(format!(
                    "{path}.room_feel: use a known room on returns.kamerband"
                ));
            }
            self.check_channel(path, &b.fx, None, &empty, &b.automation, errors);
        };
        for (name, b) in &self.returns {
            let path = child("returns", name);
            check_name(&path, errors, name);
            check_bus(&path, b, errors);
        }
        if self.master.solo {
            errors.push("master.solo: solo applies to tracks and returns; use false".into());
        }
        check_bus("master", &self.master, errors);
    }
}

// Piecewise-linear bounds need checking only at their breakpoints, including
// the left side of a first-point jump or a stepped loop switch.
fn sampler_regions(
    path: &str,
    device: &Device,
    automation: &Automation,
    frame_at: impl Fn(f64) -> u64,
    errors: &mut Vec<String>,
) {
    let fields = ["start", "end", "loop_on", "loop_start", "loop_end"];
    let base = fields.map(|k| {
        device
            .params
            .get(k)
            .and_then(|v| v.value(knob("sampler", k).ok()?.1).ok())
            .unwrap_or_else(|| knob_default("sampler", k))
    });
    let check = |[start, end, on, a, b]: [f64; 5]| {
        if start >= end {
            Some(("end", "start must be below end"))
        } else if on == 1. && !(start <= a && a < b && b <= end) {
            Some((
                "loop_end",
                "looping needs start <= loop_start < loop_end <= end",
            ))
        } else {
            None
        }
    };
    if let Some((field, why)) = check(base) {
        errors.push(format!("{path}.instrument.params.{field}: {why}"));
    }
    let curves = fields.map(|field| {
        automation
            .get(&format!("instrument.{field}"))
            .into_iter()
            .flatten()
            .filter_map(|(beat, v)| Some([*beat, v.value(knob("sampler", field).ok()?.1).ok()?]))
            .collect::<Vec<_>>()
    });
    let mut breaks = Vec::new();
    for (slot, points) in curves.iter().enumerate() {
        for (index, &[beat, _]) in points.iter().enumerate() {
            breaks.push((frame_at(beat), slot, index));
        }
    }
    breaks.sort_unstable();
    breaks.dedup_by_key(|b| b.0);
    for (frame, slot, index) in breaks {
        for f in [frame.saturating_sub(1), frame] {
            let values = std::array::from_fn(|i| {
                let ps = &curves[i];
                let j = ps.partition_point(|p| frame_at(p[0]) <= f);
                if j == 0 {
                    return base[i];
                }
                let [a, v] = ps[j - 1];
                if j == ps.len() || fields[i] == "loop_on" {
                    return v;
                }
                let [b, w] = ps[j];
                // Unsorted and coincident points are diagnosed by the lane checker.
                let (a, b) = (frame_at(a), frame_at(b));
                if b <= a || f < a {
                    return v;
                }
                v + (w - v) * ((f - a) as f64 / (b - a) as f64)
            });
            if let Some((_, why)) = check(values) {
                let beat = curves[slot][index][0];
                errors.push(format!(
                    "{path}.automation.\"instrument.{}\"[{index}][1]: near beat {beat}, {why}",
                    fields[slot]
                ));
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e8_insert_validates_roots_and_automation_through_the_registry() {
        let text = r#"
tempo_bpm = 120
order = ["voice"]
[[tracks.voice.fx]]
name = "world"
kind = "e8"
params = {root = 239, target_root = 112, morph = 0.5}
[tracks.voice.automation]
"fx.world.root" = [[0, 1], [1, 239]]
"fx.world.morph" = [[0, 0], [1, 1]]
"#;
        let project = Project::parse(text).unwrap();
        assert_eq!(
            Project::parse(&project.to_text().unwrap()).unwrap(),
            project
        );
        let bad_root = Project::parse(&text.replace("root = 239", "root = 240")).unwrap_err();
        assert!(bad_root.contains("params.root"));
        let fractional = Project::parse(&text.replace("[1, 239]", "[1, 239.5]")).unwrap_err();
        assert!(fractional.contains("fx.world.root"));
        assert!(Project::parse(&text.replace("target_root = 112", "target_root = 112.5")).is_err());
    }
}

#[cfg(test)]
mod spatial_tests {
    use super::*;
    use crate::{ListenMode, SpacePreset, TrackSpace};

    #[test]
    fn spatial_coordinates_round_trip_and_keep_inactive_automation() {
        let p = Project::parse("listen_mode='speakers'\norder=['air']\n[tracks.air.space]\nheight_deg=68\n[tracks.air.automation]\n'space.angle_deg'=[[0,-180],[1,180]]").unwrap();
        assert_eq!(p.listen_mode, ListenMode::Speakers);
        assert_eq!(
            p.tracks["air"].space.unwrap(),
            TrackSpace {
                height_deg: 68.,
                ..Default::default()
            }
        );
        assert_eq!(Project::parse(&p.to_text().unwrap()).unwrap(), p);
        for preset in SpacePreset::ALL {
            let mut placed = p.clone();
            placed.tracks.get_mut("air").unwrap().space = Some(preset.space());
            assert!(placed.validate().is_ok());
        }
        let mut off = p;
        off.tracks.get_mut("air").unwrap().space = None;
        off.listen_mode = ListenMode::Koptelefoon;
        let text = off.to_text().unwrap();
        assert!(!text.contains("[tracks.air.space]"));
        assert!(!text.contains("listen_mode"));
        assert_eq!(Project::parse(&text).unwrap(), off);
    }

    #[test]
    fn spatial_validation_names_each_bad_coordinate_or_bus_lane() {
        let errors = Project::parse("listen_mode='mono'\norder=['air']\n[tracks.air.space]\nangle_deg=181\nheight_deg=-61\ndistance_m=0.1\norbit=1.1\ndoppler=nan\n[master.automation]\n'space.orbit'=[[0,0.5]]").unwrap_err();
        for path in [
            "listen_mode",
            "tracks.air.space.angle_deg",
            "tracks.air.space.height_deg",
            "tracks.air.space.distance_m",
            "tracks.air.space.orbit",
            "tracks.air.space.doppler",
            "space.orbit",
        ] {
            assert!(errors.contains(path), "missing {path} in {errors}");
        }
        let error =
            Project::parse("order=['air']\n[tracks.air.automation]\n'space.distance_m'=[[0,16]]")
                .unwrap_err();
        assert!(error.contains("space.distance_m") && error.contains("12"));
    }
}
