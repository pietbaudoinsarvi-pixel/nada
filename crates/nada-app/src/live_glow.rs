//! Short-lived, UI-thread-only highlights for changes between two Studio documents.
use crate::model::Channel;
use eframe::egui::Context;
use nada_core::{
    Project,
    devices::spec,
    project::{Clip, Device, Pad, Track, WarpLink, parse_tuned_notes},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GlowTarget {
    Track(String),
    Clip(String, usize),
    Knob {
        channel: String,
        path: String,
        param: String,
    },
    Device {
        channel: String,
        path: String,
    },
    Mixer {
        track: String,
        control: MixerControl,
    },
    Field(String),
    Transport(TransportControl),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MixerControl {
    Gain,
    Pan,
    Mute,
    Solo,
    Send(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TransportControl {
    Tempo,
    Tuning,
    Light,
    Key,
}

pub(crate) fn channel_key(channel: &Channel) -> Cow<'_, str> {
    match channel {
        Channel::Track(name) if name == "master" => Cow::Borrowed("tracks.master"),
        Channel::Track(name) => Cow::Borrowed(name),
        Channel::Return(name) => Cow::Owned(format!("returns.{name}")),
        Channel::Master => Cow::Borrowed("master"),
    }
}

fn different(a: f64, b: f64) -> bool {
    (a - b).abs() > 1e-4
}

// Structured records such as space, pad settings and automation contain a mix
// of numbers and discrete values. Most stay exactly equal between tool calls.
fn record_changed<T: PartialEq + Serialize>(a: &T, b: &T) -> bool {
    fn differs(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => {
                different(x.as_f64().unwrap(), y.as_f64().unwrap())
            }
            (Value::Array(x), Value::Array(y)) => {
                x.len() != y.len() || x.iter().zip(y).any(|(x, y)| differs(x, y))
            }
            (Value::Object(x), Value::Object(y)) => {
                x.len() != y.len()
                    || x.iter()
                        .any(|(k, x)| y.get(k).is_none_or(|y| differs(x, y)))
            }
            _ => a != b,
        }
    }
    a != b
        && match (serde_json::to_value(a), serde_json::to_value(b)) {
            (Ok(a), Ok(b)) => differs(&a, &b),
            _ => true,
        }
}

fn keys<'a, T>(a: &'a BTreeMap<String, T>, b: &'a BTreeMap<String, T>) -> BTreeSet<&'a String> {
    a.keys().chain(b.keys()).collect()
}

fn clip_changed(a: &Clip, b: &Clip) -> bool {
    if let (Clip::Notes(x), Clip::Notes(y)) = (a, b) {
        different(x.start_beats, y.start_beats)
            || different(x.length_beats, y.length_beats)
            || record_changed(&x.loop_beats, &y.loop_beats)
            || (x.notes != y.notes
                && match (parse_tuned_notes(&x.notes), parse_tuned_notes(&y.notes)) {
                    (Ok(x), Ok(y)) => {
                        x.len() != y.len()
                            || x.iter().zip(y).any(|(a, b)| {
                                a.pitch != b.pitch
                                    || different(a.start_beats, b.start_beats)
                                    || different(a.length_beats, b.length_beats)
                                    || different(a.velocity, b.velocity)
                                    || different(a.cents.into(), b.cents.into())
                                    || record_changed(&a.ornament, &b.ornament)
                            })
                    }
                    _ => true,
                })
    } else {
        record_changed(a, b)
    }
}

fn knob(channel: &str, path: &str, param: &str) -> GlowTarget {
    GlowTarget::Knob {
        channel: channel.into(),
        path: path.into(),
        param: param.into(),
    }
}

fn device_changes(
    out: &mut Vec<GlowTarget>,
    channel: &str,
    path: &str,
    a: Option<&Device>,
    b: Option<&Device>,
) {
    if a == b {
        return;
    }
    let Some(b) = b else {
        out.push(GlowTarget::Device {
            channel: channel.into(),
            path: path.into(),
        });
        return;
    };
    let start = out.len();
    let same_kind = a.filter(|a| a.kind == b.kind && a.name == b.name);
    if let Some(spec) = spec(&b.kind) {
        for p in spec.params {
            let value = |d: &Device| {
                d.params
                    .get(p.name)
                    .and_then(|v| v.value(p).ok())
                    .unwrap_or(p.default)
            };
            if different(same_kind.map_or(p.default, value), value(b)) {
                out.push(knob(channel, path, p.name));
            }
        }
    }
    for (field, changed) in [
        (
            "sidechain",
            spec(&b.kind).is_some_and(|s| s.supports_sidechain())
                && same_kind.and_then(|a| a.sidechain.as_ref()) != b.sidechain.as_ref(),
        ),
        (
            "sound",
            same_kind.and_then(|a| a.sound.as_ref()) != b.sound.as_ref(),
        ),
        (
            "bypass",
            path.starts_with("fx.") && same_kind.is_some_and(|a| a.bypass) != b.bypass,
        ),
    ] {
        if changed {
            out.push(knob(channel, path, field));
        }
    }
    if b.kind == "chimera" {
        for (i, default) in nada_core::devices::chimera::DEFAULT_CORNERS
            .into_iter()
            .enumerate()
        {
            let current = b.corners.get(i).map_or(default.key(), String::as_str);
            if same_kind
                .and_then(|a| a.corners.get(i))
                .map_or(default.key(), String::as_str)
                != current
            {
                out.push(knob(channel, path, &format!("corners.{i}")));
            }
        }
    }
    if b.kind == "neural_amp" {
        let defaults = nada_core::devices::neural_amp::builtin_rig_keys();
        for (i, (field, old, new)) in [
            (
                "model_a",
                same_kind.and_then(|d| d.model_a.as_deref()),
                b.model_a.as_deref(),
            ),
            (
                "model_b",
                same_kind.and_then(|d| d.model_b.as_deref()),
                b.model_b.as_deref(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if old.unwrap_or(defaults[i]) != new.unwrap_or(defaults[i]) {
                out.push(knob(channel, path, field));
            }
        }
    }
    let empty = BTreeMap::new();
    let old_pads = same_kind.map_or(&empty, |d| &d.pads);
    for key in keys(old_pads, &b.pads) {
        let old = old_pads.get(key);
        let pad = b.pads.get(key);
        if !record_changed(&old, &pad) {
            continue;
        }
        let path = format!("{path}.pads.{key}");
        out.push(GlowTarget::Device {
            channel: channel.into(),
            path: path.clone(),
        });
        let Some(pad) = pad else {
            continue;
        };
        if old.map_or("", |p| p.sound.as_str()) != pad.sound {
            out.push(knob(channel, &path, "sound"));
        }
        let controls = |p: &Pad| {
            [
                ("gain_db", p.gain_db),
                ("pan", p.pan),
                ("pitch_semitones", p.pitch_semitones),
                ("decay_ms", p.decay_ms),
                ("choke_group", f64::from(p.choke_group)),
            ]
        };
        let prior = old.map_or_else(|| controls(&Pad::default()), controls);
        for (i, (field, value)) in controls(pad).into_iter().enumerate() {
            if different(prior[i].1, value) {
                out.push(knob(channel, &path, field));
            }
        }
    }
    if out.len() != start || same_kind.is_none() {
        out.push(GlowTarget::Device {
            channel: channel.into(),
            path: path.into(),
        });
    }
}

fn channel_changes(
    out: &mut Vec<GlowTarget>,
    ch: &Channel,
    before: &Project,
    after: &Project,
    existed: bool,
) {
    let name = channel_key(ch);
    let mix = |control| GlowTarget::Mixer {
        track: name.to_string(),
        control,
    };
    let (gain, pan, mute, solo) = ch.mixer(after);
    let old = if existed {
        ch.mixer(before)
    } else {
        let defaults = Track::default();
        (defaults.gain_db, defaults.pan, defaults.mute, defaults.solo)
    };
    for (control, changed) in [
        (MixerControl::Gain, different(old.0, gain)),
        (MixerControl::Pan, different(old.1, pan)),
        (MixerControl::Mute, mute != old.2),
        (MixerControl::Solo, solo != old.3),
    ] {
        if changed {
            out.push(mix(control));
        }
    }
    let old_fx = ch.fx(before);
    let fx = ch.fx(after);
    if old_fx != fx {
        // An insert keeps its knobs when another effect is added ahead of it.
        // Follow its chain name, then address its destination slot for painting.
        let named: BTreeMap<_, _> = old_fx
            .iter()
            .enumerate()
            .filter_map(|(i, d)| Some((d.name.as_deref()?, (i, d))))
            .collect();
        for (i, d) in fx.iter().enumerate() {
            let old = match d.name.as_deref() {
                Some(key) => named.get(key).copied(),
                None => old_fx
                    .get(i)
                    .filter(|old| old.name.is_none())
                    .map(|old| (i, old)),
            };
            let path = format!("fx.{i}");
            if old.is_some_and(|(slot, _)| slot != i) {
                out.push(GlowTarget::Device {
                    channel: name.to_string(),
                    path: path.clone(),
                });
            }
            device_changes(out, &name, &path, old.map(|(_, d)| d), Some(d));
        }
        for i in fx.len()..old_fx.len() {
            out.push(GlowTarget::Device {
                channel: name.to_string(),
                path: format!("fx.{i}"),
            });
        }
    }
    let empty = BTreeMap::new();
    let a = if existed {
        ch.automation(before)
    } else {
        &empty
    };
    let b = ch.automation(after);
    if a == b {
        return;
    }
    for path in keys(a, b) {
        if !record_changed(&a.get(path), &b.get(path)) {
            continue;
        }
        let parts: Vec<_> = path.split('.').collect();
        let target = match parts.as_slice() {
            ["gain_db"] => mix(MixerControl::Gain),
            ["pan"] => mix(MixerControl::Pan),
            ["mute"] => mix(MixerControl::Mute),
            ["solo"] => mix(MixerControl::Solo),
            ["sends", send, "gain_db"] => mix(MixerControl::Send((*send).into())),
            ["instrument", param] => knob(&name, "instrument", param),
            ["instrument", "pads", key, param] => {
                knob(&name, &format!("instrument.pads.{key}"), param)
            }
            ["fx", id, param] => {
                let Some(i) = fx.iter().position(|d| d.name.as_deref() == Some(id)) else {
                    continue;
                };
                knob(&name, &format!("fx.{i}"), param)
            }
            ["space", _] => GlowTarget::Field(ch.name().into()),
            _ => continue,
        };
        out.push(target);
    }
}

fn field_changed(a: &Track, b: &Track) -> bool {
    different(a.field_orbit, b.field_orbit)
        || record_changed(&a.space, &b.space)
        || record_changed(
            &[a.field_x, a.field_y, a.depth, a.chaos, a.tide_follow],
            &[b.field_x, b.field_y, b.depth, b.chaos, b.tide_follow],
        )
}

fn links_by_pair(links: &[WarpLink]) -> BTreeMap<(&str, &str), Vec<&WarpLink>> {
    let mut result = BTreeMap::<_, Vec<_>>::new();
    for link in links {
        result
            .entry((link.from.as_str(), link.to.as_str()))
            .or_default()
            .push(link);
    }
    result
}

/// Compare the two displayed documents, identifying controls by project channel and device slot.
pub fn diff_projects(before: &Project, after: &Project) -> Vec<GlowTarget> {
    let mut out = Vec::new();
    for (control, changed) in [
        (
            TransportControl::Tempo,
            different(before.tempo_bpm, after.tempo_bpm),
        ),
        (TransportControl::Tuning, before.tuning != after.tuning),
        (
            TransportControl::Light,
            different(before.light, after.light),
        ),
        (TransportControl::Key, before.key != after.key),
    ] {
        if changed {
            out.push(GlowTarget::Transport(control));
        }
    }
    let positions: BTreeMap<_, _> = before
        .order
        .iter()
        .enumerate()
        .map(|(i, k)| (k, i))
        .collect();
    for (index, name) in after.order.iter().enumerate() {
        let Some(track) = after.tracks.get(name) else {
            continue;
        };
        let ch = Channel::Track(name.clone());
        let old = before.tracks.get(name);
        let start = out.len();
        channel_changes(&mut out, &ch, before, after, old.is_some());
        device_changes(
            &mut out,
            &channel_key(&ch),
            "instrument",
            old.and_then(|t| t.instrument.as_ref()),
            track.instrument.as_ref(),
        );
        let empty = BTreeMap::new();
        let old_sends = old.map_or(&empty, |t| &t.sends);
        for key in keys(old_sends, &track.sends) {
            if record_changed(&old_sends.get(key), &track.sends.get(key)) {
                out.push(GlowTarget::Mixer {
                    track: channel_key(&ch).into_owned(),
                    control: MixerControl::Send(key.clone()),
                });
            }
        }
        let old_clips = old.map_or(&[][..], |t| &t.clips);
        for i in 0..track.clips.len().max(old_clips.len()) {
            if match (old_clips.get(i), track.clips.get(i)) {
                (Some(a), Some(b)) => clip_changed(a, b),
                _ => true,
            } {
                out.push(GlowTarget::Clip(name.clone(), i));
            }
        }
        let old_index = positions.get(name).copied();
        let base = after.track_field_base(index, track);
        if old.zip(old_index).is_none_or(|(t, i)| {
            let old_base = before.track_field_base(i, t);
            field_changed(t, track)
                || different(base.0, old_base.0)
                || different(base.1, old_base.1)
        }) || different(before.field_gravity, after.field_gravity)
        {
            out.push(GlowTarget::Field(name.clone()));
        }
        if out.len() != start
            || old_index != Some(index)
            || old.is_none_or(|t| {
                t.roll_accent != track.roll_accent
                    || record_changed(&t.shruti_follow, &track.shruti_follow)
            })
        {
            out.push(GlowTarget::Track(name.clone()));
        }
    }
    for name in before
        .tracks
        .keys()
        .filter(|n| !after.tracks.contains_key(*n))
    {
        out.push(GlowTarget::Track(name.clone()));
    }
    for name in after.returns.keys() {
        channel_changes(
            &mut out,
            &Channel::Return(name.clone()),
            before,
            after,
            before.returns.contains_key(name),
        );
    }
    channel_changes(&mut out, &Channel::Master, before, after, true);
    if before.links != after.links {
        let old = links_by_pair(&before.links);
        let new = links_by_pair(&after.links);
        for pair in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
            let a = old.get(pair).map_or(&[][..], Vec::as_slice);
            let b = new.get(pair).map_or(&[][..], Vec::as_slice);
            if a.len() != b.len()
                || a.iter().zip(b).any(|(x, y)| {
                    different(x.sound_warp, y.sound_warp)
                        || different(x.cadence_warp, y.cadence_warp)
                        || x.bidirectional != y.bidirectional
                })
            {
                for name in [pair.0, pair.1] {
                    out.push(GlowTarget::Field(name.into()));
                    out.push(GlowTarget::Track(name.into()));
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

#[derive(Default)]
pub struct LiveGlow {
    lit: HashMap<GlowTarget, Instant>,
}

impl LiveGlow {
    pub fn ignite(&mut self, targets: impl IntoIterator<Item = GlowTarget>) {
        self.ignite_at(targets, Instant::now());
    }

    pub fn ignite_at(&mut self, targets: impl IntoIterator<Item = GlowTarget>, now: Instant) {
        self.lit.extend(targets.into_iter().map(|t| (t, now)));
    }

    pub fn clear(&mut self) {
        self.lit.clear()
    }

    pub fn is_empty(&self) -> bool {
        self.lit.is_empty()
    }

    pub fn strength(&self, target: &GlowTarget, reduced_motion: bool) -> f32 {
        self.strength_at(target, reduced_motion, Instant::now())
    }

    pub fn strength_at(&self, target: &GlowTarget, reduced_motion: bool, now: Instant) -> f32 {
        let Some(start) = self.lit.get(target) else {
            return 0.;
        };
        let age = now.saturating_duration_since(*start);
        if reduced_motion {
            return if age < Self::lifetime(true) { 0.72 } else { 0. };
        }
        let t = age.as_secs_f32();
        let smooth = |v: f32| v * v * (3. - 2. * v);
        if t < 0.12 {
            smooth(t / 0.12)
        } else {
            1. - smooth(((t - 0.12) / 1.88).clamp(0., 1.))
        }
    }

    fn lifetime(reduced_motion: bool) -> Duration {
        Duration::from_millis(if reduced_motion { 1600 } else { 2000 })
    }

    pub fn frame(&mut self, ctx: &Context, reduced_motion: bool) {
        let now = Instant::now();
        let lifetime = Self::lifetime(reduced_motion);
        self.lit
            .retain(|_, t| now.saturating_duration_since(*t) < lifetime);
        if let Some(start) = self.lit.values().min() {
            let until_expiry = lifetime.saturating_sub(now.saturating_duration_since(*start));
            ctx.request_repaint_after(if reduced_motion {
                until_expiry
            } else {
                Duration::from_millis(24).min(until_expiry)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::project::{NoteClip, Setting};

    const BASS: &str = r#"
order = ["bas"]
[tracks.bas]
field_x = 0.3
[tracks.bas.instrument]
kind = "sub808"
[[tracks.bas.fx]]
kind = "delay"
name = "echo"
[tracks.bas.sends]
zaal = -18
[returns.zaal]
[[master.fx]]
kind = "saturation"
name = "warmte"
"#;

    #[test]
    fn musical_edits_identify_the_exact_controls_including_new_layers() {
        let before = Project::parse(BASS).unwrap();
        let mut after = before.clone();
        after.tempo_bpm = 124.;
        after.tuning = Some("22_shruti".into());
        after.light = 0.24;
        after.key = "D minor".into();
        let t = after.tracks.get_mut("bas").unwrap();
        let params = &mut t.instrument.as_mut().unwrap().params;
        params.insert("glide_ms".into(), Setting::Number(120.));
        params.insert("grit".into(), Setting::Number(0.52));
        t.fx[0].params.insert("mix".into(), Setting::Number(0.38));
        t.gain_db = -4.;
        t.pan = -0.22;
        t.solo = true;
        t.mute = true;
        t.sends.insert("zaal".into(), -14.);
        t.field_x = Some(0.68);
        t.clips.push(Clip::Notes(NoteClip {
            notes: "0 D2 1 0.8".into(),
            ..Default::default()
        }));
        after.master.fx[0]
            .params
            .insert("drive_db".into(), Setting::Number(8.));
        after.order.push("slag".into());
        after.tracks.insert(
            "slag".into(),
            Track {
                instrument: Some(Device {
                    kind: "kit".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let targets = diff_projects(&before, &after);
        let mut expected = vec![
            GlowTarget::Track("bas".into()),
            GlowTarget::Track("slag".into()),
            GlowTarget::Clip("bas".into(), 0),
            GlowTarget::Field("bas".into()),
            GlowTarget::Field("slag".into()),
            knob("bas", "instrument", "glide_ms"),
            knob("bas", "instrument", "grit"),
            knob("bas", "fx.0", "mix"),
            knob("master", "fx.0", "drive_db"),
            GlowTarget::Device {
                channel: "slag".into(),
                path: "instrument".into(),
            },
        ];
        expected.extend(
            [
                TransportControl::Tempo,
                TransportControl::Key,
                TransportControl::Light,
                TransportControl::Tuning,
            ]
            .map(GlowTarget::Transport),
        );
        expected.extend(
            [
                MixerControl::Gain,
                MixerControl::Pan,
                MixerControl::Mute,
                MixerControl::Solo,
                MixerControl::Send("zaal".into()),
            ]
            .map(|control| GlowTarget::Mixer {
                track: "bas".into(),
                control,
            }),
        );
        for target in expected {
            assert!(targets.contains(&target), "missing {target:?}");
        }
        assert!(!targets.contains(&knob("slag", "instrument", "style")));
        for control in [MixerControl::Mute, MixerControl::Solo] {
            assert!(!targets.contains(&GlowTarget::Mixer {
                track: "slag".into(),
                control
            }));
        }
        assert!(!targets.contains(&knob("bas", "instrument", "punch")));
        assert!(!targets.contains(&knob("bas", "fx.0", "feedback")));
        assert!(targets.is_sorted() && targets.windows(2).all(|p| p[0] != p[1]));
        assert_eq!(targets, diff_projects(&before, &after));
    }

    #[test]
    fn unmute_and_unsolo_light_their_mixer_switches() {
        let after = Project::parse(BASS).unwrap();
        let mut before = after.clone();
        let bass = before.tracks.get_mut("bas").unwrap();
        bass.solo = true;
        bass.mute = true;
        let targets = diff_projects(&before, &after);
        for control in [MixerControl::Mute, MixerControl::Solo] {
            assert!(targets.contains(&GlowTarget::Mixer {
                track: "bas".into(),
                control
            }));
        }
    }

    #[test]
    fn changes_ignore_float_noise_and_explicit_device_defaults() {
        let mut before = Project::parse(BASS).unwrap();
        let t = before.tracks.get_mut("bas").unwrap();
        t.clips.push(Clip::Notes(NoteClip {
            notes: "0 D2 1 0.8".into(),
            ..Default::default()
        }));
        let mut after = before.clone();
        let t = after.tracks.get_mut("bas").unwrap();
        t.instrument
            .as_mut()
            .unwrap()
            .params
            .insert("glide_ms".into(), Setting::Number(85.00001));
        t.fx[0].params.insert("sync".into(), Setting::Switch(true));
        t.field_x = Some(0.30001);
        t.pan += 0.00001;
        t.sends.insert("zaal".into(), -18.00001);
        let Clip::Notes(c) = &mut t.clips[0] else {
            unreachable!()
        };
        c.notes = "0.00001 D2 1 0.80001".into();
        c.length_beats += 0.00001;
        after.tempo_bpm += 0.00001;
        assert_eq!(diff_projects(&before, &after), vec![]);
        let Clip::Notes(c) = &mut after.tracks.get_mut("bas").unwrap().clips[0] else {
            unreachable!()
        };
        c.notes = "0 A2 1 0.8".into();
        assert_eq!(
            diff_projects(&before, &after),
            vec![
                GlowTarget::Track("bas".into()),
                GlowTarget::Clip("bas".into(), 0)
            ]
        );
    }

    #[test]
    fn field_links_light_their_two_ends_and_master_names_do_not_collide() {
        let mut before = Project::parse(BASS).unwrap();
        for name in ["master", "stem"] {
            before.order.push(name.into());
            before.tracks.insert(name.into(), Track::default());
        }
        before.returns.insert("master".into(), Default::default());
        let mut after = before.clone();
        after.links.push(WarpLink {
            from: "bas".into(),
            to: "stem".into(),
            ..Default::default()
        });
        after.tracks.get_mut("master").unwrap().mute = true;
        after.returns.get_mut("master").unwrap().pan = 0.5;
        let targets = diff_projects(&before, &after);
        assert!(targets.contains(&GlowTarget::Field("bas".into())));
        assert!(targets.contains(&GlowTarget::Field("stem".into())));
        assert!(!targets.contains(&GlowTarget::Field("master".into())));
        assert!(targets.contains(&GlowTarget::Mixer {
            track: "tracks.master".into(),
            control: MixerControl::Mute
        }));
        assert!(targets.contains(&GlowTarget::Mixer {
            track: "returns.master".into(),
            control: MixerControl::Pan
        }));
        assert!(!targets.contains(&GlowTarget::Mixer {
            track: "master".into(),
            control: MixerControl::Mute
        }));
        let mut next = after.clone();
        next.links[0].sound_warp += 0.00001;
        assert!(diff_projects(&after, &next).is_empty());
        next.links[0].bidirectional = true;
        assert!(diff_projects(&after, &next).contains(&GlowTarget::Field("stem".into())));
    }

    #[test]
    fn device_selectors_and_automation_resolve_to_their_surface_slots() {
        let before = Project::parse(
            r#"
order = ["stem"]
[tracks.stem.instrument]
kind = "chimera"
[[tracks.stem.fx]]
name = "dub"
kind = "delay"
"#,
        )
        .unwrap();
        let mut after = before.clone();
        let stem = after.tracks.get_mut("stem").unwrap();
        let mut corners = nada_core::devices::chimera::DEFAULT_CORNERS.map(|c| c.key().to_owned());
        corners.swap(0, 1);
        stem.instrument.as_mut().unwrap().corners = corners.to_vec();
        stem.fx[0].bypass = true;
        stem.automation
            .insert("fx.dub.time_beats".into(), vec![(0., Setting::Number(0.5))]);
        let targets = diff_projects(&before, &after);
        for (path, param) in [
            ("instrument", "corners.0"),
            ("instrument", "corners.1"),
            ("fx.0", "bypass"),
            ("fx.0", "time_beats"),
        ] {
            assert!(targets.contains(&knob("stem", path, param)));
        }
        assert!(!targets.contains(&knob("stem", "instrument", "corners.2")));
        assert!(!targets.contains(&knob("stem", "fx.0", "mix")));

        let mut reordered = after.clone();
        let chain = &mut reordered.tracks.get_mut("stem").unwrap().fx;
        chain.insert(
            0,
            Device {
                kind: "saturation".into(),
                name: Some("warmte".into()),
                ..Default::default()
            },
        );
        let targets = diff_projects(&after, &reordered);
        assert!(!targets.contains(&knob("stem", "fx.0", "drive_db")));
        assert!(targets.contains(&GlowTarget::Device {
            channel: "stem".into(),
            path: "fx.0".into()
        }));
        assert!(targets.contains(&GlowTarget::Device {
            channel: "stem".into(),
            path: "fx.1".into()
        }));
        assert!(!targets.contains(&knob("stem", "fx.1", "feedback")));
    }

    #[test]
    fn glow_rises_then_fades_to_idle_and_reduced_motion_holds_steady_until_expiry() {
        let target = GlowTarget::Track("bas".into());
        let mut glow = LiveGlow::default();
        let start = Instant::now() - Duration::from_secs(3);
        glow.ignite_at([target.clone()], start);
        let strength =
            |ms, reduced| glow.strength_at(&target, reduced, start + Duration::from_millis(ms));
        assert_eq!(strength(0, false), 0.);
        assert!((strength(60, false) - 0.5).abs() < 1e-4);
        assert_eq!(strength(120, false), 1.);
        assert!((strength(1060, false) - 0.5).abs() < 1e-4);
        assert_eq!(strength(2000, false), 0.);
        assert_eq!(strength(0, true), strength(1599, true));
        assert!(strength(1599, true) > 0.);
        assert_eq!(strength(1600, true), 0.);
        glow.frame(&Context::default(), false);
        assert!(glow.is_empty());
    }
}
