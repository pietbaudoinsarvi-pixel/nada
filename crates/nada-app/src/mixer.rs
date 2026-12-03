//! The mixer console and the compact gain and pan controls for track headers.
//!
//! Nothing here touches the studio: `draw_mixer` returns what the hand did as `MixerAction`s and
//! the caller sends them to `preview` (while dragging) or `edit` (once, on release).
use crate::live_glow::{GlowTarget, MixerControl};
use crate::theme::Keycap;
use crate::{
    model::{Channel, add_track, unique},
    theme::*,
};
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Rect, Response, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use nada_core::{Project, project::Bus};
use std::collections::HashMap;

/// The fader's lowest position. The project stores it as this gain; the console shows −∞.
pub const FADER_FLOOR_DB: f32 = -96.;
pub const FADER_TOP_DB: f32 = 6.;
pub const STRIP_WIDTH: f32 = 96.;
pub const FADER_HEIGHT: f32 = 160.;
const MIN_FADER_HEIGHT: f32 = 96.;
const CONSOLE_BOTTOM_ROOM: f32 = 8.;

/// Fader travel as (gain in dB, position) pairs, linear in dB between them.
/// Half the travel covers −12 to +6 dB; the rest falls smoothly to −60 dB and then to the floor.
const TAPER: [(f32, f32); 8] = [
    (FADER_FLOOR_DB, 0.),
    (-60., 0.04),
    (-48., 0.1),
    (-24., 0.3),
    (-12., 0.5),
    (-6., 0.65),
    (0., 0.8),
    (FADER_TOP_DB, 1.),
];
const SCALE: [(f32, &str); 7] = [
    (6., "+6"),
    (0., "0"),
    (-6., "−6"),
    (-12., "−12"),
    (-24., "−24"),
    (-48., "−48"),
    (FADER_FLOOR_DB, "−∞"),
];

pub fn gain_db_to_norm(gain_db: f32) -> f32 {
    let db = gain_db.clamp(FADER_FLOOR_DB, FADER_TOP_DB);
    let i = TAPER[1..TAPER.len() - 1].partition_point(|(edge, _)| *edge <= db);
    let ((db0, n0), (db1, n1)) = (TAPER[i], TAPER[i + 1]);
    n0 + (db - db0) / (db1 - db0) * (n1 - n0)
}

pub fn norm_to_gain_db(norm: f32) -> f32 {
    let n = norm.clamp(0., 1.);
    let i = TAPER[1..TAPER.len() - 1].partition_point(|(_, edge)| *edge <= n);
    let ((db0, n0), (db1, n1)) = (TAPER[i], TAPER[i + 1]);
    db0 + (n - n0) / (n1 - n0) * (db1 - db0)
}

fn gain_text(gain_db: f32) -> String {
    if gain_db <= FADER_FLOOR_DB {
        return "−∞ dB".into();
    }
    let tenths = (gain_db * 10.).round() / 10.;
    match tenths {
        t if t > 0. => format!("+{t:.1} dB"),
        t if t < 0. => format!("−{:.1} dB", -t),
        _ => "0.0 dB".into(),
    }
}

fn pan_text(pan: f32) -> String {
    let percent = (pan * 100.).round() as i32;
    match percent {
        0 => "C".into(),
        p if p < 0 => format!("L{}", -p),
        p => format!("R{p}"),
    }
}

fn level_db(amplitude: f32) -> f32 {
    20. * amplitude.max(1e-6).log10()
}

const HOLD_SECONDS: f32 = 1.5;
const FALL_DB_PER_SECOND: f32 = 20.;
const RMS_SECONDS: f32 = 0.12;
const CLIP_LEVEL: f32 = 0.999;
const SILENCE: f32 = 1e-5;

/// What one channel's meter shows, as linear amplitudes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeterLevel {
    pub peak: [f32; 2],
    pub hold: [f32; 2],
    pub rms: [f32; 2],
    pub clipped: bool,
    held_for: [f32; 2],
}

/// Meter ballistics for every channel: a peak that rises at once and falls in dB, a peak hold
/// that waits before it falls, a smoothed RMS, and a clip light that stays on until cleared.
#[derive(Default)]
pub struct MixerMeterState {
    channels: HashMap<String, MeterLevel>,
}

/// The name a channel's meter goes by. Tracks and returns may share a name, so the kind is in it.
pub fn meter_key(channel: &Channel) -> String {
    match channel {
        Channel::Track(name) => format!("track/{name}"),
        Channel::Return(name) => format!("return/{name}"),
        Channel::Master => "master".into(),
    }
}

impl MixerMeterState {
    fn retain_channels(&mut self, project: &Project) {
        self.channels.retain(|key, _| match key.split_once('/') {
            Some(("track", name)) => project.tracks.contains_key(name),
            Some(("return", name)) => project.returns.contains_key(name),
            _ => key == "master",
        });
    }

    /// Feed the newest block levels of `channel` (see `meter_key`) and move time on by `dt` seconds.
    pub fn update(&mut self, channel: &str, peaks: [f32; 2], rms: [f32; 2], dt: f32) {
        if !self.channels.contains_key(channel) {
            self.channels.insert(channel.into(), MeterLevel::default());
        }
        let meter = self.channels.get_mut(channel).unwrap();
        let dt = dt.max(0.);
        let fall = 10f32.powf(-FALL_DB_PER_SECOND * dt / 20.);
        let follow = 1. - (-dt / RMS_SECONDS).exp();
        let heard = |level: f32| if level.is_finite() { level.abs() } else { 0. };
        let settle = |level: f32| if level < SILENCE { 0. } else { level };
        for side in 0..2 {
            let peak = heard(peaks[side]);
            meter.peak[side] = settle(peak.max(meter.peak[side] * fall));
            if peak >= meter.hold[side] {
                meter.hold[side] = peak;
                meter.held_for[side] = 0.;
            } else {
                meter.held_for[side] += dt;
                if meter.held_for[side] > HOLD_SECONDS {
                    meter.hold[side] = settle((meter.hold[side] * fall).max(meter.peak[side]));
                }
            }
            meter.rms[side] =
                settle(meter.rms[side] + (heard(rms[side]) - meter.rms[side]) * follow);
            meter.clipped |= peak >= CLIP_LEVEL;
        }
    }

    pub fn clear_clip(&mut self, channel: &str) {
        if let Some(meter) = self.channels.get_mut(channel) {
            meter.clipped = false;
        }
    }

    pub fn level(&self, channel: &str) -> MeterLevel {
        self.channels.get(channel).copied().unwrap_or_default()
    }

    /// True while any meter still has something to fall from, so the caller keeps repainting.
    pub fn moving(&self) -> bool {
        self.channels
            .values()
            .any(|m| m.peak != [0.; 2] || m.hold != [0.; 2] || m.rms != [0.; 2])
    }
}

/// One gesture on the console. Sends name the track first, then the return.
#[derive(Clone, Debug, PartialEq)]
pub enum MixerAction {
    PreviewGain(Channel, f32),
    CommitGain(Channel, f32),
    PreviewPan(Channel, f32),
    CommitPan(Channel, f32),
    PreviewSend(String, String, f32),
    CommitSend(String, String, f32),
    ToggleMute(Channel),
    ToggleSolo(Channel),
    ToggleArm(String),
    SelectTrack(String),
    OpenRichting(String),
    SelectChannel(Channel),
    AddReturn,
    AddTrack,
}

impl MixerAction {
    /// A drag still in flight: hear it through `preview`, do not write it yet.
    pub fn is_preview(&self) -> bool {
        matches!(
            self,
            Self::PreviewGain(..) | Self::PreviewPan(..) | Self::PreviewSend(..)
        )
    }

    /// Write this action into `project`. False for arming and selecting, which live in the studio.
    pub fn apply(&self, project: &mut Project) -> bool {
        // A dragged value is exact to two decimals; keep the file free of float noise.
        let tidy = |value: f32| (f64::from(value) * 100.).round() / 100.;
        let has = |project: &Project, channel: &Channel| {
            channel.track(project).is_some() || channel.bus(project).is_some()
        };
        match self {
            Self::PreviewGain(channel, db) | Self::CommitGain(channel, db)
                if has(project, channel) =>
            {
                let mix = channel.mixer(project);
                channel.mix(project, (tidy(*db), mix.1, mix.2, mix.3));
            }
            Self::PreviewPan(channel, pan) | Self::CommitPan(channel, pan)
                if has(project, channel) =>
            {
                let mix = channel.mixer(project);
                channel.mix(project, (mix.0, tidy(*pan), mix.2, mix.3));
            }
            Self::PreviewSend(track, to, db) | Self::CommitSend(track, to, db)
                if project.returns.contains_key(to) =>
            {
                let Some(track) = project.tracks.get_mut(track) else {
                    return false;
                };
                track.sends.insert(to.clone(), tidy(*db));
            }
            Self::ToggleMute(channel) if has(project, channel) => {
                let mix = channel.mixer(project);
                channel.mix(project, (mix.0, mix.1, !mix.2, mix.3));
            }
            Self::ToggleSolo(channel) if has(project, channel) => {
                let mix = channel.mixer(project);
                channel.mix(project, (mix.0, mix.1, mix.2, !mix.3));
            }
            Self::AddTrack => {
                add_track(project, "audio", None);
            }
            Self::AddReturn => {
                let name = unique("return", |n| project.returns.contains_key(n));
                project.returns.insert(name.clone(), Bus::default());
                if !project.return_order.is_empty() {
                    project.return_order.push(name);
                }
            }
            _ => return false,
        }
        true
    }
}

/// What a draggable control reports this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragEdit {
    None,
    Preview(f32),
    Commit(f32),
}

/// How a control lays its value along its travel.
struct Travel {
    to_unit: fn(f32) -> f32,
    from_unit: fn(f32) -> f32,
    /// What a double-click returns to.
    rest: f32,
    /// Pointer distance for the whole range.
    pixels: f32,
}

const GAIN: Travel = Travel {
    to_unit: gain_db_to_norm,
    from_unit: |unit| (norm_to_gain_db(unit) * 10.).round() / 10.,
    rest: 0.,
    pixels: FADER_HEIGHT,
};
const PAN: Travel = Travel {
    to_unit: |pan| (pan.clamp(-1., 1.) + 1.) / 2.,
    from_unit: |unit| ((unit * 2. - 1.) * 100.).round() / 100.,
    rest: 0.,
    pixels: 145.,
};

/// Run one drag gesture on `response` and return the value to show with what happened.
/// The position in flight lives in egui's memory under the response's id, so a drag keeps its
/// place while the project still holds the value from before it. Shift moves ten times finer.
fn drag(
    ui: &Ui,
    response: &Response,
    value: f32,
    travel: &Travel,
    sideways: bool,
) -> (f32, DragEdit) {
    let id = response.id.with("drag");
    if response.double_clicked() {
        ui.data_mut(|d| d.remove::<f32>(id));
        return (travel.rest, DragEdit::Commit(travel.rest));
    }
    if response.drag_started() {
        ui.data_mut(|d| d.insert_temp(id, (travel.to_unit)(value)));
    }
    let Some(unit) = ui.data(|d| d.get_temp::<f32>(id)) else {
        return (value, DragEdit::None);
    };
    if response.dragged() {
        // The first frame of a drag carries everything since the press.
        let delta = if response.drag_started() {
            response.total_drag_delta().unwrap_or_default()
        } else {
            response.drag_delta()
        };
        let moved = if sideways { delta.x } else { 0. } - delta.y;
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.1
        } else {
            1.
        };
        let unit = (unit + moved * fine / travel.pixels).clamp(0., 1.);
        ui.data_mut(|d| d.insert_temp(id, unit));
        let next = (travel.from_unit)(unit);
        (next, DragEdit::Preview(next))
    } else {
        ui.data_mut(|d| d.remove::<f32>(id));
        if response.drag_stopped() {
            let next = (travel.from_unit)(unit);
            (next, DragEdit::Commit(next))
        } else {
            (value, DragEdit::None)
        }
    }
}

/// A rotary dial. `from` is where the lit arc starts: 0 for a level, 0.5 for a pan.
fn dial(ui: &Ui, rect: Rect, unit: f32, from: f32, active: bool) {
    let p = ui.painter();
    let center = rect.center();
    let r = rect.width().min(rect.height()) / 2. - 2.;
    let point = |t: f32, radius: f32| {
        let angle = (135. + t * 270.).to_radians();
        center + vec2(radius * angle.cos(), radius * angle.sin())
    };
    p.circle_filled(center, r, FIELD);
    p.circle_stroke(center, r, Stroke::new(1.0_f32, LINE));
    let arc = |a: f32, b: f32, color| {
        let points = (0..=24)
            .map(|i| point(a + (b - a) * i as f32 / 24., r + 1.5))
            .collect();
        p.add(egui::Shape::line(points, Stroke::new(1.5_f32, color)));
    };
    arc(0., 1., LINE);
    arc(from, unit, if active { GOLD } else { SAFFRON });
    p.line_segment(
        [point(unit, r * 0.3), point(unit, r - 1.5)],
        Stroke::new(1.5_f32, BONE),
    );
}

/// A compact gain pill for a track header: drag sideways or up and down, Shift for fine,
/// double-click for 0 dB.
pub fn inline_gain_drag(ui: &mut Ui, gain_db: f32) -> DragEdit {
    inline_gain_with_light(ui, gain_db, 0.)
}

pub(crate) fn inline_gain_with_light(ui: &mut Ui, gain_db: f32, light: f32) -> DragEdit {
    let (rect, response) = ui.allocate_exact_size(vec2(56., 18.), Sense::click_and_drag());
    let (shown, edit) = drag(ui, &response, gain_db, &GAIN, true);
    let active = response.hovered() || response.dragged();
    let p = ui.painter();
    p.rect_filled(rect, 9., FIELD);
    let lit = Rect::from_min_max(
        rect.min,
        pos2(
            rect.left() + rect.width() * gain_db_to_norm(shown),
            rect.bottom(),
        ),
    );
    p.with_clip_rect(lit)
        .rect_filled(rect, 9., SAFFRON.gamma_multiply(0.3));
    p.rect_stroke(
        rect,
        9.,
        Stroke::new(1.0_f32, if active { SAFFRON } else { LINE }),
        StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        gain_text(shown),
        FontId::proportional(11.),
        BONE,
    );
    changed_frame(p, rect, 9., light);
    response
        .on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Niveau · sleep, houd Shift vast voor fijnregeling, dubbelklik voor 0 dB");
    edit
}

pub(crate) fn pan_gesture(ui: &Ui, response: &Response, pan: f32) -> (f32, DragEdit) {
    drag(ui, response, pan, &PAN, true)
}

/// A compact pan dial for a track header: drag, Shift for fine, double-click to centre.
pub fn inline_pan_knob(ui: &mut Ui, pan: f32) -> DragEdit {
    inline_pan_with_light(ui, pan, 0.)
}

pub(crate) fn inline_pan_with_light(ui: &mut Ui, pan: f32, light: f32) -> DragEdit {
    let (rect, response) = ui.allocate_exact_size(vec2(18., 18.), Sense::click_and_drag());
    let (shown, edit) = drag(ui, &response, pan, &PAN, true);
    dial(
        ui,
        rect,
        (PAN.to_unit)(shown),
        0.5,
        response.hovered() || response.dragged(),
    );
    changed_ring(ui.painter(), rect.center(), 7., light);
    response
        .on_hover_cursor(CursorIcon::ResizeVertical)
        .on_hover_text(format!(
            "Links/rechts {} · sleep, houd Shift vast voor fijnregeling, dubbelklik voor midden",
            pan_text(shown)
        ));
    edit
}

/// The console: every track in order, the returns, and the master on the right.
/// Feed `meters` from the audio thread's levels before calling; a click on a meter clears its
/// clip light here.
pub fn draw_mixer(
    ui: &mut Ui,
    project: &Project,
    meters: &mut MixerMeterState,
    selected: Option<&Channel>,
    armed: Option<&str>,
) -> Vec<MixerAction> {
    draw_mixer_with_info(
        ui,
        project,
        MixerView {
            placement: Some(project),
            selected,
            armed,
            lights: ControlLights::default(),
            read_only: false,
        },
        meters,
        &mut None,
    )
}

pub(crate) struct MixerView<'a> {
    pub placement: Option<&'a Project>,
    pub selected: Option<&'a Channel>,
    pub armed: Option<&'a str>,
    pub lights: ControlLights<'a>,
    pub read_only: bool,
}

pub(crate) fn draw_mixer_with_info(
    ui: &mut Ui,
    project: &Project,
    view: MixerView<'_>,
    meters: &mut MixerMeterState,
    info: &mut Option<crate::info_view::HoverInfo>,
) -> Vec<MixerAction> {
    meters.retain_channels(project);
    let mut actions = Vec::new();
    let returns: Vec<&String> = project.ordered_returns().collect();
    let send_rows = returns.len().div_ceil(SENDS_PER_ROW);
    // Keep the dB readout visible as the space for the console changes.
    let fader_height = (ui.available_height() - strip_height(send_rows, 0.) - CONSOLE_BOTTOM_ROOM)
        .clamp(MIN_FADER_HEIGHT, FADER_HEIGHT);
    let height = strip_height(send_rows, fader_height);
    let mut console = Console {
        project,
        view,
        meters,
        returns: &returns,
        send_rows,
        fader_height,
        actions: &mut actions,
        info,
    };
    ScrollArea::both()
        .id_salt("mixer")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4., 0.);
            ui.horizontal_top(|ui| {
                ui.add_space(8.);
                for name in &project.order {
                    if project.tracks.contains_key(name) {
                        let color = track_color(name);
                        console.strip(ui, &Channel::Track(name.clone()), color, STRIP_WIDTH);
                    }
                }
                if add_column(ui, "+ Spoor", height) {
                    console.actions.push(MixerAction::AddTrack);
                }
                divider(ui, height);
                for name in &returns {
                    console.strip(ui, &Channel::Return((*name).clone()), FAINT, STRIP_WIDTH);
                }
                if add_column(ui, "+ Retour", height) {
                    console.actions.push(MixerAction::AddReturn);
                }
                divider(ui, height);
                console.strip(ui, &Channel::Master, GOLD, STRIP_WIDTH + 20.);
                ui.add_space(8.);
            });
        });
    if meters.moving() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    actions
}

const SENDS_PER_ROW: usize = 3;
const SEND_ROW: f32 = 38.;
const TOP: f32 = 9.;
const NAME: f32 = 22.;
const BADGE: f32 = 18.;
const PAN_ROW: f32 = 46.;
const BUTTONS: f32 = 30.;
const READOUT: f32 = 24.;
/// Room above and below the fader's travel for half the cap.
const CAP: f32 = 7.;

pub(crate) fn compact_console_height(project: &Project) -> f32 {
    let send_rows = project.ordered_returns().count().div_ceil(SENDS_PER_ROW);
    strip_height(send_rows, MIN_FADER_HEIGHT) + CONSOLE_BOTTOM_ROOM
}

fn strip_height(send_rows: usize, fader_height: f32) -> f32 {
    TOP + NAME
        + BADGE
        + send_rows as f32 * SEND_ROW
        + PAN_ROW
        + BUTTONS
        + fader_height
        + 2. * CAP
        + READOUT
}

fn divider(ui: &mut Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(13., height), Sense::hover());
    ui.painter().line_segment(
        [rect.center_top(), rect.center_bottom()],
        Stroke::new(1.0_f32, LINE),
    );
}

fn add_column(ui: &mut Ui, text: &str, height: f32) -> bool {
    ui.allocate_ui_with_layout(vec2(72., height), Layout::top_down(Align::Center), |ui| {
        ui.set_min_height(height);
        ui.add_space(TOP);
        action(ui, text, false).clicked()
    })
    .inner
}

struct Console<'a> {
    project: &'a Project,
    view: MixerView<'a>,
    meters: &'a mut MixerMeterState,
    returns: &'a [&'a String],
    send_rows: usize,
    fader_height: f32,
    actions: &'a mut Vec<MixerAction>,
    info: &'a mut Option<crate::info_view::HoverInfo>,
}

impl Console<'_> {
    fn info(&mut self, response: &egui::Response, title: &str, body: &str, tip: Option<&str>) {
        crate::info_view::HoverInfo::record(self.info, response, title, body, tip);
    }

    fn strip(&mut self, ui: &mut Ui, channel: &Channel, color: Color32, width: f32) {
        let (gain, pan, mute, solo) = channel.mixer(self.project);
        let (rect, _) = ui.allocate_exact_size(
            vec2(width, strip_height(self.send_rows, self.fader_height)),
            Sense::hover(),
        );
        let id = Id::unique(("mixer", channel));
        // The strip is laid out by hand, in a child that leaves the console's own cursor alone.
        let ui = &mut ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        ui.spacing_mut().button_padding = vec2(4., 2.);
        let chosen = self.view.selected == Some(channel);
        let p = ui.painter().clone();
        p.rect_filled(rect, 6., if chosen { RAISED } else { PANEL });
        p.rect_stroke(
            rect,
            6.,
            Stroke::new(1.0_f32, if chosen { SAFFRON } else { SOFT_LINE }),
            StrokeKind::Inside,
        );
        p.rect_filled(
            Rect::from_min_size(rect.min + vec2(8., 4.), vec2(width - 16., 3.)),
            1.5,
            color,
        );
        if let Channel::Track(name) = channel {
            let light = self.view.lights.level(|| GlowTarget::Track(name.clone()));
            changed_frame(&p, rect, 6., light);
        }
        let mut top = rect.top() + TOP;
        let mut row = |height: f32| {
            let row = Rect::from_min_size(pos2(rect.left() + 8., top), vec2(width - 16., height));
            top += height;
            row
        };

        let name_row = row(NAME);
        let name = ui.put(
            name_row,
            egui::Label::new(
                strong(crate::display_nl::human_label(channel.name()), 13.).color(
                    if *channel == Channel::Master {
                        GOLD
                    } else {
                        BONE
                    },
                ),
            )
            .truncate()
            .sense(Sense::click()),
        );
        crate::tutorial::track_strip(ui, channel.name(), name.rect);
        if name.clicked() {
            match channel {
                Channel::Track(track) => self.actions.push(MixerAction::SelectTrack(track.clone())),
                _ => self
                    .actions
                    .push(MixerAction::SelectChannel(channel.clone())),
            }
        }
        let badge = match channel {
            Channel::Track(_) => channel
                .track(self.project)
                .map_or("Audio", crate::display_nl::instrument_badge),
            Channel::Return(_) => "Retour",
            Channel::Master => "Uitvoer",
        };
        p.text(
            row(BADGE).center_top(),
            Align2::CENTER_TOP,
            badge,
            FontId::proportional(10.5),
            color,
        );

        if self.view.read_only {
            read_only_controls(ui);
        }
        let sends = row(self.send_rows as f32 * SEND_ROW);
        if let Channel::Track(track) = channel {
            self.sends(ui, id, sends, track);
        }

        let pan_row = row(PAN_ROW);
        let track = self
            .view
            .placement
            .and_then(|project| channel.track(project));
        let pan = track.map_or(pan, |track| track.pan);
        let x = pan_row.center().x;
        if let Some(track) = track {
            let at = pos2(x + 17., pan_row.top() + 15.);
            let rect = Rect::from_center_size(at, vec2(24., 24.));
            let (puck, gesture) =
                crate::spatial_ui::puck(ui, rect, id.with("richting"), track.space, pan as f32);
            let light = self
                .view
                .lights
                .level(|| GlowTarget::Field(channel.name().into()));
            changed_ring(&p, rect.center(), rect.width() * 0.5, light);
            match gesture {
                DragEdit::Preview(v) => self
                    .actions
                    .push(MixerAction::PreviewPan(channel.clone(), v)),
                DragEdit::Commit(v) => self
                    .actions
                    .push(MixerAction::CommitPan(channel.clone(), v)),
                DragEdit::None => {}
            }
            p.text(
                pos2(at.x, pan_row.top() + 31.),
                Align2::CENTER_TOP,
                "Richting",
                FontId::proportional(9.5),
                MUTED,
            );
            if channel.name() == "vloeibare_snaar" {
                crate::tutorial::spotlight(ui, crate::SpotlightTarget::RichtingPuck, puck.rect);
            }
            crate::info_view::HoverInfo::richting(self.info, &puck, channel);
            if puck.clicked() {
                self.actions
                    .push(MixerAction::OpenRichting(channel.name().into()));
            }
        }
        let spatial = track.is_some_and(|t| t.space.is_some());
        let knob = Rect::from_center_size(
            pos2(
                x - if track.is_some() { 16. } else { 0. },
                pan_row.top() + 15.,
            ),
            vec2(30., 30.),
        );
        let response = ui
            .interact(
                knob,
                id.with("pan"),
                if spatial {
                    Sense::hover()
                } else {
                    Sense::click_and_drag()
                },
            )
            .on_hover_cursor(if spatial {
                CursorIcon::Default
            } else {
                CursorIcon::ResizeVertical
            });
        let (shown, edit) = drag(
            ui,
            &response,
            if spatial { 0. } else { pan as f32 },
            &PAN,
            false,
        );
        let active = response.hovered() || response.dragged();
        dial(ui, knob, (PAN.to_unit)(shown), 0.5, active);
        changed_ring(
            &p,
            knob.center(),
            knob.width() * 0.5 - 2.,
            self.view.lights.mixer(channel, MixerControl::Pan),
        );
        p.text(
            pos2(knob.center().x, knob.bottom() + 1.),
            Align2::CENTER_TOP,
            pan_text(shown),
            FontId::proportional(10.),
            if active { BONE } else { MUTED },
        );
        if spatial {
            crate::info_view::HoverInfo::richting(self.info, &response, channel);
        } else {
            self.info(
                &response,
                "Links/rechts",
                "Geef het spoor meer plek links of rechts in het stereobeeld.",
                Some("Shift voor fijnregeling. Dubbelklik voor midden."),
            );
        }
        response.on_hover_text(if spatial {
            "Richting plaatst dit spoor. Klik op de puck om het te verplaatsen."
        } else {
            "Links/rechts · sleep, houd Shift vast voor fijnregeling, dubbelklik voor midden"
        });
        match edit {
            DragEdit::Preview(v) => self
                .actions
                .push(MixerAction::PreviewPan(channel.clone(), v)),
            DragEdit::Commit(v) => self
                .actions
                .push(MixerAction::CommitPan(channel.clone(), v)),
            DragEdit::None => {}
        }

        self.buttons(ui, row(BUTTONS), channel, mute, solo);

        let zone = row(self.fader_height + 2. * CAP);
        let travel = Rect::from_min_max(
            pos2(zone.left(), zone.top() + CAP),
            pos2(zone.right(), zone.bottom() - CAP),
        );
        let bar = if *channel == Channel::Master { 9. } else { 6. };
        let meter = Rect::from_min_max(
            pos2(travel.right() - 2. * bar - 2., travel.top()),
            travel.max,
        );
        let fader = Rect::from_min_max(
            pos2(travel.left() + 28., zone.top()),
            pos2(meter.left() - 8., zone.bottom()),
        );
        let y = |db: f32| travel.bottom() - gain_db_to_norm(db) * travel.height();
        for (db, text) in SCALE {
            let bright = db == 0.;
            p.text(
                pos2(travel.left() + 20., y(db)),
                Align2::RIGHT_CENTER,
                text,
                FontId::proportional(9.5),
                if bright { MUTED } else { FAINT },
            );
            p.line_segment(
                [
                    pos2(travel.left() + 23., y(db)),
                    pos2(travel.left() + 27., y(db)),
                ],
                Stroke::new(1.0_f32, if bright { MUTED } else { LINE }),
            );
        }

        let response = ui
            .interact(fader, id.with("gain"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeVertical);
        if channel.name() == "warme_bas" {
            crate::tutorial::spotlight(ui, crate::SpotlightTarget::MixerFader, fader);
        }
        let gain_travel = Travel {
            pixels: self.fader_height,
            ..GAIN
        };
        let (shown, edit) = drag(ui, &response, gain as f32, &gain_travel, false);
        let active = response.hovered() || response.dragged();
        let x = fader.center().x;
        let rail = Rect::from_min_max(pos2(x - 2., travel.top()), pos2(x + 2., travel.bottom()));
        p.rect_filled(rail, 2., FIELD);
        p.rect_filled(
            Rect::from_min_max(pos2(x - 2., y(shown)), rail.max),
            2.,
            SAFFRON.gamma_multiply(if mute { 0.25 } else { 0.6 }),
        );
        let cap = Rect::from_center_size(pos2(x, y(shown)), vec2(24., 2. * CAP - 2.));
        p.rect_filled(cap, 3., if active { LINE } else { RAISED });
        p.rect_stroke(
            cap,
            3.,
            Stroke::new(1.0_f32, if active { SAFFRON } else { LINE }),
            StrokeKind::Inside,
        );
        p.line_segment(
            [
                cap.left_center() + vec2(3., 0.),
                cap.right_center() - vec2(3., 0.),
            ],
            Stroke::new(1.5_f32, if active { GOLD } else { BONE }),
        );
        changed_frame(
            &p,
            cap.expand(1.7),
            3.,
            self.view.lights.mixer(channel, MixerControl::Gain),
        );
        self.info(&response, "Fader", "Bepaal hoeveel van dit spoor je in de mix hoort. Zet belangrijke gebaren iets naar voren.", Some("Shift voor fijnregeling. Dubbelklik voor 0 dB."));
        response.on_hover_text(
            "Niveau · sleep, houd Shift vast voor fijnregeling, dubbelklik voor 0 dB",
        );
        match edit {
            DragEdit::Preview(v) => self
                .actions
                .push(MixerAction::PreviewGain(channel.clone(), v)),
            DragEdit::Commit(v) => self
                .actions
                .push(MixerAction::CommitGain(channel.clone(), v)),
            DragEdit::None => {}
        }

        self.meter(ui, id, meter, bar, channel, y);
        p.text(
            row(READOUT).center(),
            Align2::CENTER_CENTER,
            gain_text(shown),
            FontId::proportional(11.5),
            if active { GOLD } else { BONE },
        );
    }

    fn sends(&mut self, ui: &Ui, id: Id, area: Rect, track: &str) {
        let Some(sends) = self.project.tracks.get(track).map(|t| &t.sends) else {
            return;
        };
        let area = area.expand2(vec2(8., 0.));
        let columns = self.returns.len().clamp(1, SENDS_PER_ROW);
        let cell = area.width() / columns as f32;
        for (i, to) in self.returns.iter().enumerate() {
            let corner =
                area.min + vec2((i % columns) as f32 * cell, (i / columns) as f32 * SEND_ROW);
            let knob = Rect::from_center_size(corner + vec2(cell / 2., 11.), vec2(22., 22.));
            let response = ui
                .interact(knob, id.with(("send", to)), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeVertical);
            let sent = sends.get(*to).map_or(FADER_FLOOR_DB, |db| *db as f32);
            let (shown, edit) = drag(ui, &response, sent, &GAIN, false);
            let active = response.hovered() || response.dragged();
            dial(ui, knob, gain_db_to_norm(shown), 0., active);
            let light = self.view.lights.level(|| GlowTarget::Mixer {
                track: crate::live_glow::channel_key(&Channel::Track(track.into())).into_owned(),
                control: MixerControl::Send((*to).clone()),
            });
            changed_ring(ui.painter(), knob.center(), knob.width() * 0.5 - 2., light);
            let color = if active { BONE } else { FAINT };
            let mut label = egui::text::LayoutJob::simple_singleline(
                (*to).clone(),
                FontId::proportional(9.5),
                color,
            );
            label.wrap = egui::text::TextWrapping::truncate_at_width(cell);
            let p = ui.painter();
            let galley = p.layout_job(label);
            let label_top = pos2(knob.center().x - galley.size().x * 0.5, knob.bottom());
            p.galley(label_top, galley, color);
            self.info(
                &response,
                "Naar effect",
                "Stuur een deel van dit spoor naar een gedeeld effect, zoals een ruimte of echo.",
                Some("Shift voor fijnregeling."),
            );
            response.on_hover_text(format!(
                "Stuur naar {to} · {} · sleep, houd Shift vast voor fijnregeling, dubbelklik voor 0 dB",
                gain_text(shown)
            ));
            let (track, to) = (track.to_owned(), (*to).clone());
            match edit {
                DragEdit::Preview(v) => self.actions.push(MixerAction::PreviewSend(track, to, v)),
                DragEdit::Commit(v) => self.actions.push(MixerAction::CommitSend(track, to, v)),
                DragEdit::None => {}
            }
        }
    }

    fn buttons(&mut self, ui: &mut Ui, row: Rect, channel: &Channel, mute: bool, solo: bool) {
        let armed =
            matches!(channel, Channel::Track(name) if self.view.armed == Some(name.as_str()));
        let all = [
            ("M", "Demp", mute, MixerAction::ToggleMute(channel.clone())),
            ("S", "Solo", solo, MixerAction::ToggleSolo(channel.clone())),
            (
                "R",
                "Neem op dit spoor op",
                armed,
                MixerAction::ToggleArm(channel.name().into()),
            ),
        ];
        let shown = match channel {
            Channel::Track(_) => 3,
            Channel::Return(_) => 2,
            Channel::Master => 1,
        };
        let mut left = row.center().x - (shown as f32 * 27. - 3.) / 2.;
        for (text, hint, on, action) in all.into_iter().take(shown) {
            let rect = Rect::from_min_size(pos2(left, row.top()), vec2(24., 22.));
            left += 27.;
            // The look of `theme::action`, at one size for every letter.
            let button = Keycap::new(strong(text, 12.).color(if on { GOLD } else { BONE }))
                .min_size(rect.size())
                .selected(on);
            let response = ui.put(rect, button).on_hover_text(hint);
            let light = match &action {
                MixerAction::ToggleMute(_) => self.view.lights.mixer(channel, MixerControl::Mute),
                MixerAction::ToggleSolo(_) => self.view.lights.mixer(channel, MixerControl::Solo),
                _ => 0.,
            };
            changed_frame(ui.painter(), response.rect, 4., light);
            let body = match text {
                "M" => "Maak dit spoor stil en luister wat de rest zelf draagt.",
                "S" => "Hoor dit spoor zonder de andere, tenzij je die ook solo zet.",
                _ => "Laat een nieuwe opname naar dit spoor gaan.",
            };
            self.info(&response, hint, body, None);
            if response.clicked() {
                self.actions.push(action);
            }
        }
    }

    /// Two bars on the fader's own scale: RMS inside the peak, a hold line above, and a clip
    /// light on top that a click puts out.
    fn meter(
        &mut self,
        ui: &Ui,
        id: Id,
        rect: Rect,
        bar: f32,
        channel: &Channel,
        y: impl Fn(f32) -> f32,
    ) {
        let key = meter_key(channel);
        let light =
            Rect::from_min_max(rect.min - vec2(0., 6.), pos2(rect.right(), rect.top() - 2.));
        let response = ui.interact(rect.union(light), id.with("meter"), Sense::click());
        if response.clicked() {
            self.meters.clear_clip(&key);
        }
        let level = self.meters.level(&key);
        let p = ui.painter();
        p.rect_filled(light, 1., if level.clipped { CLIP } else { DARK });
        for side in 0..2 {
            let left = rect.left() + side as f32 * (bar + 2.);
            let fill = |amplitude: f32, color| {
                if amplitude > 0. {
                    let top = y(level_db(amplitude)).max(rect.top());
                    p.rect_filled(
                        Rect::from_min_max(pos2(left, top), pos2(left + bar, rect.bottom())),
                        1.,
                        color,
                    );
                }
            };
            p.rect_filled(
                Rect::from_min_max(pos2(left, rect.top()), pos2(left + bar, rect.bottom())),
                1.,
                DARK,
            );
            if level.peak[side] > 1. {
                let over = Rect::from_min_max(
                    pos2(left, y(level_db(level.peak[side])).max(rect.top())),
                    pos2(left + bar, y(0.)),
                );
                p.rect_filled(over, 1., CLIP);
            }
            fill(level.peak[side].min(1.), GOLD);
            fill(level.rms[side].min(level.peak[side]).min(1.), SAFFRON);
            if level.hold[side] > 0. {
                let top = y(level_db(level.hold[side])).max(rect.top());
                p.line_segment(
                    [pos2(left, top), pos2(left + bar, top)],
                    Stroke::new(
                        1.5_f32,
                        if level.hold[side] >= CLIP_LEVEL {
                            CLIP
                        } else {
                            BONE
                        },
                    ),
                );
            }
        }
        let loudest = |sides: [f32; 2]| level_db(sides[0].max(sides[1]));
        response.on_hover_text(format!(
            "Piek {:.1} dBFS · RMS {:.1} dBFS{}",
            loudest(level.hold),
            loudest(level.rms),
            if level.clipped {
                " · overstuurd · klik om het lampje te wissen"
            } else {
                ""
            }
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::project::Track;

    #[test]
    fn the_taper_returns_every_gain_it_is_given() {
        for db in [0., -6., -60., 6., -12., -24., -48., -3.3, -30., -75., 4.5] {
            let back = norm_to_gain_db(gain_db_to_norm(db));
            assert!((back - db).abs() < 1e-3, "{db} dB came back as {back}");
        }
        assert_eq!(gain_db_to_norm(6.), 1.);
        assert_eq!(gain_db_to_norm(0.), 0.8);
        assert_eq!(gain_db_to_norm(FADER_FLOOR_DB), 0.);
        assert_eq!(norm_to_gain_db(0.), FADER_FLOOR_DB);
        assert_eq!(norm_to_gain_db(1.), FADER_TOP_DB);
    }

    #[test]
    fn the_taper_rises_all_the_way_and_is_finest_near_unity() {
        let mut last = -1.;
        for step in 0..=1020 {
            let norm = gain_db_to_norm(FADER_FLOOR_DB + step as f32 * 0.1);
            assert!(norm > last || step == 0 && norm == 0.);
            last = norm;
        }
        assert_eq!(gain_db_to_norm(-200.), 0.);
        assert_eq!(gain_db_to_norm(24.), 1.);
        assert_eq!(norm_to_gain_db(-1.), FADER_FLOOR_DB);
        assert_eq!(norm_to_gain_db(2.), FADER_TOP_DB);
        // −12..+6 dB takes half the travel, the 36 dB below −60 only a sliver.
        assert!((gain_db_to_norm(6.) - gain_db_to_norm(-12.) - 0.5).abs() < 1e-6);
        assert!(gain_db_to_norm(-60.) < 0.05);
    }

    #[test]
    fn readouts_read_like_a_console() {
        assert_eq!(gain_text(0.), "0.0 dB");
        assert_eq!(gain_text(-0.04), "0.0 dB");
        assert_eq!(gain_text(-7.), "−7.0 dB");
        assert_eq!(gain_text(2.5), "+2.5 dB");
        assert_eq!(gain_text(FADER_FLOOR_DB), "−∞ dB");
        assert_eq!(pan_text(0.), "C");
        assert_eq!(pan_text(-0.32), "L32");
        assert_eq!(pan_text(1.), "R100");
    }

    #[test]
    fn a_peak_holds_then_falls_in_decibels() {
        let mut meters = MixerMeterState::default();
        meters.update("track/a", [0.5, 0.25], [0.; 2], 0.01);
        assert_eq!(meters.level("track/a").hold, [0.5, 0.25]);
        // Silence for most of the hold time: the bar falls, the hold line stays.
        for _ in 0..140 {
            meters.update("track/a", [0.; 2], [0.; 2], 0.01);
        }
        let level = meters.level("track/a");
        assert_eq!(level.hold, [0.5, 0.25]);
        assert!(level.peak[0] < 0.5 * 0.05);
        // One more second: 1.4 s + 1.0 s is 0.9 s past the hold, so about 18 dB down.
        for _ in 0..100 {
            meters.update("track/a", [0.; 2], [0.; 2], 0.01);
        }
        let fallen = level_db(meters.level("track/a").hold[0]) - level_db(0.5);
        assert!((-18.5..=-17.5).contains(&fallen), "fell {fallen} dB");
        // A louder peak takes the hold at once and starts the wait again.
        meters.update("track/a", [0.8, 0.], [0.; 2], 0.01);
        assert_eq!(meters.level("track/a").hold[0], 0.8);
        // 1.5 s of hold and 100 dB of fall later, the meter is at rest.
        for _ in 0..700 {
            meters.update("track/a", [0.; 2], [0.; 2], 0.01);
        }
        assert_eq!(meters.level("track/a").hold, [0.; 2]);
        assert!(!meters.moving());
    }

    #[test]
    fn the_peak_never_reads_below_the_signal() {
        let mut meters = MixerMeterState::default();
        meters.update("master", [1.0, 1.0], [0.; 2], 0.02);
        meters.update("master", [0.3, 0.9], [0.; 2], 0.02);
        let level = meters.level("master");
        assert!(level.peak[0] >= 0.3 && level.peak[0] < 1.);
        assert!(level.peak[1] >= 0.9);
        meters.update("master", [f32::NAN, -0.4], [f32::INFINITY, 0.], 0.02);
        let level = meters.level("master");
        assert!(level.peak.iter().chain(&level.rms).all(|v| v.is_finite()));
        assert!(level.peak[1] >= 0.4);
    }

    #[test]
    fn rms_follows_smoothly() {
        let mut meters = MixerMeterState::default();
        meters.update("master", [0.5; 2], [0.4; 2], 0.01);
        let first = meters.level("master").rms[0];
        assert!(first > 0. && first < 0.1);
        for _ in 0..100 {
            meters.update("master", [0.5; 2], [0.4; 2], 0.01);
        }
        assert!((meters.level("master").rms[0] - 0.4).abs() < 1e-3);
    }

    #[test]
    fn a_clip_stays_lit_until_cleared() {
        let mut meters = MixerMeterState::default();
        meters.update("track/a", [0.998, 0.5], [0.; 2], 0.01);
        assert!(!meters.level("track/a").clipped);
        meters.update("track/a", [0.2, 0.999], [0.; 2], 0.01);
        assert!(meters.level("track/a").clipped);
        for _ in 0..1000 {
            meters.update("track/a", [0.; 2], [0.; 2], 0.01);
        }
        assert!(meters.level("track/a").clipped);
        meters.update("track/b", [0.1; 2], [0.; 2], 0.01);
        meters.clear_clip("track/b");
        assert!(meters.level("track/a").clipped);
        meters.clear_clip("track/a");
        assert!(!meters.level("track/a").clipped);
        meters.clear_clip("nobody");
    }

    #[test]
    fn the_console_stops_repainting_when_a_metered_channel_disappears() {
        let mut meters = MixerMeterState::default();
        for key in ["track/old", "return/old"] {
            meters.update(key, [1.; 2], [0.8; 2], 0.02);
        }
        assert!(meters.moving());
        frames(0., false, vec![vec![]], &mut meters);
        assert!(meters.channels.is_empty());
        assert!(!meters.moving());
    }

    #[test]
    fn meter_names_keep_tracks_and_returns_apart() {
        assert_ne!(
            meter_key(&Channel::Track("space".into())),
            meter_key(&Channel::Return("space".into()))
        );
        assert_eq!(meter_key(&Channel::Master), "master");
    }

    fn project() -> Project {
        let mut project = Project::default();
        add_track(&mut project, "keys", None);
        project.returns.insert("space".into(), Bus::default());
        project
    }

    #[test]
    fn actions_write_tidy_values_into_the_project() {
        let mut p = project();
        let keys = Channel::Track("keys".into());
        assert!(MixerAction::CommitGain(keys.clone(), -7.1).apply(&mut p));
        assert!(MixerAction::PreviewPan(keys.clone(), 0.33).apply(&mut p));
        assert!(MixerAction::CommitSend("keys".into(), "space".into(), -12.3).apply(&mut p));
        assert!(MixerAction::ToggleMute(keys.clone()).apply(&mut p));
        assert!(MixerAction::ToggleSolo(Channel::Return("space".into())).apply(&mut p));
        assert!(MixerAction::CommitGain(Channel::Master, 1.5).apply(&mut p));
        let track = &p.tracks["keys"];
        assert_eq!((track.gain_db, track.pan), (-7.1, 0.33));
        assert_eq!(track.sends["space"], -12.3);
        assert!(track.mute && !track.solo);
        assert!(p.returns["space"].solo);
        assert_eq!(p.master.gain_db, 1.5);
        assert!(MixerAction::PreviewGain(keys.clone(), 0.).is_preview());
        assert!(!MixerAction::CommitGain(keys, 0.).is_preview());
    }

    #[test]
    fn actions_on_what_is_gone_or_not_in_the_project_change_nothing() {
        let mut p = project();
        let before = p.clone();
        for action in [
            MixerAction::CommitGain(Channel::Track("gone".into()), -3.),
            MixerAction::CommitPan(Channel::Return("gone".into()), 0.5),
            MixerAction::CommitSend("keys".into(), "gone".into(), 0.),
            MixerAction::CommitSend("gone".into(), "space".into(), 0.),
            MixerAction::ToggleMute(Channel::Track("gone".into())),
            MixerAction::ToggleArm("keys".into()),
            MixerAction::SelectTrack("keys".into()),
        ] {
            assert!(!action.apply(&mut p), "{action:?}");
        }
        assert_eq!(p, before);
    }

    #[test]
    fn adding_keeps_names_unique_and_returns_in_order() {
        let mut p = project();
        p.return_order = vec!["space".into()];
        assert!(MixerAction::AddReturn.apply(&mut p));
        assert!(MixerAction::AddReturn.apply(&mut p));
        assert_eq!(p.return_order, ["space", "return", "return-2"]);
        assert!(MixerAction::AddTrack.apply(&mut p));
        assert_eq!(p.order, ["keys", "audio"]);
        assert_eq!(p.tracks["audio"], Track::default());
    }

    /// Draw the console headless, once per list of pointer events, on a project with a track
    /// at `gain` dB, a return and a send.
    fn frames(
        gain: f64,
        shift: bool,
        events: Vec<Vec<egui::Event>>,
        meters: &mut MixerMeterState,
    ) -> Vec<MixerAction> {
        let mut p = project();
        let track = p.tracks.get_mut("keys").unwrap();
        track.gain_db = gain;
        track.sends.insert("space".into(), -6.);
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        let mut held = shift.then_some(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
        for mut events in events {
            events.splice(0..0, held.take());
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 600.))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let keys = Channel::Track("keys".into());
                        actions.extend(draw_mixer(ui, &p, meters, Some(&keys), Some("keys")));
                    });
            });
            output.textures_delta.clear();
        }
        actions
    }

    fn press(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A point on the first strip's fader, `down` of the travel from the top. The strip starts
    /// 8 px in and its rows 8 px further; the fader's column is 43 px into the row.
    fn on_fader(down: f32) -> egui::Pos2 {
        let travel_top = strip_height(1, FADER_HEIGHT) - READOUT - CAP - FADER_HEIGHT;
        pos2(8. + 8. + 43., travel_top + down * FADER_HEIGHT)
    }

    fn drag_fader(shift: bool, meters: &mut MixerMeterState) -> Vec<MixerAction> {
        // From unity, 0.2 of the travel down, 24 px further down.
        let (grab, end) = (on_fader(0.2), on_fader(0.35));
        frames(
            0.,
            shift,
            vec![
                vec![egui::Event::PointerMoved(grab)],
                vec![press(grab, true)],
                vec![egui::Event::PointerMoved(grab + vec2(0., 20.))],
                vec![egui::Event::PointerMoved(end)],
                vec![press(end, false)],
                vec![],
            ],
            meters,
        )
    }

    #[test]
    fn the_console_draws_and_a_fader_drag_previews_then_commits_once() {
        let mut meters = MixerMeterState::default();
        meters.update("track/keys", [1.2, 0.4], [0.3, 0.2], 0.016);
        meters.update("master", [0.5; 2], [0.2; 2], 0.016);
        assert_eq!(frames(0., false, vec![vec![], vec![]], &mut meters), []);

        let keys = Channel::Track("keys".into());
        let actions = drag_fader(false, &mut meters);
        assert!(actions.len() >= 2, "{actions:?}");
        let (last, previews) = actions.split_last().unwrap();
        assert!(
            previews
                .iter()
                .all(|a| matches!(a, MixerAction::PreviewGain(c, _) if *c == keys))
        );
        assert_eq!(*last, MixerAction::CommitGain(keys.clone(), -6.));

        // With Shift the same 24 px move a tenth as far: 0.015 of the travel, 0.6 dB.
        let fine = drag_fader(true, &mut meters);
        assert_eq!(fine.last(), Some(&MixerAction::CommitGain(keys, -0.6)));
    }

    #[test]
    fn a_double_click_on_the_fader_returns_it_to_unity() {
        let at = on_fader(0.5);
        let click = || [vec![press(at, true)], vec![press(at, false)]];
        let mut events = vec![vec![egui::Event::PointerMoved(at)]];
        events.extend(click());
        let mut meters = MixerMeterState::default();
        assert_eq!(frames(-7., false, events.clone(), &mut meters), []);
        events.extend(click());
        assert_eq!(
            frames(-7., false, events, &mut meters),
            [MixerAction::CommitGain(Channel::Track("keys".into()), 0.)]
        );
    }

    #[test]
    fn a_click_on_the_meter_puts_out_the_clip_light() {
        let mut meters = MixerMeterState::default();
        meters.update("track/keys", [1.2, 0.4], [0.; 2], 0.016);
        meters.update("master", [1.; 2], [0.; 2], 0.016);
        // The meter is the last 14 px of the strip's row, beside the fader.
        let at = pos2(8. + 8. + 73., on_fader(0.5).y);
        let events = vec![
            vec![egui::Event::PointerMoved(at)],
            vec![press(at, true)],
            vec![press(at, false)],
        ];
        assert_eq!(frames(0., false, events, &mut meters), []);
        assert!(!meters.level("track/keys").clipped);
        assert!(meters.level("master").clipped);
    }
}
