use super::*;
use crate::model::{device, pitch_name, unique};
use eframe::egui::{
    Align, ComboBox, CursorIcon, FontId, Frame, Id, Layout, Rect, ScrollArea, Sense, Stroke,
    UiBuilder, pos2, vec2,
};
use nada_core::{
    devices::{Control, Param, Scale, spec, specs},
    project::{Device, Pad, Setting},
};

pub struct KnobDrag {
    id: Id,
    unit: f64,
    last_delta_y: f32,
    value: f64,
}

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
}

impl Knob<'_> {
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
        Control::Choice(choices) => Setting::Choice(choices[value as usize].into()),
        _ => Setting::Number(value),
    }
}

impl Studio {
    pub fn devices_panel(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let Some(channel) = self
            .track
            .clone()
            .filter(|ch| ch.track(&doc.project).is_some() || ch.bus(&doc.project).is_some())
        else {
            frame(INK, 20, 18).show(ui, |ui| {
                ui.label(strong("Select a track", 18.));
                ui.add_space(5.);
                ui.label(small("Choose a track to shape its instrument and effects."));
            });
            return;
        };
        frame(INK, 13, 6).show(ui, |ui| {
            ScrollArea::both()
                .id_salt("device_chain")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.;
                        if let Some(track) = channel.track(&doc.project) {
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
    }

    fn instrument(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        instrument: Option<&Device>,
    ) {
        let kind = instrument.map_or("None", |d| d.kind.as_str());
        let count = spec(kind).map_or(0, |s| s.params.len());
        let columns = count.clamp(3, 8);
        let width = (columns as f32 * 74.).max(248.);
        card(ui, width, |ui| {
            ui.set_min_width(width);
            ui.horizontal(|ui| {
                ui.label(label("INSTRUMENT"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ComboBox::from_id_salt(("instrument", channel))
                        .width(107.)
                        .selected_text(pretty(kind))
                        .show_ui(ui, |ui| {
                            let track = channel.track(&doc.project).unwrap();
                            let has_notes = track.clips.iter().any(|c| matches!(c, Clip::Notes(_)));
                            if ui
                                .add_enabled(
                                    !has_notes,
                                    egui::Button::new("No instrument").frame(false),
                                )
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
                                        egui::Button::selectable(s.name == kind, pretty(s.name)),
                                    )
                                    .on_disabled_hover_text("Make a sound first.")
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
                });
            });
            if let Some(d) = instrument {
                if d.sound.is_some() {
                    self.sound_selector(ui, doc, channel, None, d.sound.as_deref().unwrap_or(""));
                }
                self.knobs(ui, doc, channel, Slot::Instrument, d, "instrument", columns);
                if d.kind == "drums" {
                    self.drum_pads(ui, doc, channel, d);
                }
            } else {
                ui.label(small("Plays audio clips"));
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
            ui.label(small("Sound"));
            ComboBox::from_id_salt(("rack_sound", channel, pad))
                .selected_text(if current.is_empty() {
                    "Choose sound"
                } else {
                    current
                })
                .width(109.)
                .show_ui(ui, |ui| {
                    for name in doc.project.sounds.keys() {
                        if ui.selectable_label(name == current, name).clicked() {
                            let mut project = doc.project.clone();
                            let d = channel
                                .track_mut(&mut project)
                                .unwrap()
                                .instrument
                                .as_mut()
                                .unwrap();
                            if let Some(key) = pad {
                                d.pads.entry(key.into()).or_default().sound = name.clone();
                            } else {
                                d.sound = Some(name.clone());
                            }
                            self.edit(doc, project);
                        }
                    }
                });
        });
    }

    fn drum_pads(&mut self, ui: &mut Ui, doc: &Arc<Document>, channel: &Channel, d: &Device) {
        let id = ui.scope_id().with(("drum_pad", channel));
        let mut pitch = ui.data(|data| data.get_temp::<u8>(id)).unwrap_or_else(|| {
            d.pads
                .keys()
                .next()
                .and_then(|p| p.parse().ok())
                .unwrap_or(36)
        });
        ui.horizontal(|ui| {
            ui.label(label("PAD"));
            ui.add(egui::DragValue::new(&mut pitch).range(0..=127));
            ui.data_mut(|data| data.insert_temp(id, pitch));
            ui.label(small(pitch_name(pitch)));
            ComboBox::from_id_salt("mapped_pads")
                .selected_text("Mapped pads")
                .show_ui(ui, |ui| {
                    for key in d.pads.keys() {
                        if let Ok(n) = key.parse::<u8>()
                            && ui
                                .button(format!("{} · {}", pitch_name(n), d.pads[key].sound))
                                .clicked()
                        {
                            pitch = n;
                            ui.data_mut(|data| data.insert_temp(id, n));
                            ui.close();
                        }
                    }
                });
        });
        let key = pitch.to_string();
        let pad = d.pads.get(&key);
        self.sound_selector(ui, doc, channel, Some(&key), pad.map_or("", |p| &p.sound));
        if let Some(pad) = pad {
            ui.horizontal(|ui| {
                for param in spec("pad").unwrap().params {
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
                        },
                        value,
                    );
                }
            });
        }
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
        let count = spec(&effect.kind).map_or(0, |s| s.params.len());
        let cols = count.clamp(3, 5);
        let width = cols as f32 * 74.;
        card(ui, width, |ui| {
            ui.set_min_width(width);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(label(pretty(&effect.kind).to_uppercase()));
                    ui.label(strong(pretty(name), 16.));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.menu_button("•••", |ui| {
                        let list = channel.fx(&doc.project);
                        for (label, target) in [
                            ("Move left", i.checked_sub(1)),
                            ("Move right", (i + 1 < list.len()).then_some(i + 1)),
                        ] {
                            if let Some(to) = target
                                && ui.button(label).clicked()
                            {
                                let mut project = doc.project.clone();
                                channel.fx_mut(&mut project).swap(i, to);
                                self.edit(doc, project);
                                ui.close();
                            }
                        }
                        if ui.button("Remove effect").clicked() {
                            let mut project = doc.project.clone();
                            channel.fx_mut(&mut project).remove(i);
                            channel
                                .automation_mut(&mut project)
                                .retain(|key, _| !key.starts_with(&format!("fx.{name}.")));
                            self.edit(doc, project);
                            ui.close();
                        }
                    });
                    if action(
                        ui,
                        if effect.bypass { "Bypassed" } else { "On" },
                        !effect.bypass,
                    )
                    .on_hover_text("Toggle effect bypass")
                    .clicked()
                    {
                        let mut project = doc.project.clone();
                        channel.fx_mut(&mut project)[i].bypass = !effect.bypass;
                        self.edit(doc, project);
                    }
                });
            });
            self.knobs(
                ui,
                doc,
                channel,
                Slot::Effect(i),
                effect,
                &format!("fx.{name}"),
                cols,
            );
        });
    }

    fn add_effect(&mut self, ui: &mut Ui, doc: &Arc<Document>, channel: &Channel) {
        ui.menu_button("+ Effect", |ui| {
            for s in specs().iter().filter(|s| s.is_effect()) {
                if ui.button(pretty(s.name)).clicked() {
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
    }

    fn sends(&mut self, ui: &mut Ui, doc: &Arc<Document>, channel: &Channel) {
        card(ui, 160., |ui| {
            ui.label(label("RETURNS"));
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
                        },
                        *value,
                    );
                    ui.label(small(name));
                    if ui
                        .small_button("×")
                        .on_hover_text("Disconnect send")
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
            ui.menu_button("+ Send", |ui| {
                for name in doc
                    .project
                    .returns
                    .keys()
                    .filter(|name| !track.sends.contains_key(*name))
                {
                    if ui.button(name).clicked() {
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
    ) {
        let Some(spec) = spec(&device.kind) else {
            return;
        };
        ui.add_space(5.);
        for row in spec.params.chunks(cols) {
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
                        },
                        value,
                    );
                }
            });
        }
    }

    fn knob(&mut self, ui: &mut Ui, doc: &Arc<Document>, knob: Knob<'_>, value: f64) {
        let p = knob.param;
        let id = Id::unique(("parameter", knob.channel, knob.path));
        let mut updated = None;
        let mut select_lane = false;
        let (rect, _) = ui.allocate_exact_size(vec2(70., 62.), Sense::hover());
        {
            let ui = &mut ui.new_child(
                UiBuilder::new()
                    .id_salt(id)
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Center)),
            );
            ui.spacing_mut().item_spacing = vec2(0., 1.);
            ui.spacing_mut().interact_size = vec2(12., 14.);
            ui.spacing_mut().button_padding = vec2(4., 2.);
            let (title_rect, title) = ui.allocate_exact_size(vec2(69., 20.), Sense::click());
            let mut job = egui::text::LayoutJob::simple(
                param_name(p),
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
            let title = title.on_hover_text(p.description);
            title.context_menu(|ui| {
                if ui.button("Show automation").clicked() {
                    select_lane = true;
                    ui.close();
                }
                if ui.button("Reset to default").clicked() {
                    updated = Some(p.default);
                    ui.close();
                }
            });
            match p.control {
                Control::Switch => {
                    ui.add_space(6.);
                    let r = action(ui, if value == 0. { "Off" } else { "On" }, value != 0.);
                    if r.double_clicked() {
                        updated = Some(p.default);
                    } else if r.clicked() {
                        updated = Some(if value == 0. { 1. } else { 0. });
                    }
                    knob_menu(r, p, &mut select_lane, &mut updated);
                }
                Control::Choice(choices) => {
                    ui.add_space(6.);
                    let r = ComboBox::from_id_salt("choice")
                        .width(62.)
                        .selected_text(
                            egui::RichText::new(pretty(choices[value as usize])).size(10.5),
                        )
                        .truncate()
                        .show_ui(ui, |ui| {
                            for (i, choice) in choices.iter().enumerate() {
                                if ui
                                    .selectable_label(i == value as usize, pretty(choice))
                                    .clicked()
                                {
                                    updated = Some(i as f64);
                                }
                            }
                        });
                    knob_menu(r.response, p, &mut select_lane, &mut updated);
                }
                _ => {
                    let (dial, _) = ui.allocate_exact_size(vec2(37., 22.), Sense::hover());
                    let r = ui
                        .interact(dial, id.with("dial"), Sense::click_and_drag())
                        .on_hover_cursor(CursorIcon::ResizeVertical);
                    if r.drag_started() {
                        self.knob = Some(KnobDrag {
                            id,
                            unit: unit(p, value),
                            last_delta_y: 0.,
                            value,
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
                    dial_painter(ui, dial, unit(p, shown), r.hovered() || r.dragged());
                    knob_menu(r, p, &mut select_lane, &mut updated);
                    let shown_value = display_value(p, shown);
                    if let Some(text) = text_field(ui, id.with("value"), &shown_value, 62., "") {
                        let value = text.split_whitespace().next().unwrap_or("").parse::<f64>();
                        match value {
                            Ok(value) if p.accepts(value) => updated = Some(value),
                            _ => self.error(format!(
                                "{} accepts {} to {} {}.",
                                p.name, p.min, p.max, p.unit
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

fn knob_menu(r: egui::Response, p: &Param, lane: &mut bool, next: &mut Option<f64>) {
    r.on_hover_text(format!(
        "{}\nDouble-click to reset · right-click for automation",
        p.description
    ))
    .context_menu(|ui| {
        if ui.button("Show automation").clicked() {
            *lane = true;
            ui.close();
        }
        if ui.button("Reset to default").clicked() {
            *next = Some(p.default);
            ui.close();
        }
    });
}

fn dial_painter(ui: &Ui, rect: Rect, amount: f64, active: bool) {
    let p = ui.painter();
    let center = rect.center();
    let r = 10.5;
    let point = |t: f32, radius: f32| {
        let angle = (135. + t * 270.) * std::f32::consts::PI / 180.;
        center + vec2(radius * angle.cos(), radius * angle.sin())
    };
    p.circle_filled(center, r, FIELD);
    p.circle_stroke(center, r, Stroke::new(1.0_f32, LINE));
    let arc = |fraction, color| {
        let points = (0..=24)
            .map(|i| point(i as f32 / 24. * fraction, r + 2.))
            .collect();
        p.add(egui::Shape::line(points, Stroke::new(1.6_f32, color)));
    };
    arc(1., LINE);
    let amount = amount as f32;
    arc(amount, if active { GOLD } else { SAFFRON });
    p.line_segment(
        [point(amount, 3.5), point(amount, 9.)],
        Stroke::new(1.5_f32, BONE),
    );
}

fn card<R>(ui: &mut Ui, width: f32, contents: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(7)
        .inner_margin(egui::Margin::symmetric(9, 5))
        .show(ui, |ui| {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 3.;
                contents(ui)
            })
            .inner
        })
        .inner
}

fn pretty(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    first.to_ascii_uppercase().to_string() + &chars.as_str().replace('_', " ")
}
fn param_name(p: &Param) -> String {
    for suffix in [
        "_hz",
        "_db",
        "_ms",
        "_s",
        "_semitones",
        "_cents",
        "_octaves",
        "_beats",
    ] {
        if let Some(name) = p.name.strip_suffix(suffix) {
            return pretty(name);
        }
    }
    pretty(p.name)
}
fn display_value(param: &Param, value: f64) -> String {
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
    match param.unit {
        "fraction" | "ratio" | "balance" | "voices" | "group" => value.into(),
        "semitones" => format!("{value} st"),
        "octaves" => format!("{value} oct"),
        _ => format!("{value} {}", param.unit),
    }
}
