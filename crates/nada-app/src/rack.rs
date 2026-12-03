use super::*;
use crate::display_nl::{human_label, knob_help_nl, knob_label_nl};
use crate::live_glow::{GlowTarget, MixerControl, channel_key};
use crate::model::{device, pitch_name, unique};

mod cards;
use eframe::egui::{
    Align, Align2, ComboBox, CursorIcon, FontId, Frame, Id, Layout, Pos2, Rect, Response,
    ScrollArea, Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2,
};
use nada_core::{
    SAMPLE_RATE,
    devices::{Control, EqResponse, Param, Scale, spec, specs},
    project::{Device, Pad, Setting, parse_notes},
};

pub(super) struct RackComparison {
    original_text: String,
    proposed_text: String,
    original: Project,
    proposed: Project,
}

fn matching_device<'a>(
    project: &'a Project,
    channel: &Channel,
    slot: Option<usize>,
    source: &Device,
) -> Option<&'a Device> {
    match slot {
        None => channel
            .track(project)?
            .instrument
            .as_ref()
            .filter(|d| d.kind == source.kind),
        Some(i) => {
            let effects = channel.fx(project);
            if source.name.is_some() {
                effects
                    .iter()
                    .find(|d| d.kind == source.kind && d.name == source.name)
            } else {
                effects
                    .get(i)
                    .filter(|d| d.kind == source.kind && d.name.is_none())
            }
        }
    }
}

pub struct KnobDrag {
    id: Id,
    unit: f64,
    last_delta_y: f32,
    value: f64,
    original: f64,
}

pub(super) struct RackDrag {
    id: Id,
    pointer: Pos2,
    delta: Vec2,
    previewed: Vec2,
}

const EQ_BANDS: [(&str, &str, &str); 4] = [
    ("Low", "low_shelf_hz", "low_db"),
    ("Mid A", "mid_hz", "mid_db"),
    ("Mid B", "bell2_hz", "bell2_db"),
    ("High", "high_shelf_hz", "high_db"),
];

const SAMPLE_MARKERS: [(&str, &str); 4] = [
    ("Start", "start"),
    ("End", "end"),
    ("Loop start", "loop_start"),
    ("Loop end", "loop_end"),
];

#[derive(Clone, Copy)]
enum Slot<'a> {
    Instrument,
    Effect(usize),
    Pad(&'a str),
    Send(&'a str),
}

#[derive(Clone, Copy)]
struct Knob<'a> {
    channel: &'a Channel,
    slot: Slot<'a>,
    path: &'a str,
    param: &'static Param,
    kind: &'a str,
}

impl Knob<'_> {
    fn glow_target(self) -> GlowTarget {
        let channel = channel_key(self.channel).into_owned();
        let path = match self.slot {
            Slot::Instrument => "instrument".into(),
            Slot::Effect(i) => format!("fx.{i}"),
            Slot::Pad(key) => format!("instrument.pads.{key}"),
            Slot::Send(name) => {
                return GlowTarget::Mixer {
                    track: channel,
                    control: MixerControl::Send(name.into()),
                };
            }
        };
        GlowTarget::Knob {
            channel,
            path,
            param: self.param.name.into(),
        }
    }

    fn write(self, project: &mut Project, value: f64) {
        match self.slot {
            Slot::Instrument => {
                if let Some(d) = self
                    .channel
                    .track_mut(project)
                    .and_then(|t| t.instrument.as_mut())
                {
                    d.params
                        .insert(self.param.name.into(), setting(self.param, value));
                }
            }
            Slot::Effect(i) => {
                self.channel.fx_mut(project)[i]
                    .params
                    .insert(self.param.name.into(), setting(self.param, value));
            }
            Slot::Pad(key) => {
                if let Some(pad) = self
                    .channel
                    .track_mut(project)
                    .and_then(|t| t.instrument.as_mut())
                    .and_then(|d| d.pads.get_mut(key))
                {
                    match self.param.name {
                        "gain_db" => pad.gain_db = value,
                        "pan" => pad.pan = value,
                        "pitch_semitones" => pad.pitch_semitones = value,
                        "decay_ms" => pad.decay_ms = value,
                        "choke_group" => pad.choke_group = value as u8,
                        _ => (),
                    }
                }
            }
            Slot::Send(name) => {
                if let Some(track) = self.channel.track_mut(project) {
                    track.sends.insert(name.into(), value);
                }
            }
        }
    }
}

fn log_min(param: &Param) -> f64 {
    if param.min > 0. { 0. } else { 1. }
}

pub fn unit(param: &Param, value: f64) -> f64 {
    if param.scale == Scale::Logarithmic {
        let shift = log_min(param);
        let min = (param.min + shift).ln();
        (((value + shift).ln() - min) / ((param.max + shift).ln() - min)).clamp(0., 1.)
    } else {
        ((value - param.min) / (param.max - param.min)).clamp(0., 1.)
    }
}
pub fn value_at(param: &Param, fraction: f64) -> f64 {
    if fraction <= 0. {
        return param.min;
    }
    if fraction >= 1. {
        return param.max;
    }
    let value = if param.scale == Scale::Logarithmic {
        let shift = log_min(param);
        let min = (param.min + shift).ln();
        (min + fraction * ((param.max + shift).ln() - min)).exp() - shift
    } else {
        param.min + fraction * (param.max - param.min)
    };
    if param.is_discrete() {
        value.round().clamp(param.min, param.max)
    } else {
        // A visible number represents the value we write.
        let precision = if value.abs() >= 100. {
            1.
        } else if value.abs() >= 1. {
            100.
        } else {
            1000.
        };
        ((value * precision).round() / precision).clamp(param.min, param.max)
    }
}

pub fn setting(param: &Param, value: f64) -> Setting {
    match param.control {
        Control::Switch => Setting::Switch(value != 0.),
        Control::Choice(choices) => {
            Setting::Choice((*choices.get(value as usize).unwrap_or(&choices[0])).into())
        }
        _ => Setting::Number(value),
    }
}

/// The soulful primary parameters shown at rest on devices with many technical controls.
/// Compact devices return `None` and always display all of their controls directly.
fn primary_params(device: &Device) -> Option<&'static [&'static str]> {
    match device.kind.as_str() {
        "sampler" => Some(&[
            "cutoff_hz",
            "attack_ms",
            "release_ms",
            "tune_semitones",
            "loop_on",
            "reverse",
        ]),
        "synth" => Some(&[
            "wave_a",
            "wave_b",
            "osc_mix",
            "cutoff_hz",
            "resonance",
            "attack_ms",
            "release_ms",
        ]),
        "texture" => Some(&[
            "position",
            "density_hz",
            "grain_ms",
            "pitch_semitones",
            "randomness",
            "freeze",
        ]),
        "kielwater" => Some(&["waterline", "slosh_hz", "beat_scale", "release_ms"]),
        "kantelglas" => Some(&["tilt_deg", "double_edge", "pickup", "release_ms"]),
        "mondzijde" => Some(&["mouth", "bow_point", "lips_ms", "breath"]),
        "na_je_hand" => Some(&["transfer_s", "lift_ms", "release_ms", "silk"]),
        "scanned" => Some(&["tension", "damping", "excite", "gravity"]),
        "chimera" => Some(&[
            "body_warp",
            "formant_shift",
            "orbit_depth",
            "faces",
            "attack_graft",
            "breath",
        ]),
        "kala" => Some(&["law", "matter", "tegenstem", "cohesion", "tension", "body"]),
        "guitar" => Some(&["style", "voicing", "strum_ms", "grit", "twang", "ring"]),
        "bansuri" => Some(&[
            "style",
            "breath",
            "chiff",
            "meend_ms",
            "vibrato_depth",
            "overblow",
        ]),
        "tanpura" => Some(&[
            "tuning", "jawari", "jiva_gap", "cycle_s", "sympathy", "breath",
        ]),
        "kit" if param_value(device, "style") < 6. => Some(&[
            "style",
            "punch",
            "tone",
            "snare_wire",
            "room",
            "neural_morph",
        ]),
        "kit" => Some(&["style", "punch", "tone", "snare_wire", "gain_db", "clip"]),
        "neural_amp" => Some(&["input_db", "morph", "feedback", "sag", "mutate", "cabinet"]),
        "eq" => Some(&[
            "low_db",
            "mid_db",
            "bell2_db",
            "high_db",
            "low_cut_hz",
            "high_cut_hz",
        ]),
        "compressor" => Some(&[
            "threshold_db",
            "ratio",
            "attack_ms",
            "release_ms",
            "makeup_db",
            "mix",
        ]),
        "bridge" => Some(&["contact", "felt_release", "wear", "saturate_2to1", "mix"]),
        "e8" => Some(&["root", "morph", "drift", "turing", "chimera", "mix"]),
        "delay" => {
            if param_value(device, "sync") != 0. {
                Some(&[
                    "time_beats",
                    "feedback",
                    "mix",
                    "sync",
                    "ping_pong",
                    "freeze",
                ])
            } else {
                Some(&["time_ms", "feedback", "mix", "sync", "ping_pong", "freeze"])
            }
        }
        "reverb" => Some(&["size", "decay_s", "damping", "shimmer", "freeze", "mix"]),
        _ => None,
    }
}

fn deep_key(channel: &Channel, path: &str) -> String {
    format!("{channel:?}:{path}")
}

const KALA_LAW_EXTRA_WIDTH: f32 = 12.;
const KIT_STYLE_EXTRA_WIDTH: f32 = 36.;

fn card_columns(device: &Device, deep: bool) -> (usize, f32) {
    match device.kind.as_str() {
        "drums" => (1, 488.),
        "scanned" | "prism" | "kielwater" | "kantelglas" | "mondzijde" | "na_je_hand" => (4, 296.),
        "kala" => (6, 444. + KALA_LAW_EXTRA_WIDTH),
        "kit" => (5, 370. + KIT_STYLE_EXTRA_WIDTH),
        "chimera" | "bansuri" | "tanpura" | "sampler" | "texture" | "eq" | "compressor"
        | "neural_amp" => (6, 444.),
        "synth" => {
            if deep {
                (6, 444.)
            } else {
                (4, 296.)
            }
        }
        "delay" => (3, 256.),
        "reverb" => {
            if deep {
                (4, 296.)
            } else {
                (3, 256.)
            }
        }
        "limiter" => (3, 260.),
        kind => {
            let count = spec(kind).map_or(0, |s| s.params.len());
            let cols = count.clamp(3, 5);
            (cols, (cols as f32 * 74.).max(248.))
        }
    }
}

/// Quiet disclosure pill with a vector chevron (Lato has no triangle glyphs).
fn deep_pill(ui: &mut Ui, open: bool, deep_automated: bool) -> Response {
    let text = if open { "   Minder" } else { "   Meer" };
    let color = if open { NEON_BRIGHT } else { MUTED };
    let response = ui.add(
        Keycap::new(strong(text, 10.5).color(color))
            .corner_radius(9)
            .min_size(vec2(52., 19.))
            .selected(open),
    );
    let c = pos2(response.rect.left() + 9., response.rect.center().y);
    let tri = if open {
        vec![c + vec2(-3., 1.8), c + vec2(3., 1.8), c + vec2(0., -2.2)]
    } else {
        vec![c + vec2(-3., -1.8), c + vec2(3., -1.8), c + vec2(0., 2.2)]
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
    if !open && deep_automated {
        ui.painter().circle_filled(
            pos2(response.rect.right() - 4., response.rect.top() + 4.),
            2.1,
            NEON_BRIGHT,
        );
    }
    response.on_hover_text(if open {
        "Verberg verdere klankregelingen"
    } else if deep_automated {
        "Toon verdere klankregelingen · voorzien van automatisering"
    } else {
        "Toon verdere klankregelingen"
    })
}

impl Studio {
    pub(super) fn studio_sound_lab_button(&mut self, ui: &mut Ui, doc: &Arc<Document>, name: &str) {
        let key = ui
            .add(Keycap::selectable(
                self.studio_sound_lab,
                strong("Klanklab", 12.).color(BONE),
            ))
            .on_hover_text("Vorm de klank van dit spoor");
        spotlight(ui, SpotlightTarget::Klanklab, key.rect);
        if key.clicked() {
            if self.studio_sound_lab {
                self.close_sound_lab();
            } else {
                self.open_sound_lab(doc, crate::sound_lab::LabTarget::Track(name.to_owned()));
            }
            self.studio_sound_lab = !self.studio_sound_lab;
        }
        if crate::glyphs::library_star(ui, true, "Bewaar spoor in Bibliotheek").clicked() {
            self.save_library_track(doc, name);
        }
    }

    pub(super) fn studio_sound_lab_modal(&mut self, ctx: &Context) {
        if !self.studio_sound_lab {
            return;
        }
        let Some(doc) = self.studio_document().filter(|_| self.sound_lab.is_open()) else {
            self.studio_sound_lab = false;
            return;
        };
        let viewport = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::unique("studio_sound_lab"))
            .backdrop_color(egui::Color32::from_black_alpha(184))
            .frame(cockpit_frame(false).fill(DARK).inner_margin(14))
            .show(ctx, |ui| {
                let width = (viewport.width() - 58.).clamp(300., 1190.);
                let height = (viewport.height() - 82.).clamp(300., 680.);
                ui.set_width(width);
                ui.set_height(height);
                ui.spacing_mut().item_spacing = vec2(8., 6.);
                if self.sound_lab_header(ui, &doc, false) {
                    return true;
                }
                Self::sound_lab_scroll(ui).show(ui, |ui| self.sound_lab_body(ui, &doc));
                false
            });
        if modal.inner || modal.should_close() {
            self.close_sound_lab();
            self.studio_sound_lab = false;
        }
    }

    pub fn devices_panel(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let Some(channel) = self
            .track
            .clone()
            .filter(|ch| ch.track(&doc.project).is_some() || ch.bus(&doc.project).is_some())
        else {
            frame(INK, 20, 18).show(ui, |ui| {
                ui.label(strong("Kies een spoor", 18.));
                ui.add_space(5.);
                ui.label(small(
                    "Kies een spoor om het instrument en de effecten vorm te geven.",
                ));
            });
            return;
        };
        if let Some(change) = self
            .pending_change
            .as_ref()
            .filter(|p| self.live_agent_draft.is_none() && p.dir == doc.dir)
        {
            if !self.rack_comparison.as_ref().is_some_and(|c| {
                c.proposed_text == change.proposed_text && c.original_text == change.original_text
            }) {
                self.rack_comparison = Project::parse(&change.original_text)
                    .ok()
                    .zip(Project::parse(&change.proposed_text).ok())
                    .map(|(original, proposed)| RackComparison {
                        original,
                        proposed,
                        original_text: change.original_text.clone(),
                        proposed_text: change.proposed_text.clone(),
                    });
            }
        } else {
            self.rack_comparison = None;
        }
        let rack = frame(INK, 13, 6).show(ui, |ui| {
            ScrollArea::both()
                .id_salt("device_chain")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.;
                        if let Some(track) = channel.track(&doc.project) {
                            if track
                                .instrument
                                .as_ref()
                                .is_some_and(|d| d.kind == "kantelglas")
                                && matches!(
                                    self.tutorial_goal(),
                                    Some(
                                        StepGoal::StarGlide
                                            | StepGoal::StarMirror
                                            | StepGoal::StarRing
                                    )
                                )
                            {
                                card(ui, 418., |ui| {
                                    ui.label(strong("Kantelglas · Sterrenkaart", 16.));
                                    if let Some(crate::e8_constellation::Choice::Root(to)) = self
                                        .constellation(
                                            ui,
                                            Id::unique("journey_glass"),
                                            Some(self.tutorial_star_root()),
                                            192.,
                                            false,
                                        )
                                    {
                                        let mut project = doc.project.clone();
                                        if let Some(d) = channel
                                            .track_mut(&mut project)
                                            .and_then(|t| t.instrument.as_mut())
                                        {
                                            write_visual_param(d, "root", f64::from(to.get()));
                                            write_visual_param(
                                                d,
                                                "target_root",
                                                f64::from(to.get()),
                                            );
                                            write_visual_param(d, "morph", 0.);
                                        }
                                        if project != doc.project {
                                            self.edit(doc, project);
                                        }
                                    }
                                });
                            }
                            if track
                                .instrument
                                .as_ref()
                                .is_some_and(|d| d.kind == "kielwater")
                                && self.tutorial_goal() == Some(StepGoal::FirstStrike)
                            {
                                card(ui, 208., |ui| {
                                    ui.label(strong("Kielwater", 17.));
                                    self.journey_vessel(ui);
                                });
                            }
                            self.instrument(ui, doc, &channel, track.instrument.as_ref());
                        } else {
                            card(ui, 112., |ui| {
                                ui.label(label("SIGNAL"));
                                ui.label(strong(
                                    if channel == Channel::Master {
                                        "Master"
                                    } else {
                                        "Return"
                                    },
                                    17.,
                                ));
                                ui.add_space(6.);
                                meter(ui, self.peak(&channel), vec2(99., 13.));
                            });
                        }
                        for (index, effect) in channel.fx(&doc.project).iter().enumerate() {
                            self.effect(ui, doc, &channel, index, effect);
                        }
                        self.add_effect(ui, doc, &channel);
                        if channel.track(&doc.project).is_some() && !doc.project.returns.is_empty()
                        {
                            self.sends(ui, doc, &channel);
                        }
                    });
                });
        });
        if let Channel::Track(name) = &channel {
            self.library_track_drop(&rack.response, name);
        }
    }

    /// Keep the drum transient and the pitched tail within reach while editing hats.
    pub(super) fn pocket_rack(&mut self, ui: &mut Ui, doc: &Arc<Document>, kit: &str, bass: &str) {
        card(ui, 148., |ui| {
            let drum = doc.project.tracks[kit].instrument.as_ref().unwrap();
            let style = match drum.params.get("style") {
                Some(Setting::Choice(slug)) => knob_choice("kit", slug),
                _ => knob_choice("kit", "midwest_emo"),
            };
            ui.label(strong(style, 14.).color(GOLD));
            let channel = Channel::Track(kit.into());
            let clip = spec("kit")
                .unwrap()
                .params
                .iter()
                .find(|p| p.name == "clip")
                .unwrap();
            let bass_channel = Channel::Track(bass.into());
            ui.horizontal(|ui| {
                self.knob_rows(
                    ui,
                    doc,
                    &channel,
                    Slot::Instrument,
                    drum,
                    "instrument",
                    &[clip],
                    1,
                );
                ui.vertical(|ui| {
                    for (name, part) in [("Slag", &channel), ("Bas", &bass_channel)] {
                        ui.label(small(name));
                        meter(ui, self.peak(part), vec2(59., 9.));
                    }
                });
            });
            ui.separator();
            ui.label(strong("Sub-808", 14.).color(NEON_BRIGHT))
                .on_hover_text(bass);
            let sub = doc.project.tracks[bass].instrument.as_ref().unwrap();
            self.knobs(
                ui,
                doc,
                &bass_channel,
                Slot::Instrument,
                sub,
                "instrument",
                2,
                false,
            );
        });
    }

    fn instrument(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        instrument: Option<&Device>,
    ) {
        let light = self.control_lights().level(|| GlowTarget::Device {
            channel: channel_key(channel).into_owned(),
            path: "instrument".into(),
        });
        let kind = instrument.map_or("None", |d| d.kind.as_str());
        let key = deep_key(channel, "instrument");
        let has_deep = instrument.is_some_and(|d| primary_params(d).is_some());
        let deep = has_deep && self.deep_open.contains(&key);
        let (columns, width) = instrument.map_or((3, 248.), |d| card_columns(d, deep));
        let face = card(ui, width, |ui| {
            ui.set_min_width(width);
            ui.horizontal(|ui| {
                if let Some(reading) = info_view::glass::reading(kind) {
                    let (r, response) = ui.allocate_exact_size(vec2(20., 14.), Sense::click());
                    info_view::glass::paint(
                        ui.painter(),
                        r,
                        kind,
                        self.device_probe(channel, None, kind),
                        false,
                    );
                    self.rack_lens_hover(&response, channel, None, kind, reading.name, true);
                }
                let title = ui.label(label("INSTRUMENT"));
                self.rack_lens_hover(&title, channel, None, kind, &pretty(kind), true);
                if let Channel::Track(name) = channel
                    && kind != "drums"
                    && crate::voice_mic::can_record_track(instrument.map(|d| d.kind.as_str()))
                {
                    self.voice_mic_button(
                        ui,
                        crate::voice_mic::VoiceTarget::StudioTrack(name.clone()),
                        "",
                        "Neem stem op",
                        "Spreek of zing. Je opname staat meteen op dit spoor.",
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let instrument_box = ComboBox::from_id_salt(("instrument", channel))
                        .width(107.)
                        .selected_text(pretty(kind))
                        .show_ui(ui, |ui| {
                            let track = channel.track(&doc.project).unwrap();
                            let has_notes = track.clips.iter().any(|c| matches!(c, Clip::Notes(_)));
                            if ui
                                .add_enabled(!has_notes, Keycap::new("Geen instrument"))
                                .clicked()
                            {
                                let mut project = doc.project.clone();
                                let track = channel.track_mut(&mut project).unwrap();
                                track.instrument = None;
                                track
                                    .automation
                                    .retain(|key, _| !key.starts_with("instrument."));
                                self.edit(doc, project);
                                ui.close();
                            }
                            for s in specs().iter().filter(|s| s.is_instrument()) {
                                let can = !matches!(s.name, "sampler" | "texture" | "drums")
                                    || !has_notes && s.name == "drums"
                                    || !doc.project.sounds.is_empty();
                                if ui
                                    .add_enabled(
                                        can,
                                        Keycap::selectable(s.name == kind, pretty(s.name)),
                                    )
                                    .on_disabled_hover_text("Maak eerst een klank.")
                                    .clicked()
                                    && s.name != kind
                                {
                                    let mut project = doc.project.clone();
                                    let mut next = device(s.name, &project.sounds);
                                    if s.name == "drums"
                                        && let Some(sound) = project.sounds.keys().next()
                                    {
                                        for pitch in track
                                            .clips
                                            .iter()
                                            .filter_map(|c| match c {
                                                Clip::Notes(notes) => {
                                                    parse_notes(&notes.notes).ok()
                                                }
                                                _ => None,
                                            })
                                            .flatten()
                                            .map(|n| n.pitch)
                                            .chain([36])
                                        {
                                            next.pads.entry(pitch.to_string()).or_insert(Pad {
                                                sound: sound.clone(),
                                                ..Pad::default()
                                            });
                                        }
                                    }
                                    let t = channel.track_mut(&mut project).unwrap();
                                    t.instrument = Some(next);
                                    t.automation
                                        .retain(|key, _| !key.starts_with("instrument."));
                                    self.edit(doc, project);
                                    ui.close();
                                }
                            }
                        });
                    changed_frame(ui.painter(), instrument_box.response.rect, 4., light);
                    if let Some(d) = instrument
                        && let Some(primary) = primary_params(d)
                    {
                        let deep_auto = has_deep_automation(doc, channel, "instrument", d, primary);
                        if deep_pill(ui, deep, deep_auto).clicked() {
                            if deep {
                                self.deep_open.remove(&key);
                            } else {
                                self.deep_open.insert(key.clone());
                                self.deep_scroll = Some(key.clone());
                            }
                        }
                    }
                });
            });
            if let Some(d) = instrument {
                if d.sound.is_some() {
                    self.sound_selector(ui, doc, channel, None, d.sound.as_deref().unwrap_or(""));
                }
                let shown = if matches!(d.kind.as_str(), "sampler" | "texture") {
                    self.sample_display(ui, doc, channel, d)
                } else if d.kind == "scanned" {
                    self.causal_card(ui, channel, None, &d.kind);
                    self.device_with_drag(channel, "instrument", d)
                } else if d.kind == "chimera" {
                    self.chimera_display(ui, doc, channel, d)
                } else if d.kind == "kala" {
                    self.kala_display(ui, channel, d)
                } else if d.kind == "tanpura" {
                    self.tanpura_display(ui, channel, d)
                } else {
                    std::borrow::Cow::Borrowed(d)
                };
                self.knobs(
                    ui,
                    doc,
                    channel,
                    Slot::Instrument,
                    &shown,
                    "instrument",
                    columns,
                    deep,
                );
                if d.kind == "drums" {
                    self.drum_pads(ui, doc, channel, d);
                }
            } else {
                ui.label(small("Speelt opnamen af"));
                let r = ui.interact(
                    ui.max_rect(),
                    ui.scope_id().with("sampler_drop"),
                    Sense::hover(),
                );
                if let Some(sound) = r.dnd_release_payload::<crate::panels::SoundDrag>() {
                    self.drop_sound(doc, &sound.0, Some(channel), None);
                }
            }
        });
        changed_frame(ui.painter(), face.rect, 7., light);
        self.rack_face_hover(&face, channel, None, kind);
    }

    fn sound_selector(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        pad: Option<&str>,
        current: &str,
    ) {
        ui.horizontal(|ui| {
            ui.label(small("Klank"));
            let selector = ComboBox::from_id_salt(("rack_sound", channel, pad))
                .selected_text(if current.is_empty() {
                    "Choose sound"
                } else {
                    current
                })
                .width(109.)
                .show_ui(ui, |ui| {
                    for name in doc.project.sounds.keys() {
                        if ui.select_keycap(name == current, name).clicked() {
                            self.assign_rack_sound(doc, channel, pad, name);
                        }
                    }
                });
            let light = self.control_lights().level(|| GlowTarget::Knob {
                channel: channel_key(channel).into_owned(),
                path: pad.map_or_else(
                    || "instrument".into(),
                    |key| format!("instrument.pads.{key}"),
                ),
                param: "sound".into(),
            });
            changed_frame(ui.painter(), selector.response.rect, 4., light);
        });
    }

    fn assign_rack_sound(
        &mut self,
        doc: &Arc<Document>,
        channel: &Channel,
        pad: Option<&str>,
        sound: &str,
    ) {
        let mut project = doc.project.clone();
        let d = channel
            .track_mut(&mut project)
            .unwrap()
            .instrument
            .as_mut()
            .unwrap();
        if let Some(key) = pad {
            d.pads.entry(key.into()).or_default().sound = sound.into();
        } else {
            d.sound = Some(sound.into());
        }
        self.edit(doc, project);
    }

    fn drum_pads(&mut self, ui: &mut Ui, doc: &Arc<Document>, channel: &Channel, d: &Device) {
        let id = ui.make_persistent_id(("drum_pad", channel));
        let mut pitch = ui.data(|data| data.get_temp::<u8>(id)).unwrap_or(36);
        let dragging_sound =
            egui::DragAndDrop::has_payload_of_type::<crate::panels::SoundDrag>(ui.ctx());
        ui.horizontal_top(|ui| {
            egui::Grid::new(id.with("grid"))
                .spacing(vec2(4., 4.))
                .show(ui, |ui| {
                    for row in (0..4).rev() {
                        for n in (36 + row * 4)..(40 + row * 4) {
                            let key = n.to_string();
                            let pad = d.pads.get(&key);
                            let label = pad.map_or_else(
                                || format!("{n} · ·"),
                                |pad| format!("{n} · {}", pad.sound),
                            );
                            let active = n == pitch;
                            let response = ui.add_sized(
                                [62., 30.],
                                Keycap::new(egui::RichText::new(&label).size(10.5).color(
                                    if active {
                                        BONE
                                    } else if pad.is_some() {
                                        MUTED
                                    } else {
                                        FAINT
                                    },
                                ))
                                .selected(active)
                                .led(if pad.is_some() { NEON_BRIGHT } else { MUTED })
                                .truncate(),
                            );
                            let light = self.control_lights().level(|| GlowTarget::Device {
                                channel: channel_key(channel).into_owned(),
                                path: format!("instrument.pads.{key}"),
                            });
                            changed_frame(ui.painter(), response.rect, 4., light);
                            if response.clicked() {
                                pitch = n;
                                if pad.is_some() {
                                    self.hear_note(n);
                                }
                            }
                            if dragging_sound && response.contains_pointer() {
                                ui.painter().rect_stroke(
                                    response.rect,
                                    3.,
                                    Stroke::new(1., NEON_BRIGHT),
                                    StrokeKind::Inside,
                                );
                            }
                            if let Some(sound) =
                                response.dnd_release_payload::<crate::panels::SoundDrag>()
                            {
                                pitch = n;
                                self.assign_rack_sound(doc, channel, Some(&key), &sound.0);
                            }
                            response.on_hover_text(if pad.is_some() {
                                format!(
                                    "{label}
Click to audition · Drop a sound to replace"
                                )
                            } else {
                                format!("Pad {n} · Drop a sound to assign")
                            });
                        }
                        ui.end_row();
                    }
                });

            ui.vertical(|ui| {
                let other: Vec<_> = d
                    .pads
                    .iter()
                    .filter_map(|(key, pad)| {
                        let n = key.parse::<u8>().ok()?;
                        (!(36..=51).contains(&n)).then_some((n, pad))
                    })
                    .collect();
                if !other.is_empty() {
                    ComboBox::from_id_salt("other_pads")
                        .selected_text(if (36..=51).contains(&pitch) {
                            "Other pads".into()
                        } else {
                            format!("{pitch} · {}", pitch_name(pitch))
                        })
                        .show_ui(ui, |ui| {
                            for (n, pad) in other {
                                if ui
                                    .select_keycap(pitch == n, format!("{n} · {}", pad.sound))
                                    .clicked()
                                {
                                    pitch = n;
                                }
                            }
                        });
                }
                let key = pitch.to_string();
                let pad = d.pads.get(&key);
                ui.horizontal(|ui| {
                    ui.label(label(format!("PAD {pitch}")));
                    self.voice_mic_button(
                        ui,
                        crate::voice_mic::VoiceTarget::StudioDrumPad(channel.name().into(), pitch),
                        "",
                        "Neem op voor deze pad",
                        "Beatbox een klank. Deze drumpad speelt de opname direct.",
                    );
                    if pad.is_some() {
                        let used = doc
                            .notes
                            .get(channel.name())
                            .into_iter()
                            .flatten()
                            .any(|clip| clip.notes.iter().any(|note| note.pitch == pitch));
                        if ui
                            .add_enabled(!used, Keycap::new("Maak pad leeg").small())
                            .on_disabled_hover_text("This pad is used by notes in the track")
                            .clicked()
                        {
                            let mut project = doc.project.clone();
                            let track = channel.track_mut(&mut project).unwrap();
                            track.instrument.as_mut().unwrap().pads.remove(&key);
                            track.automation.retain(|path, _| {
                                !path.starts_with(&format!("instrument.pads.{key}."))
                            });
                            self.edit(doc, project);
                        }
                    }
                });
                self.sound_selector(ui, doc, channel, Some(&key), pad.map_or("", |p| &p.sound));
                if let Some(pad) = pad {
                    for row in spec("pad").unwrap().params.chunks(3) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            for param in row {
                                let value = match param.name {
                                    "gain_db" => pad.gain_db,
                                    "pan" => pad.pan,
                                    "pitch_semitones" => pad.pitch_semitones,
                                    "decay_ms" => pad.decay_ms,
                                    "choke_group" => f64::from(pad.choke_group),
                                    _ => param.default,
                                };
                                self.knob(
                                    ui,
                                    doc,
                                    Knob {
                                        channel,
                                        slot: Slot::Pad(&key),
                                        path: &format!("instrument.pads.{key}.{}", param.name),
                                        param,
                                        kind: "pad",
                                    },
                                    value,
                                );
                            }
                        });
                    }
                }
            });
        });
        ui.data_mut(|data| data.insert_temp(id, pitch));
    }

    fn effect(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        i: usize,
        effect: &Device,
    ) {
        let name = effect.name.as_deref().unwrap_or(&effect.kind);
        let path = format!("fx.{name}");
        let key = deep_key(channel, &path);
        let primary = primary_params(effect);
        let deep = primary.is_some() && self.deep_open.contains(&key);
        let (cols, width) = card_columns(effect, deep);
        let face = card(ui, width, |ui| {
            ui.set_min_width(width);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let family = info_view::glass::reading(&effect.kind);
                let label = if name == effect.kind {
                    pretty(&effect.kind)
                } else {
                    pretty(name)
                };
                if family.is_some() {
                    let (r, sig) = ui.allocate_exact_size(vec2(20., 14.), Sense::click());
                    let probe = self.rack_probe(channel, Some(i), &effect.kind);
                    if effect.kind == "bridge" {
                        crate::glyphs::paint_glyph(
                            ui.painter(),
                            r,
                            crate::glyphs::Glyph::Bridge,
                            crate::glyphs::GlyphState::Idle,
                            probe.map_or(0., |p| p.state[0]),
                        );
                    } else {
                        let plot = self.eq_lens_plot(channel, Some(i), effect);
                        info_view::glass::paint_plot(
                            ui.painter(),
                            r,
                            &effect.kind,
                            probe.as_ref(),
                            false,
                            &plot,
                        );
                    }
                    self.rack_lens_hover(&sig, channel, Some(i), &effect.kind, &label, true);
                }
                let header = ui.add(
                    egui::Label::new(strong(&label, 15.))
                        .sense(Sense::click())
                        .truncate(),
                );
                self.rack_lens_hover(&header, channel, Some(i), &effect.kind, &label, true);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_keycap("×")
                        .on_hover_text("Verwijder dit effect")
                        .clicked()
                    {
                        let mut project = doc.project.clone();
                        channel.fx_mut(&mut project).remove(i);
                        channel
                            .automation_mut(&mut project)
                            .retain(|key, _| !key.starts_with(&format!("{path}.")));
                        self.edit(doc, project);
                    }
                    let bypass = action(
                        ui,
                        if effect.bypass { "Uit" } else { "Aan" },
                        !effect.bypass,
                    )
                    .on_hover_text(if effect.bypass {
                        "Uitgeschakeld · klik om in te schakelen"
                    } else {
                        "Ingeschakeld · klik om uit te schakelen"
                    });
                    let light = self.control_lights().level(|| GlowTarget::Knob {
                        channel: channel_key(channel).into_owned(),
                        path: format!("fx.{i}"),
                        param: "bypass".into(),
                    });
                    changed_frame(ui.painter(), bypass.rect, 4., light);
                    if bypass.clicked() {
                        let mut project = doc.project.clone();
                        channel.fx_mut(&mut project)[i].bypass = !effect.bypass;
                        self.edit(doc, project);
                    }
                    for (symbol, help, target) in [
                        (
                            ">",
                            "Verplaats naar rechts",
                            (i + 1 < channel.fx(&doc.project).len()).then_some(i + 1),
                        ),
                        ("<", "Verplaats naar links", i.checked_sub(1)),
                    ] {
                        if ui
                            .add_enabled(target.is_some(), Keycap::new(symbol).small())
                            .on_hover_text(help)
                            .clicked()
                            && let Some(to) = target
                        {
                            let mut project = doc.project.clone();
                            channel.fx_mut(&mut project).swap(i, to);
                            self.edit(doc, project);
                        }
                    }
                    if let Some(primary) = primary {
                        let deep_auto = has_deep_automation(doc, channel, &path, effect, primary);
                        if deep_pill(ui, deep, deep_auto).clicked() {
                            if deep {
                                self.deep_open.remove(&key);
                            } else {
                                self.deep_open.insert(key.clone());
                                self.deep_scroll = Some(key.clone());
                            }
                        }
                    }
                });
            });

            if spec(&effect.kind).is_some_and(|spec| spec.supports_sidechain()) {
                self.sidechain(ui, doc, channel, i, effect.sidechain.as_deref());
            }
            let slot = Slot::Effect(i);
            let shown = match effect.kind.as_str() {
                "eq" => self.eq_display(ui, doc, channel, i, effect, &path),
                "compressor" | "limiter" => {
                    let shown = self.device_with_drag(channel, &path, effect);
                    let gr = self
                        .position
                        .gr
                        .iter()
                        .find(|(effect, _)| effect == name)
                        .map(|(_, db)| *db);
                    let (before, after) = self.curve_devices(channel, Some(i), effect, &shown);
                    dynamics_display(ui, after, before, gr);
                    shown
                }
                "neural_amp" => self.neural_amp_display(ui, doc, channel, i, effect, &path),
                "prism" | "gravity" | "memory" | "erosion" | "mirror" | "symbiosis" | "bridge" => {
                    self.causal_card(ui, channel, Some(i), &effect.kind);
                    self.device_with_drag(channel, &path, effect)
                }
                _ => std::borrow::Cow::Borrowed(effect),
            };
            if effect.kind == "e8" {
                use crate::e8_constellation::{Choice, star_root};
                let id = Id::unique(("rack_e8_constellation", &doc.dir, &key));
                let mut open = ui
                    .data_mut(|data| data.get_temp::<bool>(id))
                    .unwrap_or(true);
                let link = crate::glyphs::button(
                    ui,
                    crate::glyphs::Glyph::E8,
                    "Sterrenkaart",
                    open,
                    self.glyph_motion(crate::glyphs::Glyph::E8),
                );
                spotlight(ui, SpotlightTarget::Sterrenkaart, link.rect);
                self.note_hover(
                    &link,
                    "Sterrenkaart",
                    "Kies de boventoon die deze klank draagt.",
                    None,
                );
                if link.clicked() {
                    open = !open;
                    ui.data_mut(|data| data.insert_temp(id, open));
                }
                if open {
                    match self.constellation(
                        ui,
                        Id::unique((id, "map")),
                        Some(star_root(param_value(effect, "root") as u8)),
                        156.,
                        matches!(channel, Channel::Track(_)) && !self.pending,
                    ) {
                        Some(Choice::Root(root)) => {
                            let mut project = doc.project.clone();
                            let next = &mut channel.fx_mut(&mut project)[i];
                            write_visual_param(next, "root", f64::from(root.get()));
                            write_visual_param(next, "morph", 0.);
                            self.edit(doc, project);
                        }
                        Some(Choice::Rhythm(root)) => {
                            if let Channel::Track(track) = channel {
                                self.constellation_rhythm(doc, track, root);
                            }
                        }
                        None => {}
                    }
                }
            }
            self.knobs(ui, doc, channel, slot, &shown, &path, cols, deep);
        });
        let light = self.control_lights().level(|| GlowTarget::Device {
            channel: channel_key(channel).into_owned(),
            path: format!("fx.{i}"),
        });
        changed_frame(ui.painter(), face.rect, 7., light);
        self.rack_face_hover(&face, channel, Some(i), &effect.kind);
    }

    fn sidechain(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        index: usize,
        current: Option<&str>,
    ) {
        let mut next = current;
        ui.horizontal(|ui| {
            ui.label(small("Volg spoor"));
            let selector = ComboBox::from_id_salt((channel, index, "sidechain"))
                .width(126.)
                .truncate()
                .selected_text(current.unwrap_or("Geen"))
                .show_ui(ui, |ui| {
                    ui.select_keycap_value(&mut next, None, "Geen");
                    for track in &doc.project.order {
                        if !matches!(channel, Channel::Track(name) if name == track) {
                            ui.select_keycap_value(&mut next, Some(track.as_str()), track);
                        }
                    }
                });
            let light = self.control_lights().level(|| GlowTarget::Knob {
                channel: channel_key(channel).into_owned(),
                path: format!("fx.{index}"),
                param: "sidechain".into(),
            });
            changed_frame(ui.painter(), selector.response.rect, 4., light);
        });
        if next != current {
            let mut project = doc.project.clone();
            channel.fx_mut(&mut project)[index].sidechain = next.map(str::to_owned);
            self.edit(doc, project);
        }
    }

    pub(super) fn eq_lens_plot(
        &self,
        channel: &Channel,
        slot: Option<usize>,
        source: &Device,
    ) -> info_view::glass::Plot {
        let mut plot = info_view::glass::Plot::default();
        if source.kind == "eq" {
            let dragged = self.knob.as_ref().map(|_| {
                let path = format!("fx.{}", source.name.as_deref().unwrap_or(&source.kind));
                self.device_with_drag(channel, &path, source)
            });
            let shown = dragged.as_deref().unwrap_or(source);
            let (before, after) = self.curve_devices(channel, slot, source, shown);
            plot.before = before.map(EqResponse::new);
            plot.after = Some(EqResponse::new(after));
        }
        plot
    }

    pub(super) fn curve_devices<'a>(
        &'a self,
        channel: &Channel,
        slot: Option<usize>,
        source: &'a Device,
        shown: &'a Device,
    ) -> (Option<&'a Device>, &'a Device) {
        if let Some(comparison) = &self.rack_comparison
            && self.pending_change.as_ref().is_some_and(|p| {
                p.proposed_text == comparison.proposed_text
                    && p.original_text == comparison.original_text
            })
        {
            let before = matching_device(&comparison.original, channel, slot, source);
            let after =
                matching_device(&comparison.proposed, channel, slot, source).unwrap_or(shown);
            return (before.filter(|before| *before != after), after);
        }
        let dragging = self.knob.is_some() || self.rack_drag.is_some();
        ((dragging && source != shown).then_some(source), shown)
    }

    fn device_with_drag<'a>(
        &self,
        channel: &Channel,
        path: &str,
        device: &'a Device,
    ) -> std::borrow::Cow<'a, Device> {
        let Some(drag) = &self.knob else {
            return std::borrow::Cow::Borrowed(device);
        };
        if let Some(param) = spec(&device.kind)
            .into_iter()
            .flat_map(|s| s.params)
            .find(|p| knob_id(channel, &format!("{path}.{}", p.name)) == drag.id)
        {
            let mut shown = device.clone();
            shown
                .params
                .insert(param.name.into(), setting(param, drag.value));
            std::borrow::Cow::Owned(shown)
        } else {
            std::borrow::Cow::Borrowed(device)
        }
    }

    fn graph_drag(&mut self, r: &Response) -> Option<(Vec2, GraphEdit)> {
        if self.live_agent_draft.is_some() {
            return None;
        }
        if r.drag_started()
            && !self.pending
            && let Some(origin) = r.ctx.input(|i| i.pointer.press_origin())
        {
            self.rack_drag = Some(RackDrag {
                id: r.id,
                pointer: origin,
                delta: Vec2::ZERO,
                previewed: Vec2::ZERO,
            });
        }
        let due = self.preview_due();
        let drag = self.rack_drag.as_mut().filter(|drag| drag.id == r.id)?;
        let pointer = r
            .ctx
            .pointer_interact_pos()
            .or_else(|| r.ctx.pointer_latest_pos())?;
        let fine = r.ctx.input(|i| i.modifiers.shift);
        drag.delta += (pointer - drag.pointer) * if fine { 0.1 } else { 1. };
        drag.pointer = pointer;
        let delta = drag.delta;
        let edit = if r.drag_stopped() {
            self.rack_drag = None;
            GraphEdit::Commit
        } else if due && delta != drag.previewed {
            drag.previewed = delta;
            GraphEdit::Preview
        } else {
            GraphEdit::Paint
        };
        Some((delta, edit))
    }

    fn graph_edit(
        &mut self,
        doc: &Arc<Document>,
        channel: &Channel,
        slot: Slot<'_>,
        device: &Device,
        edit: GraphEdit,
    ) {
        let project = || {
            let mut project = doc.project.clone();
            match slot {
                Slot::Instrument => {
                    channel.track_mut(&mut project).unwrap().instrument = Some(device.clone())
                }
                Slot::Effect(i) => channel.fx_mut(&mut project)[i] = device.clone(),
                _ => unreachable!(),
            }
            project
        };
        match edit {
            GraphEdit::Commit => self.edit(doc, project()),
            GraphEdit::Preview => self.preview(doc, project),
            GraphEdit::Paint => {}
        }
    }

    fn eq_display<'a>(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        index: usize,
        d: &'a Device,
        path: &str,
    ) -> std::borrow::Cow<'a, Device> {
        let area = display(ui, 112.);
        let plot = area.shrink2(vec2(13., 16.)).translate(vec2(0., -3.));
        let hz_to_x =
            |hz: f64| plot.left() + plot.width() * (hz.clamp(40., 16000.) / 40.).log(400.) as f32;
        let db_to_y =
            |db: f64| plot.center().y - plot.height() * (db.clamp(-18., 18.) / 36.) as f32;
        let x_to_hz = |x: f32| 40. * 400_f64.powf(f64::from((x - plot.left()) / plot.width()));
        let mut shown = self.device_with_drag(channel, path, d);
        let committed = EqResponse::new(&shown);
        let handles = eq_handle_x(
            plot,
            EQ_BANDS.map(|(_, hz, _)| hz_to_x(param_value(&shown, hz))),
        );
        let mut active = None;
        for (i, (name, hz, gain)) in EQ_BANDS.into_iter().enumerate() {
            let x = handles[i];
            let at = pos2(x, db_to_y(committed.db(x_to_hz(x))));
            let response = ui
                .interact(
                    Rect::from_center_size(at, vec2(17., 20.)),
                    ui.make_persistent_id((channel, path, name)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text(format!(
                    "{name} · {:.0} Hz · {:+.1} dB",
                    param_value(&shown, hz),
                    param_value(&shown, gain),
                ));
            if let Some((delta, edit)) = self.graph_drag(&response) {
                active = Some(i);
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let next = shown.to_mut();
                let frequency = param_value(d, hz);
                let db = param_value(d, gain);
                let gain_scale = if matches!(i, 0 | 3) { 2. } else { 1. };
                if delta.x != 0. {
                    let frequency = (frequency * 400_f64.powf(f64::from(delta.x / plot.width())))
                        .clamp(40., 16000.);
                    write_visual_param(next, hz, frequency);
                }
                if delta.y != 0. {
                    write_visual_param(
                        next,
                        gain,
                        db - f64::from(delta.y / plot.height()) * 36. * gain_scale,
                    );
                }
                if ui.input(|i| i.modifiers.shift) {
                    delta_at_cursor(
                        ui,
                        format!(
                            "{:+.1} dB · {:+.0} Hz",
                            param_value(next, gain) - db,
                            param_value(next, hz) - frequency
                        ),
                    );
                }
                self.graph_edit(doc, channel, Slot::Effect(index), next, edit);
            } else if response.hovered() {
                active = Some(i);
            }
        }

        let painter = ui.painter_at(area);
        let (before, after) = self.curve_devices(channel, Some(index), d, &shown);
        let eq = EqResponse::new(after);
        for (hz, label) in [
            (40., "40 Hz"),
            (100., "100"),
            (1000., "1k"),
            (10000., "10k"),
            (16000., "16k"),
        ] {
            let x = hz_to_x(hz);
            painter.vline(x, plot.y_range(), Stroke::new(1., SOFT_LINE));
            painter.text(
                pos2(x, area.bottom() - 4.),
                if hz == 40. {
                    Align2::LEFT_BOTTOM
                } else if hz == 16000. {
                    Align2::RIGHT_BOTTOM
                } else {
                    Align2::CENTER_BOTTOM
                },
                label,
                FontId::proportional(9.),
                FAINT,
            );
        }
        for (step, label) in [(18., "+18"), (0., "0"), (-18., "−18")] {
            let y = db_to_y(step);
            painter.hline(
                plot.x_range(),
                y,
                Stroke::new(1., if step == 0. { LINE } else { SOFT_LINE }),
            );
            painter.text(
                pos2(plot.left(), y - 2.),
                Align2::LEFT_BOTTOM,
                label,
                FontId::proportional(9.),
                FAINT,
            );
        }
        let plot_eq = |eq: &EqResponse| {
            (0..=200)
                .map(|i| {
                    let x = plot.left() + plot.width() * (i as f32 / 200.);
                    pos2(x, db_to_y(eq.db(x_to_hz(x))))
                })
                .collect::<Vec<_>>()
        };
        if let Some(b) = before {
            paint_before(&painter, &plot_eq(&EqResponse::new(b)));
            if let Some(param) = spec("eq")
                .into_iter()
                .flat_map(|s| s.params)
                .find(|p| param_value(b, p.name) != param_value(after, p.name))
            {
                let original = display_value(param, param_value(b, param.name));
                let proposed = display_value(param, param_value(after, param.name));
                let title = knob_label_nl("eq", param.name);
                let label = format!("{title} · Voor {original} → Na {proposed}").replace('.', ",");
                painter.text(
                    area.left_top() + vec2(36., 3.),
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(10.),
                    BONE,
                );
            } else {
                compare_legend(&painter, area);
            }
        }
        painter.add(egui::Shape::line(
            plot_eq(&eq),
            Stroke::new(1.7, if after.bypass { FAINT } else { NEON }),
        ));
        let actual = EQ_BANDS.map(|(_, hz, _)| hz_to_x(param_value(after, hz)));
        let handles = eq_handle_x(plot, actual);
        for (i, x) in handles.into_iter().enumerate() {
            let at = pos2(x, db_to_y(eq.db(x_to_hz(x))));
            if (x - actual[i]).abs() > 1. {
                painter.line_segment(
                    [at, pos2(actual[i], db_to_y(eq.db(x_to_hz(actual[i]))))],
                    Stroke::new(1., NEON),
                );
            }
            painter.circle(
                at,
                7.,
                if active == Some(i) {
                    NEON_BRIGHT
                } else {
                    PANEL
                },
                Stroke::new(1.2, NEON_BRIGHT),
            );
            painter.text(
                at,
                Align2::CENTER_CENTER,
                ["L", "A", "B", "H"][i],
                FontId::proportional(9.),
                if active == Some(i) { DARK } else { BONE },
            );
        }
        shown
    }

    fn sample_display<'a>(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        device: &'a Device,
    ) -> std::borrow::Cow<'a, Device> {
        let area = display(ui, 85.);
        let painter = ui.painter_at(area);
        let mut shown = self.device_with_drag(channel, "instrument", device);
        let Some(wave) = device
            .sound
            .as_deref()
            .and_then(|name| doc.assets.waveform(name))
            .filter(|wave| wave.frames() > 0)
        else {
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                "Geen golfvorm beschikbaar",
                FontId::proportional(11.),
                FAINT,
            );
            return shown;
        };
        let plot = area.shrink2(vec2(9., 8.));
        let x = |fraction: f64| plot.left() + fraction as f32 * plot.width();
        let region = |a: f64, b: f64| Rect::from_x_y_ranges(x(a)..=x(b), plot.y_range());
        let sampler = device.kind == "sampler";
        let mut markers = [0.; 4];
        let mut active = None;
        let looping = sampler && param_value(&shown, "loop_on") != 0.;
        if sampler {
            markers = SAMPLE_MARKERS.map(|(_, key)| param_value(&shown, key));
            for (i, (label, key)) in
                SAMPLE_MARKERS
                    .into_iter()
                    .enumerate()
                    .take(if looping { 4 } else { 2 })
            {
                let y = if i < 2 { plot.top() } else { plot.bottom() };
                let response = ui
                    .interact(
                        Rect::from_center_size(pos2(x(markers[i]), y), vec2(17., 16.)),
                        ui.make_persistent_id((channel, key, "sample_marker")),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::ResizeHorizontal)
                    .on_hover_text(format!("{label} · {:.1}%", markers[i] * 100.));
                if let Some((delta, edit)) = self.graph_drag(&response) {
                    active = Some(i);
                    let committed = SAMPLE_MARKERS.map(|(_, key)| param_value(device, key));
                    markers = sampler_markers(
                        committed,
                        i,
                        committed[i] + f64::from(delta.x / plot.width()),
                        looping,
                    );
                    let next = shown.to_mut();
                    for (marker, (_, key)) in markers.into_iter().zip(SAMPLE_MARKERS) {
                        write_visual_param(next, key, marker);
                    }
                    self.graph_edit(doc, channel, Slot::Instrument, next, edit);
                } else if response.hovered() {
                    active = Some(i);
                }
            }
            painter.rect_filled(
                region(markers[0], markers[1]),
                0.,
                NEON.gamma_multiply(0.12),
            );
            if looping {
                painter.rect_filled(
                    region(markers[2], markers[3]),
                    0.,
                    NEON.gamma_multiply(0.19),
                );
            }
        } else {
            let position = param_value(&shown, "position");
            let reach = 0.5 * (param_value(&shown, "randomness") + param_value(&shown, "drift"));
            let window = region((position - reach).max(0.), (position + reach).min(1.));
            painter.rect_filled(window, 0., NEON.gamma_multiply(0.14));
            let spread = param_value(&shown, "spread") as f32 * plot.height() * 0.5;
            let stereo = Rect::from_x_y_ranges(
                window.x_range(),
                plot.center().y - spread..=plot.center().y + spread,
            );
            painter.rect_filled(stereo, 0., NEON.gamma_multiply(0.20));
            painter.vline(x(position), plot.y_range(), Stroke::new(1.2, NEON_BRIGHT));
            ui.interact(
                plot,
                ui.make_persistent_id((channel, "grain_window")),
                Sense::hover(),
            )
            .on_hover_text(
                "Grain source window · Position, randomness and drift
Inner tint · Stereo spread",
            );
        }

        painter.hline(plot.x_range(), plot.center().y, Stroke::new(1., LINE));
        let columns = (plot.width().ceil() as usize).min(wave.frames()).max(1);
        for i in 0..columns {
            let start = i * wave.frames() / columns;
            let end = (i + 1) * wave.frames() / columns;
            if let Some(peak) = wave.peaks(start..end) {
                let y = |amplitude: f32| {
                    plot.center().y - amplitude.clamp(-1., 1.) * plot.height() * 0.44
                };
                let at = x((i as f64 + 0.5) / columns as f64);
                let lo = y(peak.min[0].min(peak.min[1]));
                let hi = y(peak.max[0].max(peak.max[1]));
                painter.vline(at, hi..=lo.max(hi + 1.), Stroke::new(1., NEON));
            }
        }
        if sampler {
            for (i, fraction) in markers
                .into_iter()
                .enumerate()
                .take(if looping { 4 } else { 2 })
            {
                let x = x(fraction);
                let color = if active == Some(i) || i < 2 {
                    NEON_BRIGHT
                } else {
                    NEON
                };
                let mark = if i < 2 { plot.top() } else { plot.bottom() };
                painter.vline(x, plot.y_range(), Stroke::new(1.2, color));
                painter.rect_filled(
                    Rect::from_center_size(pos2(x, mark), vec2(9., 7.)),
                    2.,
                    color,
                );
            }
        }
        shown
    }

    fn add_effect(&mut self, ui: &mut Ui, doc: &Arc<Document>, channel: &Channel) {
        let menu = ui.keycap_menu("+ Effect", |ui| {
            for s in specs().iter().filter(|s| s.is_effect()) {
                match s.name {
                    "neural_amp" => {
                        ui.separator();
                    }
                    "memory" => {
                        ui.separator();
                        ui.label(small("Experimenteel"));
                    }
                    _ => {}
                }
                let key = ui.keycap(pretty(s.name));
                if s.name == "memory" {
                    spotlight(ui, SpotlightTarget::MemoryFx, key.rect);
                }
                if key.hovered()
                    && self.info_view
                    && let Some(base) = info_view::glass::reading(s.name)
                {
                    self.rack_lens_hover(&key, channel, None, s.name, base.name, false);
                }
                if key.clicked() {
                    let mut project = doc.project.clone();
                    let effects = channel.fx_mut(&mut project);
                    let name = unique(s.name, |name| {
                        effects.iter().any(|fx| fx.name.as_deref() == Some(name))
                    });

                    effects.push(Device {
                        name: Some(name),
                        kind: s.name.into(),
                        ..Device::default()
                    });
                    self.edit(doc, project);
                    ui.close();
                }
            }
        });
        spotlight(ui, SpotlightTarget::AddEffect, menu.response.rect);
    }

    fn sends(&mut self, ui: &mut Ui, doc: &Arc<Document>, channel: &Channel) {
        card(ui, 160., |ui| {
            ui.label(label("RETOUR"));
            let track = channel.track(&doc.project).unwrap();
            for (name, value) in &track.sends {
                ui.horizontal(|ui| {
                    let param = &spec("send").unwrap().params[0];
                    self.knob(
                        ui,
                        doc,
                        Knob {
                            channel,
                            slot: Slot::Send(name),
                            path: &format!("sends.{name}.gain_db"),
                            param,
                            kind: "send",
                        },
                        *value,
                    );
                    ui.label(small(name));
                    if ui
                        .small_keycap("×")
                        .on_hover_text("Verbreek de verbinding met dit effect")
                        .clicked()
                    {
                        let mut project = doc.project.clone();
                        let track = channel.track_mut(&mut project).unwrap();
                        track.sends.remove(name);
                        track.automation.remove(&format!("sends.{name}.gain_db"));
                        self.edit(doc, project);
                    }
                });
            }
            ui.keycap_menu("+ Stuur", |ui| {
                for name in doc
                    .project
                    .returns
                    .keys()
                    .filter(|name| !track.sends.contains_key(*name))
                {
                    if ui.keycap(name).clicked() {
                        let mut project = doc.project.clone();
                        channel
                            .track_mut(&mut project)
                            .unwrap()
                            .sends
                            .insert(name.clone(), -18.);
                        self.edit(doc, project);
                        ui.close();
                    }
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn knobs(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        slot: Slot<'_>,
        device: &Device,
        path: &str,
        cols: usize,
        deep: bool,
    ) {
        let Some(spec) = spec(&device.kind) else {
            return;
        };
        ui.add_space(5.);
        if let Some(primary_names) = primary_params(device) {
            let primary: Vec<&'static Param> = primary_names
                .iter()
                .filter_map(|name| spec.params.iter().find(|p| p.name == *name))
                .collect();
            self.knob_rows(ui, doc, channel, slot, device, path, &primary, cols);
            if deep {
                let extra: Vec<&'static Param> = spec
                    .params
                    .iter()
                    .filter(|p| !primary_names.contains(&p.name))
                    .collect();
                if !extra.is_empty() {
                    ui.add_space(4.);
                    let header = ui.horizontal(|ui| {
                        ui.label(label("Meer diepte"));
                        let r = ui.available_rect_before_wrap();
                        ui.painter().hline(
                            r.x_range(),
                            r.center().y,
                            Stroke::new(1.0_f32, SOFT_LINE),
                        );
                    });
                    if self.deep_scroll.as_deref() == Some(deep_key(channel, path).as_str()) {
                        self.deep_scroll = None;
                        header.response.scroll_to_me(Some(egui::Align::TOP));
                    }
                    self.knob_rows(ui, doc, channel, slot, device, path, &extra, cols);
                }
            }
        } else {
            let all: Vec<&'static Param> = spec.params.iter().collect();
            self.knob_rows(ui, doc, channel, slot, device, path, &all, cols);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn knob_rows(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        slot: Slot<'_>,
        device: &Device,
        path: &str,
        params: &[&'static Param],
        cols: usize,
    ) {
        for row in params.chunks(cols.max(1)) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for param in row {
                    let value = device
                        .params
                        .get(param.name)
                        .and_then(|s| s.value(param).ok())
                        .unwrap_or(param.default);
                    let path = format!("{path}.{}", param.name);
                    self.knob(
                        ui,
                        doc,
                        Knob {
                            channel,
                            slot,
                            path: &path,
                            param,
                            kind: &device.kind,
                        },
                        value,
                    );
                }
            });
        }
    }

    fn knob(&mut self, ui: &mut Ui, doc: &Arc<Document>, knob: Knob<'_>, value: f64) {
        let light = self.control_lights().level(|| knob.glow_target());
        let p = knob.param;
        let title_text = knob_label_nl(knob.kind, p.name);
        let help = knob_help_nl(knob.kind, p.name);
        let id = knob_id(knob.channel, knob.path);
        let mut updated = None;
        let mut select_lane = false;
        let extra_width = match (knob.kind, p.name) {
            ("kala", "law") => KALA_LAW_EXTRA_WIDTH,
            ("kit", "style") => KIT_STYLE_EXTRA_WIDTH,
            _ => 0.,
        };
        let (rect, _) = ui.allocate_exact_size(vec2(70. + extra_width, 68.), Sense::hover());
        match (knob.kind, p.name) {
            ("scanned", "tension") => spotlight(ui, SpotlightTarget::Scanned, rect),
            ("prism", "smear") => spotlight(ui, SpotlightTarget::Prisma, rect),
            _ => {}
        }
        {
            let ui = &mut ui.new_child(
                UiBuilder::new()
                    .id_salt(id)
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Center)),
            );
            if self.live_agent_draft.is_some() {
                read_only_controls(ui);
            }
            ui.spacing_mut().item_spacing = vec2(0., 1.);
            ui.spacing_mut().interact_size = vec2(12., 14.);
            ui.spacing_mut().button_padding = vec2(4., 2.);
            let (title_rect, title) = ui.allocate_exact_size(vec2(69., 20.), Sense::click());
            if knob
                .channel
                .automation(&doc.project)
                .get(knob.path)
                .is_some_and(|lane| !lane.is_empty())
            {
                ui.painter().circle_filled(
                    pos2(title_rect.right() - 3., title_rect.top() + 3.),
                    2.3,
                    NEON_BRIGHT,
                );
            }
            let mut job = egui::text::LayoutJob::simple(
                title_text.clone(),
                FontId::proportional(10.5),
                MUTED,
                title_rect.width(),
            );
            job.halign = Align::Center;
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(
                pos2(
                    title_rect.center().x,
                    title_rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                MUTED,
            );
            let info = |this: &mut Self, response: &egui::Response| {
                if response.hovered() || response.has_focus() {
                    let slot = match knob.slot {
                        Slot::Instrument => None,
                        Slot::Effect(i) => Some(i),
                        _ => return,
                    };
                    if info_view::glass::reading(knob.kind).is_some() {
                        this.rack_lens_hover(
                            response,
                            knob.channel,
                            slot,
                            knob.kind,
                            &title_text,
                            true,
                        );
                        if let Some(info) = this.hover_info.as_mut() {
                            info.tip = Some(format!(
                                "{} = {}. {}",
                                title_text,
                                match p.control {
                                    Control::Choice(choices) =>
                                        choice_at(knob.kind, choices, value),
                                    Control::Switch =>
                                        if value == 0. { "Uit" } else { "Aan" }.into(),
                                    _ => display_value(p, value),
                                },
                                help
                            ));
                        }
                        return;
                    }
                    this.note_hover(
                        response,
                        &title_text,
                        help,
                        Some("Shift stelt fijner af. Dubbelklik voor de beginwaarde."),
                    );
                }
            };
            info(self, &title);
            title.context_menu(|ui| {
                if ui.keycap("Toon automatisering").clicked() {
                    select_lane = true;
                    ui.close();
                }
                if ui.keycap("Zet terug op beginwaarde").clicked() {
                    updated = Some(p.default);
                    ui.close();
                }
            });
            match p.control {
                Control::Switch => {
                    ui.add_space(6.);
                    let r = action(ui, if value == 0. { "Uit" } else { "Aan" }, value != 0.);
                    changed_frame(ui.painter(), r.rect, 4., light);
                    if r.double_clicked() {
                        updated = Some(p.default);
                    } else if r.clicked() {
                        updated = Some(if value == 0. { 1. } else { 0. });
                    }
                    info(self, &r);
                    knob_menu(r, p, help, &mut select_lane, &mut updated);
                }
                Control::Choice(choices) => {
                    ui.add_space(6.);
                    let r = ComboBox::from_id_salt("choice")
                        .width(62. + extra_width)
                        .selected_text(
                            egui::RichText::new(choice_at(knob.kind, choices, value)).size(10.5),
                        )
                        .truncate()
                        .show_ui(ui, |ui| {
                            for (i, choice) in choices.iter().enumerate() {
                                if ui
                                    .select_keycap(
                                        i == value as usize,
                                        knob_choice(knob.kind, choice),
                                    )
                                    .clicked()
                                {
                                    updated = Some(i as f64);
                                }
                            }
                        });
                    changed_frame(ui.painter(), r.response.rect, 4., light);
                    info(self, &r.response);
                    knob_menu(r.response, p, help, &mut select_lane, &mut updated);
                }
                _ => {
                    let (dial, _) = ui.allocate_exact_size(vec2(37., 28.), Sense::hover());
                    let r = ui
                        .interact(dial, id.with("dial"), Sense::click_and_drag())
                        .on_hover_cursor(CursorIcon::ResizeVertical);
                    if r.drag_started() {
                        self.knob = Some(KnobDrag {
                            id,
                            unit: unit(p, value),
                            last_delta_y: 0.,
                            value,
                            original: value,
                        });
                    }
                    if r.dragged()
                        && let Some(drag) = self.knob.as_mut().filter(|drag| drag.id == id)
                    {
                        let delta = r.total_drag_delta().unwrap_or_default();
                        let fine = ui.input(|i| if i.modifiers.shift { 0.1 } else { 1. });
                        let previous = drag.value;
                        drag.unit = (drag.unit
                            - f64::from((delta.y - drag.last_delta_y) * fine) / 145.)
                            .clamp(0., 1.);
                        drag.last_delta_y = delta.y;
                        drag.value = value_at(p, drag.unit);
                        let next = drag.value;
                        if ui.input(|i| i.modifiers.shift) {
                            delta_at_cursor(
                                ui,
                                format!(
                                    "{}{value}",
                                    if next >= drag.original { "+" } else { "" },
                                    value = display_value(p, next - drag.original)
                                ),
                            );
                        }
                        if next != previous {
                            self.preview(doc, || {
                                let mut project = doc.project.clone();
                                knob.write(&mut project, next);
                                project
                            });
                        }
                    }
                    if r.drag_stopped() && self.knob.as_ref().is_some_and(|drag| drag.id == id) {
                        updated = self.knob.take().map(|drag| drag.value);
                    }
                    if r.clicked() {
                        r.request_focus();
                    }
                    if r.double_clicked() {
                        updated = Some(p.default);
                    } else if r.has_focus() && r.hovered() {
                        let scroll = ui.input_mut(|i| {
                            let scroll: f32 = i
                                .events
                                .iter()
                                .filter_map(|event| {
                                    if let egui::Event::MouseWheel { delta, .. } = event {
                                        Some(delta.y)
                                    } else {
                                        None
                                    }
                                })
                                .sum();
                            i.smooth_scroll_delta = Vec2::ZERO;
                            scroll
                        });
                        if scroll != 0. {
                            let step = if ui.input(|i| i.modifiers.shift) {
                                0.002
                            } else {
                                0.02
                            };
                            updated = Some(value_at(
                                p,
                                unit(p, value) + f64::from(scroll.signum()) * step,
                            ));
                        }
                    }
                    let shown = self
                        .knob
                        .as_ref()
                        .filter(|drag| drag.id == id)
                        .map_or(value, |drag| drag.value);
                    paint_rotary(ui, &r, dial.center(), 11.5, unit(p, shown) as f32);
                    changed_ring(ui.painter(), dial.center(), 11.5, light);
                    info(self, &r);
                    knob_menu(r, p, help, &mut select_lane, &mut updated);
                    let shown_value = display_value(p, shown);
                    if let Some(text) = text_field(ui, id.with("value"), &shown_value, 62., "") {
                        match parse_display_value(p, &text) {
                            Ok(value) if p.accepts(value) => updated = Some(value),
                            _ => self.error(format!(
                                "{title_text} loopt van {} tot {}.",
                                display_value(p, p.min),
                                display_value(p, p.max)
                            )),
                        }
                    }
                }
            }
        }
        if select_lane {
            self.toggle_lane(knob.channel.clone(), knob.path.into());
        }
        if let Some(next) = updated
            && (next != value || self.preview_at.is_some())
        {
            let mut project = doc.project.clone();
            knob.write(&mut project, next);
            self.edit(doc, project);
        }
    }
}

#[derive(Clone, Copy)]
enum GraphEdit {
    Paint,
    Preview,
    Commit,
}

fn knob_id(channel: &Channel, path: &str) -> Id {
    Id::unique(("parameter", channel, path))
}

pub(super) fn param_value(d: &Device, key: &str) -> f64 {
    let param = spec(&d.kind)
        .unwrap()
        .params
        .iter()
        .find(|p| p.name == key)
        .unwrap();
    d.params
        .get(key)
        .and_then(|s| s.value(param).ok())
        .unwrap_or(param.default)
}

fn write_visual_param(d: &mut Device, key: &str, value: f64) {
    let param = spec(&d.kind)
        .unwrap()
        .params
        .iter()
        .find(|p| p.name == key)
        .unwrap();
    let value = value.clamp(param.min, param.max);
    if value != param_value(d, key) {
        d.params.insert(key.into(), setting(param, value));
    }
}

fn display(ui: &mut Ui, height: f32) -> Rect {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(100.), height), Sense::hover());
    ui.painter()
        .rect(rect, 4., DARK, Stroke::new(1., LINE), StrokeKind::Inside);
    crate::theme::recessed_bevel(ui.painter(), rect, 4.);
    rect
}

fn eq_handle_x(plot: Rect, anchors: [f32; 4]) -> [f32; 4] {
    const GAP: f32 = 17.;
    let mut ordered = [0, 1, 2, 3];
    ordered.sort_by(|&a, &b| anchors[a].total_cmp(&anchors[b]));
    let mut result = anchors;
    let mut left = plot.left();
    for (i, index) in ordered.into_iter().enumerate() {
        let right = plot.right() - GAP * (3 - i) as f32;
        result[index] = anchors[index].clamp(left.min(right), right);
        left = result[index] + GAP;
    }
    result
}

fn sampler_markers(mut markers: [f64; 4], index: usize, next: f64, looping: bool) -> [f64; 4] {
    let [start, end, loop_start, loop_end] = markers;
    let gap = 0.000_001_f64.min((end - start) * 0.5);
    markers[index] = match index {
        0 => next.clamp(0., end - gap),
        1 => next.clamp(start + gap, 1.),
        2 => next.clamp(start, (loop_end - gap).max(loop_start)),
        _ => next.clamp((loop_start + gap).min(loop_end), end),
    };
    if looping && index < 2 {
        let gap = gap.min((loop_end - loop_start) * 0.5);
        markers[2] = loop_start.clamp(markers[0], markers[1] - gap);
        markers[3] = loop_end.clamp(markers[2] + gap, markers[1]);
    }
    markers
}

fn compare_legend(p: &egui::Painter, rect: Rect) {
    let anchor = rect.right_top() + vec2(-62., 7.);
    for (dx, label, ink) in [(0., "Voor", MUTED), (32., "Na", NEON)] {
        let at = anchor + vec2(dx, 0.);
        p.text(
            at,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(9.),
            ink,
        );
    }
}

fn paint_before(p: &egui::Painter, points: &[Pos2]) {
    p.add(egui::Shape::dashed_line(
        points,
        Stroke::new(1.25, MUTED),
        4.,
        3.,
    ));
}

fn delta_at_cursor(ui: &Ui, text: String) {
    if let Some(p) = ui.ctx().pointer_interact_pos() {
        let text = text.replace('.', ",");
        let g = ui
            .painter()
            .layout_no_wrap(text, FontId::proportional(11.), BONE);
        let r = Rect::from_min_size(p + vec2(12., -28.), g.size() + vec2(10., 6.));
        let p = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::unique("rack_delta"),
        ));
        p.rect(r, 4., OBSIDIAN, Stroke::new(1., LINE), StrokeKind::Inside);
        p.galley(r.min + vec2(5., 3.), g, BONE);
    }
}

fn dynamics_display(ui: &mut Ui, d: &Device, before: Option<&Device>, gr_db: Option<f32>) {
    let area = display(ui, 101.);
    let plot = Rect::from_min_max(area.min + vec2(25., 9.), area.max - vec2(67., 19.));
    let painter = ui.painter_at(area);
    let x = |db: f64| plot.left() + (plot.width() * ((db + 60.) / 72.) as f32);
    let y = |db: f64| plot.bottom() - (plot.height() * ((db + 60.) / 72.) as f32);
    for db in [-60., -30., 0.] {
        painter.hline(plot.x_range(), y(db), Stroke::new(1., SOFT_LINE));
        painter.vline(x(db), plot.y_range(), Stroke::new(1., SOFT_LINE));
        painter.text(
            pos2(plot.left() - 4., y(db)),
            Align2::RIGHT_CENTER,
            format!("{db:.0}"),
            FontId::proportional(9.),
            FAINT,
        );
    }
    painter.line_segment(
        [plot.left_bottom(), plot.right_top()],
        Stroke::new(1., LINE),
    );
    let transfer = |d: &Device| {
        let compressor = d.kind == "compressor";
        let threshold = param_value(
            d,
            if compressor {
                "threshold_db"
            } else {
                "ceiling_db"
            },
        );
        let (ratio, knee, mix, makeup) = if compressor {
            (
                param_value(d, "ratio"),
                param_value(d, "knee_db"),
                param_value(d, "mix"),
                param_value(d, "makeup_db"),
            )
        } else {
            (f64::INFINITY, 0., 1., 0.)
        };
        let points = (0..=144)
            .map(|i| {
                let input = -60. + i as f64 * 0.5;
                let over = input - threshold;
                let excess = if knee > 0. && over.abs() < knee * 0.5 {
                    (over + knee * 0.5).powi(2) / (2. * knee)
                } else {
                    over.max(0.)
                };
                let wet = 10_f64.powf((excess * (ratio.recip() - 1.) + makeup) / 20.);
                let out = input + 20. * (1. - mix + mix * wet).log10();
                pos2(
                    x(input),
                    y(if d.bypass {
                        input
                    } else {
                        out.clamp(-60., 12.)
                    }),
                )
            })
            .collect::<Vec<_>>();
        (threshold, points)
    };
    let (threshold, points) = transfer(d);
    if let Some(reference) = before {
        paint_before(&painter, &transfer(reference).1);
        compare_legend(&painter, area);
    }
    painter.vline(
        x(threshold),
        plot.y_range(),
        Stroke::new(1., MUTED.gamma_multiply(0.35)),
    );
    painter.add(egui::Shape::line(
        points,
        Stroke::new(1.7, if d.bypass { FAINT } else { NEON }),
    ));
    painter.text(
        pos2(plot.left(), area.bottom() - 4.),
        Align2::LEFT_BOTTOM,
        "In →  dB",
        FontId::proportional(9.),
        FAINT,
    );
    painter.text(
        pos2(plot.left(), area.top() + 2.),
        Align2::LEFT_TOP,
        "Uit",
        FontId::proportional(9.),
        FAINT,
    );
    let meter = Rect::from_min_max(
        pos2(area.right() - 43., plot.top()),
        pos2(area.right() - 34., plot.bottom()),
    );
    painter.rect(meter, 2., FIELD, Stroke::new(1., LINE), StrokeKind::Inside);
    if let Some(db) = gr_db.filter(|db| db.is_finite() && !d.bypass) {
        let height = meter.height() * (db.abs() / 24.).clamp(0., 1.);
        if height > 0. {
            painter.rect_filled(
                Rect::from_min_size(meter.min, vec2(meter.width(), height)),
                2.,
                NEON_BRIGHT,
            );
        }
    }
    for db in [0, 12, 24] {
        let y = meter.top() + meter.height() * (db as f32 / 24.);
        painter.text(
            pos2(meter.right() + 4., y),
            Align2::LEFT_CENTER,
            format!("{}", -db),
            FontId::proportional(9.),
            FAINT,
        );
    }
    painter.text(
        pos2(meter.center().x, area.bottom() - 4.),
        Align2::CENTER_BOTTOM,
        "Demping",
        FontId::proportional(9.),
        MUTED,
    );
}

fn knob_menu(r: egui::Response, p: &Param, help: &str, lane: &mut bool, next: &mut Option<f64>) {
    r.on_hover_text(format!(
        "{help}\nDubbelklik voor de beginwaarde · rechtsklik voor automatisering"
    ))
    .context_menu(|ui| {
        if ui.keycap("Toon automatisering").clicked() {
            *lane = true;
            ui.close();
        }
        if ui.keycap("Zet terug op beginwaarde").clicked() {
            *next = Some(p.default);
            ui.close();
        }
    });
}

fn card(ui: &mut Ui, width: f32, contents: impl FnOnce(&mut Ui)) -> Response {
    let face = Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(7)
        .inner_margin(egui::Margin::symmetric(9, 5));
    brushed_frame(ui, face, 0.5, false, |ui| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 3.;
            contents(ui)
        })
        .inner
    })
    .response
}

fn choice_at(kind: &str, choices: &[&str], value: f64) -> String {
    knob_choice(
        kind,
        choices.get(value as usize).copied().unwrap_or(choices[0]),
    )
}

pub(crate) fn knob_choice(kind: &str, choice: &str) -> String {
    use nada_core::bowl_latent::SacredTuning;
    let tuning = match choice {
        "eigen_toon" => Some(SacredTuning::EigenToon),
        "nada_yoga" => Some(SacredTuning::NadaYoga),
        "kosmisch_octaaf" => Some(SacredTuning::KosmischOctaaf),
        "klankschaal_cb" => Some(SacredTuning::KlankschaalCB),
        _ => None,
    };
    if let Some(tuning) = tuning {
        return tuning.label().into();
    }
    if kind == "bansuri"
        && let Some((_, label)) = crate::display_nl::FLUITTYPES
            .iter()
            .find(|(value, _)| *value == choice)
    {
        return (*label).into();
    }
    if kind == "kit" {
        return crate::display_nl::KIT_STYLES
            .iter()
            .find(|(slug, _)| *slug == choice)
            .map_or(choice, |(_, label)| label)
            .into();
    }
    if kind == "mondzijde"
        && let Some((_, label)) = crate::display_nl::LETTERKLANKEN
            .iter()
            .find(|(slug, _)| *slug == choice)
    {
        return (*label).into();
    }
    if kind == "symbiosis" {
        return match choice {
            "predator" => "Jager",
            "mutual" => "Meezinger",
            "parasite" => "Meelifter",
            _ => choice,
        }
        .into();
    }
    if kind == "erosion" {
        return match choice {
            "rust" => "Roest",
            "frost" => "Vorst",
            "wind" => "Wind",
            "moss" => "Mos",
            _ => choice,
        }
        .into();
    }
    if kind == "kala" {
        if let Some((_, label)) = crate::display_nl::TEGENSTEM_CHOICES
            .iter()
            .find(|(slug, _)| *slug == choice)
        {
            return (*label).into();
        }
        let word = match choice {
            "cycle" => "Kringloop",
            "weave" => "Vlechtwerk",
            "drop" => "Stuiterstenen",
            "swarm" => "Zwerm",
            "mycelium" => "Wortelnet",
            "skin" => "Vel",
            "wood" => "Hout",
            "bronze" => "Brons",
            "obsidian" => "Obsidiaan",
            "water" => "Water",
            "ice" => "IJs",
            "clay" => "Klei",
            "tabla" => "Handtrom",
            other => other,
        };
        return word.into();
    }
    pretty(choice)
}

pub(super) fn pretty(text: &str) -> String {
    if let Some(r) = info_view::glass::reading(text) {
        return r.name.to_owned();
    }
    match text {
        "sub808" => return "Sub-808".into(),
        "drum_clip" => return "Drumpieken".into(),
        "guitar" => return "Gitaar".into(),
        "texture" => return "Textuur".into(),
        "drums" => return "Slagwerk".into(),
        "saturation" => return "Verzadiging".into(),
        "modulation" => return "Modulatie".into(),
        "width" => return "Breedte".into(),
        "bansuri" => return crate::display_nl::BAMBOEFLUIT.into(),
        "shakuhachi" => return "Donkere fluit".into(),
        "enhancer" => return "Klankverrijking".into(),
        "sa_pa" => return "Kwint".into(),
        "sa_ma" => return "Kwart".into(),
        "sa_ni" => return "Septiem".into(),
        "facgce_maj9" => return "Open zwevend akkoord".into(),
        "None" => return "Geen instrument".into(),
        "reverb" => return "Nagalm".into(),
        "delay" => return "Echo".into(),
        "lowpass" => return "Laagdoorlaat".into(),
        "highpass" => return "Hoogdoorlaat".into(),
        "bandpass" => return "Banddoorlaat".into(),
        "sine" => return "Sinus".into(),
        "saw" => return "Zaagtand".into(),
        "square" => return "Blokgolf".into(),
        "triangle" => return "Driehoek".into(),
        _ => {}
    }
    human_label(text)
}
fn has_deep_automation(
    doc: &Document,
    channel: &Channel,
    path: &str,
    device: &Device,
    primary: &[&str],
) -> bool {
    let Some(spec) = spec(&device.kind) else {
        return false;
    };
    let automation = channel.automation(&doc.project);
    spec.params.iter().any(|p| {
        !primary.contains(&p.name)
            && automation
                .get(&format!("{path}.{}", p.name))
                .is_some_and(|lane| !lane.is_empty())
    })
}

fn display_value(param: &Param, value: f64) -> String {
    let value = value * display_scale(param);
    let decimals = if param.is_discrete() || value.abs() >= 100. {
        0
    } else if value.abs() >= 1. {
        2
    } else {
        3
    };
    let value = format!("{value:.decimals$}");
    let value = if decimals > 0 {
        value.trim_end_matches('0').trim_end_matches('.')
    } else {
        value.as_str()
    };
    with_display_unit(param, value)
}

fn display_scale(param: &Param) -> f64 {
    if param.unit == "%" && param.max == 1. {
        100.
    } else {
        1.
    }
}

fn display_suffix(param: &Param) -> &str {
    match param.unit {
        "fraction" | "ratio" | "balance" | "voices" | "group" | "bands" | "root" | "root ID"
        | "position" | "warp" | "tone" | "Q" => "",
        "semitones" => "st",
        "octaves" => "oct",
        "beats" => "tel",
        "degrees" => "°",
        unit => unit,
    }
}

fn with_display_unit(param: &Param, value: &str) -> String {
    match display_suffix(param) {
        "" => value.into(),
        suffix @ ("°" | "%") => format!("{value}{suffix}"),
        suffix => format!("{value} {suffix}"),
    }
}

fn parse_display_value(param: &Param, text: &str) -> Result<f64, std::num::ParseFloatError> {
    let text = text.trim();
    text.strip_suffix(display_suffix(param))
        .unwrap_or(text)
        .trim_end()
        .parse::<f64>()
        .map(|value| value / display_scale(param))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kantelglas_tilt_displays_and_accepts_degrees() {
        let glass = nada_core::devices::spec("kantelglas").unwrap();
        let param = |name| glass.params.iter().find(|p| p.name == name).unwrap();
        let tilt = param("tilt_deg");
        assert_eq!(display_value(tilt, 18.), "18°");
        assert_eq!(parse_display_value(tilt, "18°"), Ok(18.));
        assert_eq!(parse_display_value(tilt, "18"), Ok(18.));
        assert_eq!(display_value(param("root"), 23.), "23");
        assert_eq!(display_value(param("side"), 1.), "1");
        assert_eq!(knob_label_nl(glass.name, "root"), "E8-ster");
        assert_eq!(knob_choice(glass.name, "nada_yoga"), "Reine klank");
    }

    #[test]
    fn bass_rack_exposes_four_dutch_controls_and_edits_normalized_percentages() {
        let sub = spec("sub808").unwrap();
        assert_eq!(
            sub.params
                .iter()
                .map(|p| knob_label_nl(sub.name, p.name))
                .collect::<Vec<_>>(),
            ["Glijden", "Klap", "Korrel", "Lengte"]
        );
        let grit = sub.params.iter().find(|p| p.name == "grit").unwrap();
        assert_eq!(display_value(grit, 0.35), "35%");
        assert_eq!(parse_display_value(grit, "35%"), Ok(0.35));
        assert_eq!(knob_choice("kit", "fluister_groove"), "Fluister-Groove");
        assert_eq!(knob_choice("kala", "vrij"), "Vrij");
    }

    fn eq() -> Device {
        Device {
            kind: "eq".into(),
            ..Device::default()
        }
    }

    #[test]
    fn default_eq_is_flat_across_the_plot() {
        let eq = EqResponse::new(&eq());
        for hz in [20., 100., 1000., 5000., 20000.] {
            assert!(eq.db(hz).abs() < 1e-9);
        }
    }

    #[test]
    fn bell_reaches_its_gain_at_the_center() {
        let mut d = eq();
        d.params.insert("mid_db".into(), Setting::Number(6.));
        d.params.insert("mid_q".into(), Setting::Number(3.));
        let eq = EqResponse::new(&d);
        assert!((eq.db(1000.) - 6.).abs() < 1e-5);
        assert!(eq.db(2000.) < 1.);
    }

    #[test]
    fn cuts_are_three_db_down_at_their_corner() {
        for (name, hz) in [("low_cut_hz", 100.), ("high_cut_hz", 12000.)] {
            let mut d = eq();
            d.params.insert(name.into(), Setting::Number(hz));
            assert!((EqResponse::new(&d).db(hz) + 3.01).abs() < 0.01);
        }
    }

    #[test]
    fn primary_params_exist_without_duplicates_and_compact_devices_stay_open() {
        for s in specs() {
            let d = Device {
                kind: s.name.into(),
                ..Device::default()
            };
            if let Some(primary) = primary_params(&d) {
                let mut seen = BTreeSet::new();
                for name in primary {
                    assert!(
                        s.params.iter().any(|p| p.name == *name),
                        "{} primary param `{name}` not found in spec",
                        s.name
                    );
                    assert!(
                        seen.insert(*name),
                        "duplicate primary param `{name}` in {}",
                        s.name
                    );
                }
                assert!(
                    primary.len() < s.params.len(),
                    "{} has Deep disclosure with no extra params",
                    s.name
                );
            } else if matches!(
                s.name,
                "memory"
                    | "gravity"
                    | "erosion"
                    | "mirror"
                    | "symbiosis"
                    | "filter"
                    | "saturation"
                    | "modulation"
                    | "limiter"
                    | "width"
            ) {
                assert!(s.params.len() <= 6);
            }
        }
        // Delay switches between time_beats and time_ms according to sync.
        let mut delay = Device {
            kind: "delay".into(),
            ..Device::default()
        };
        assert!(primary_params(&delay).unwrap().contains(&"time_beats"));
        delay.params.insert("sync".into(), Setting::Switch(false));
        assert!(primary_params(&delay).unwrap().contains(&"time_ms"));
    }
}
