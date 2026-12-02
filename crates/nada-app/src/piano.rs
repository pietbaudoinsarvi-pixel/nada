mod voice;

use super::*;
use crate::model::{pitch_name, pitch_scale};
use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, pos2,
};
use nada_core::{
    human_feel::{FeelPreset, humanize_clip},
    motif_mirror::{MotifOp, transform_clip_bounded},
    nada_yoga::{MelodicDir, ShrutiResolver, parse_tonic_pc},
};

use nada_core::pocket::{PocketFeel, RollDivision, apply_drum_pocket, write_hihat_roll};
use nada_core::samaveda::{SamavikaraOp, apply_samavikara_project};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineShape {
    Orbit,
    Motif(MotifOp),
    Voice(SamavikaraOp),
}

impl LineShape {
    fn label(self) -> &'static str {
        match self {
            Self::Orbit => "Tijdskristal",
            Self::Motif(op) => op.label_nl(),
            Self::Voice(op) => op.label_nl(),
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        match label {
            "Vorm lijn" => return Some(Self::Motif(MotifOp::Mirror)),
            "Stemvormen" => return Some(Self::Voice(SamavikaraOp::Vikarsana)),
            _ => {}
        }
        MotifOp::ALL
            .into_iter()
            .map(Self::Motif)
            .chain([Self::Orbit])
            .chain(SamavikaraOp::ALL.into_iter().map(Self::Voice))
            .find(|shape| shape.label() == label)
    }

    fn apply(
        self,
        project: &mut Project,
        track: &str,
        index: usize,
    ) -> Result<(String, Option<nada_core::orbit_rhythm::OrbitReport>), String> {
        let op = match self {
            Self::Orbit => {
                let bar = project.beats_per_bar();
                let part = project.tracks.get_mut(track).ok_or("Kies een spoor.")?;
                let Some(Clip::Notes(line)) = part.clips.get_mut(index) else {
                    return Err("Kies een notenclip.".into());
                };
                let report = nada_core::orbit_rhythm::transform_clip_for_instrument(
                    line,
                    bar,
                    project.tempo_bpm,
                    Default::default(),
                    part.instrument.as_ref(),
                )?;
                project.validate()?;
                return Ok((
                    "Tijdskristal volgt de tonen van je lijn.".into(),
                    Some(report),
                ));
            }
            Self::Voice(op) => {
                return apply_samavikara_project(project, track, Some(index), op)
                    .map(|s| (s, None));
            }
            Self::Motif(op) => op,
        };
        let clips = &mut project
            .tracks
            .get_mut(track)
            .ok_or("Kies een spoor.")?
            .clips;
        let Some(Clip::Notes(source)) = clips.get(index) else {
            return Err("Kies een notenclip.".into());
        };
        let cap = clips
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, clip)| crate::model::clip_range(clip).0)
            .filter(|start| *start >= source.start_beats)
            .map(|start| start - source.start_beats)
            .min_by(f64::total_cmp);
        if op == MotifOp::DoubleBreath && cap.is_some_and(|cap| cap <= source.length_beats) {
            return Err(
                "Er is geen ruimte om de lijn te rekken. Schuif de volgende clip op.".into(),
            );
        }
        let mut shaped = source.clone();
        let summary = transform_clip_bounded(&mut shaped, op, cap)?;
        clips[index] = Clip::Notes(shaped);
        project.validate()?;
        Ok((summary, None))
    }
}

struct LineGhost {
    source: std::sync::Weak<Document>,
    track: String,
    index: usize,
    shape: LineShape,
    notes: Vec<nada_core::TunedNote>,
    orbit: Option<nada_core::orbit_rhythm::OrbitReport>,
    pitch_range: [f32; 2],
    end: f64,
}

const KEYBOARD: f32 = 68.;
const MIN_NOTE: f64 = 0.001;
const RULER: f32 = 23.;
const VELOCITY: f32 = 48.;

#[derive(Clone, Copy, Default, PartialEq)]
enum Grid {
    #[default]
    Free,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
    Triplet,
}

impl Grid {
    const CHOICES: [(Self, &'static str); 6] = [
        (Self::Free, "Vrij"),
        (Self::Quarter, "1/4"),
        (Self::Eighth, "1/8"),
        (Self::Sixteenth, "1/16"),
        (Self::ThirtySecond, "1/32"),
        (Self::Triplet, "1/8T"),
    ];

    fn step(self) -> Option<f64> {
        match self {
            Self::Free => None,
            Self::Quarter => Some(1.),
            Self::Eighth => Some(0.5),
            Self::Sixteenth => Some(0.25),
            Self::ThirtySecond => Some(0.125),
            Self::Triplet => Some(1. / 3.),
        }
    }

    fn snap(self, beat: f64) -> f64 {
        self.step()
            .map_or(beat, |step| (beat / step).round() * step)
    }

    fn narrower(self) -> Self {
        match self {
            Self::Free => Self::Quarter,
            Self::Quarter => Self::Eighth,
            Self::Eighth | Self::Triplet => Self::Sixteenth,
            Self::Sixteenth | Self::ThirtySecond => Self::ThirtySecond,
        }
    }

    fn wider(self) -> Self {
        match self {
            Self::ThirtySecond => Self::Sixteenth,
            Self::Sixteenth => Self::Eighth,
            Self::Eighth | Self::Triplet => Self::Quarter,
            Self::Quarter | Self::Free => Self::Free,
        }
    }

    fn toggle_triplet(self) -> Self {
        match self {
            Self::Triplet => Self::Eighth,
            _ => Self::Triplet,
        }
    }

    fn toggle_snap(self) -> Self {
        match self {
            Self::Free => Self::Sixteenth,
            _ => Self::Free,
        }
    }
}

pub struct Piano {
    initialized: bool,
    fit_phrase: bool,
    roll_drop: Option<u8>,
    roll_split: bool,
    pitch: f32,
    scroll_x: f32,
    zoom: f32,
    row_height: f32,
    guide: bool,
    grid: Grid,
    drag_pitch: Option<u8>,
    paste_key_down: bool,
    ruler_zoom: Option<f32>,
    hand_pan: bool,
    selected: BTreeSet<usize>,
    selection_box: Option<Pos2>,
    gesture: Option<Gesture>,
    hover_shape: Option<LineShape>,
    line_ghost: Option<LineGhost>,
    key: Option<u8>,
}
impl Default for Piano {
    fn default() -> Self {
        Self {
            initialized: false,
            fit_phrase: false,
            roll_drop: None,
            roll_split: false,
            pitch: 0.,
            scroll_x: 0.,
            zoom: 49.,
            row_height: 14.,
            guide: true,
            grid: Grid::Free,
            drag_pitch: None,
            paste_key_down: false,
            ruler_zoom: None,
            hand_pan: false,
            selected: BTreeSet::new(),
            selection_box: None,
            gesture: None,
            hover_shape: None,
            line_ghost: None,
            key: None,
        }
    }
}

impl Piano {
    pub(super) fn fit_phrase(&mut self) {
        self.fit_phrase = true;
        self.grid = Grid::Sixteenth;
    }

    #[cfg(test)]
    pub(crate) fn select_for_test(&mut self, i: usize) {
        self.selected = BTreeSet::from([i]);
    }

    pub(super) fn change_clip(&mut self) {
        *self = Self {
            zoom: self.zoom,
            row_height: self.row_height,
            guide: self.guide,
            grid: self.grid,
            paste_key_down: self.paste_key_down,
            ..Self::default()
        };
    }

    pub(super) fn paste_shortcut(&mut self, ctx: &Context) -> bool {
        let mut paste = false;
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Key {
                        key: Key::V,
                        pressed,
                        modifiers,
                        ..
                    } => {
                        // Winit handles Ctrl+V before egui sees the key press,
                        // even with an empty system clipboard. It forwards
                        // the release regardless of which key came up first.
                        if *pressed {
                            self.paste_key_down = true;
                            paste |= modifiers.command_only();
                        } else {
                            paste |= !std::mem::take(&mut self.paste_key_down);
                        }
                    }
                    egui::Event::WindowFocused(false) => {
                        self.paste_key_down = false;
                        paste = false;
                    }
                    _ => {}
                }
            }
        });
        paste
    }

    fn snap(&self, beat: f64, alt: bool) -> f64 {
        if alt { beat } else { self.grid.snap(beat) }
    }

    pub fn cancel(&mut self) {
        self.selection_box = None;
        self.gesture = None;
        self.drag_pitch = None;
        self.ruler_zoom = None;
        self.hand_pan = false;
    }
    pub fn pressed_key(&self) -> Option<u8> {
        self.key
    }
    pub fn dragged_pitch(&self) -> Option<u8> {
        self.drag_pitch
    }
    pub(super) fn zoom_by(&mut self, factor: f32) {
        let before = self.zoom;
        self.zoom = (before * factor).clamp(12., 600.);
        self.scroll_x = (self.scroll_x * self.zoom / before).max(0.);
    }
    pub(super) fn reset_zoom(&mut self) {
        self.zoom = 49.;
        self.scroll_x = 0.;
    }
}
#[derive(Clone, Copy)]
struct Gesture {
    index: Option<usize>,
    origin: Pos2,
    note: Note,
    mode: Mode,
}
#[derive(Clone, Copy)]
enum Mode {
    Move,
    Resize,
    Draw,
    Velocity,
    /// Alt + vertical drag: bend the selected notes in cents, by ear.
    Bend,
}

struct Roll {
    keys: Rect,
    grid: Rect,
    velocity: Rect,
    zero: f32,
    zoom: f32,
    highest: f32,
    row_height: f32,
    length: f64,
}

impl Roll {
    fn x(&self, beat: f64) -> f32 {
        self.zero + beat as f32 * self.zoom
    }
    fn y(&self, pitch: u8) -> f32 {
        self.grid.top() + (self.highest - f32::from(pitch)) * self.row_height
    }
    fn beat(&self, x: f32) -> f64 {
        f64::from((x - self.zero) / self.zoom).max(0.)
    }
    fn pitch(&self, y: f32) -> u8 {
        (self.highest - ((y - self.grid.top()) / self.row_height).floor()).clamp(0., 127.) as u8
    }
    fn note_rect(&self, note: Note) -> Rect {
        let x = self.x(note.start_beats);
        let y = self.y(note.pitch) + 1.;
        Rect::from_min_max(
            pos2(x, y),
            pos2(
                self.x(note.start_beats + note.length_beats).max(x + 3.),
                y + self.row_height - 2.,
            ),
        )
    }

    fn paint_cents(&self, painter: &egui::Painter, rect: Rect, cents: f32) {
        if cents == 0. || rect.width() <= 26. {
            return;
        }
        painter.with_clip_rect(rect.intersect(self.grid)).text(
            pos2(rect.left() + 3., rect.center().y),
            Align2::LEFT_CENTER,
            cent_label(cents),
            FontId::proportional(self.row_height.clamp(8., 10.)),
            INK,
        );
    }
}

fn cent_label(cents: f32) -> String {
    if cents.abs() < 0.5 {
        format!("{cents:+}c")
    } else {
        format!("{cents:+.0}c")
    }
}

impl Studio {
    pub fn piano_panel(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let kit = self.track.as_ref().and_then(|ch| {
            let instrument = ch.track(&doc.project)?.instrument.as_ref()?;
            (instrument.kind == "kit").then(|| ch.name().to_owned())
        });
        let bass = doc.project.order.iter().find(|name| {
            doc.project.tracks[*name]
                .instrument
                .as_ref()
                .is_some_and(|d| d.kind == "sub808")
        });
        if ui.available_width() >= 760.
            && ui.available_height() >= 262.
            && let (Some(kit), Some(bass)) = (kit, bass)
        {
            ui.horizontal_top(|ui| {
                self.pocket_rack(ui, doc, &kit, bass);
                ui.vertical(|ui| self.note_editor(ui, doc));
            });
        } else {
            self.note_editor(ui, doc);
        }
    }

    fn note_editor(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let no_notes = project_io::Notes::default();
        let blank = NoteClip {
            length_beats: bar_beats(&doc.project),
            ..Default::default()
        };
        let selection = self.selected_notes(doc);
        let fallback = self.track.as_ref().and_then(|track| {
            track.track(&doc.project)?.instrument.as_ref()?;
            Some(track.name().to_owned())
        });
        let Some((track, clip, notes)) = selection
            .as_ref()
            .map(|(track, _, clip, notes)| (*track, *clip, *notes))
            .or_else(|| fallback.as_deref().map(|track| (track, &blank, &no_notes)))
        else {
            frame(INK, 21, 19).show(ui, |ui| {
                ui.label(strong("Kies een instrumentspoor", 18.));
                ui.label(small("Dubbelklik op een notenclip om hem te bewerken."));
            });
            return;
        };
        let kind = doc.project.tracks[track]
            .instrument
            .as_ref()
            .map_or("", |d| d.kind.as_str());
        let drums = doc.project.tracks[track]
            .instrument
            .as_ref()
            .filter(|instrument| matches!(instrument.kind.as_str(), "kit" | "drums"))
            .map(|instrument| &instrument.pads);
        let (quantise, feel, motif, constrain) =
            self.piano_toolbar(ui, doc, clip, selection.is_some(), kind);
        self.pitch_constraint ^= constrain;
        if quantise
            && let Some((track, index, clip, notes)) = &selection
            && let Some(step) = self.piano.grid.step()
        {
            let mut draft = notes.notes.clone();
            for &i in &self.piano.selected {
                if let Some(note) = draft.get_mut(i) {
                    let end = clip.loop_beats.unwrap_or(clip.length_beats);
                    let latest = ((end - note.length_beats) / step).floor().max(0.);
                    note.start_beats = ((note.start_beats / step).round().min(latest)) * step;
                }
            }
            self.piano_focus = true;
            self.save_notes(doc, (track, *index), clip, &draft);
        }
        if let Some((track, index, _, _)) = selection
            && drums.is_none()
            && !notes.notes.is_empty()
        {
            ui.add_enabled_ui(!self.pending && self.pending_change.is_none(), |ui| {
                self.voice_strip(ui, doc, track, index)
            });
        }
        if (feel || motif.is_some())
            && let Some((track, index, clip, _)) = selection
        {
            let mut project = doc.project.clone();
            let result = if let Some(shape) = motif {
                shape
                    .apply(&mut project, track, index)
                    .map(|(summary, _)| Some(summary))
            } else {
                let mut shaped = clip.clone();
                humanize_clip(
                    &mut shaped,
                    doc.project.tempo_bpm,
                    FeelPreset::NatuurlijkeHand,
                )
                .and_then(|_| {
                    project.tracks.get_mut(track).unwrap().clips[index] = Clip::Notes(shaped);
                    project.validate().map(|_| None)
                })
            };
            match result {
                Ok(summary) => {
                    if project != doc.project {
                        if motif.is_none() && track == "bamboefluit" {
                            self.tutorial_action(StepGoal::LevendSpel);
                        }
                        self.piano.cancel();
                        self.piano.selected.clear();
                        self.piano_focus = true;
                        self.edit(doc, project);
                    }
                    if let Some(summary) = summary {
                        self.notice(summary);
                    }
                }
                Err(error) => self.error(error),
            }
            ui.ctx().request_repaint();
        }
        if let (Some(shape), Some((track, index, clip, _))) = (self.piano.hover_shape, selection) {
            let cached = self.piano.line_ghost.as_ref().is_some_and(|ghost| {
                ghost.source.as_ptr() == Arc::as_ptr(doc)
                    && ghost.shape == shape
                    && ghost.track == track
                    && ghost.index == index
            });
            if !cached {
                let mut next = doc.project.clone();
                let mut pitch_range = [f32::from(notes.low), f32::from(notes.high)];
                let mut end = clip.loop_beats.unwrap_or(clip.length_beats);
                if shape == LineShape::Orbit {
                    end = end.min(clip.length_beats);
                }
                let mut notes = Vec::new();
                let mut orbit = None;
                if let Ok((_, report)) = shape.apply(&mut next, track, index) {
                    orbit = report;
                    let collect = |line: &NoteClip, notes: &mut Vec<_>| {
                        if let Ok(parsed) = nada_core::project::parse_tuned_notes(&line.notes) {
                            notes.extend(parsed.into_iter().map(|mut n| {
                                n.start_beats += line.start_beats - clip.start_beats;
                                n
                            }));
                        }
                    };
                    if shape == LineShape::Voice(SamavikaraOp::Stobha) {
                        if let Some(choir) = next.tracks.get("stem_brug") {
                            for part in &choir.clips {
                                if let Clip::Notes(line) = part
                                    && line.start_beats >= clip.start_beats
                                    && line.start_beats < clip.start_beats + clip.length_beats
                                {
                                    collect(line, &mut notes);
                                }
                            }
                        }
                    } else if let Clip::Notes(line) = &next.tracks[track].clips[index] {
                        collect(line, &mut notes);
                    }
                }
                for n in &notes {
                    let pitch = f32::from(n.pitch);
                    pitch_range[0] = pitch_range[0].min(pitch);
                    pitch_range[1] = pitch_range[1].max(pitch);
                    end = end.max(n.start_beats + n.length_beats);
                }
                self.piano.line_ghost = Some(LineGhost {
                    orbit,
                    pitch_range,
                    end,
                    source: Arc::downgrade(doc),
                    track: track.into(),
                    index,
                    shape,
                    notes,
                });
            }
        } else {
            self.piano.line_ghost = None;
        }
        let area = ui.available_rect_before_wrap();
        let key_width = if drums.is_some() { 130. } else { KEYBOARD };
        if area.height() < RULER + VELOCITY + self.piano.row_height * 2.
            || area.width() < key_width + 50.
        {
            return;
        }
        let grid = Rect::from_min_max(
            pos2(area.left() + key_width, area.top() + RULER),
            pos2(area.right() - 12., area.bottom() - VELOCITY),
        );
        let keys = Rect::from_min_max(
            pos2(area.left(), grid.top()),
            pos2(grid.left(), grid.bottom()),
        );
        let velocity = Rect::from_min_max(
            pos2(grid.left(), grid.bottom()),
            pos2(grid.right(), area.bottom() - 8.),
        );
        if !self.piano.initialized {
            let (low, high) = if let Some(pads) = drums.filter(|pads| !pads.is_empty()) {
                let pitches = pads.keys().filter_map(|key| key.parse::<u8>().ok());
                (
                    pitches.clone().min().unwrap_or(36),
                    pitches.max().unwrap_or(51),
                )
            } else if notes.notes.is_empty() {
                (60, 72)
            } else {
                (notes.low, notes.high)
            };
            let center = (f32::from(low) + f32::from(high)) * 0.5;
            self.piano.pitch = (center + grid.height() / (self.piano.row_height * 2.)).ceil();
            self.piano.initialized = true;
        }
        let length = clip.loop_beats.unwrap_or(clip.length_beats);
        if std::mem::take(&mut self.piano.fit_phrase) {
            self.piano.zoom = (grid.width() / length as f32).clamp(12., 600.);
        }
        // Ableton Live hand-pan: Middle-mouse drag OR Ctrl+Alt+Left-drag on Piano Roll.
        let hover = ui.ctx().pointer_hover_pos().filter(|p| area.contains(*p));
        let (mid_down, ctrl_alt_primary, ptr_delta, primary_down) = ui.input(|i| {
            (
                i.pointer.middle_down(),
                i.pointer.primary_down()
                    && (i.modifiers.ctrl || i.modifiers.command)
                    && i.modifiers.alt,
                i.pointer.delta(),
                i.pointer.primary_down(),
            )
        });
        if (mid_down || ctrl_alt_primary) && (hover.is_some() || self.piano.hand_pan) {
            self.piano.hand_pan = true;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if ptr_delta != Vec2::ZERO {
                self.piano.scroll_x -= ptr_delta.x;
                self.piano.pitch += ptr_delta.y / self.piano.row_height;
            }
        } else if !mid_down && !primary_down {
            self.piano.hand_pan = false;
        }
        if let Some(pointer) = hover
            && self.piano.gesture.is_none()
            && self.piano.selection_box.is_none()
        {
            let (scroll, modifiers, zoom_delta) =
                ui.input(|i| (i.smooth_scroll_delta(), i.modifiers, i.zoom_delta()));
            let zoom_gesture = (zoom_delta - 1.).abs() > 1e-4;
            if modifiers.ctrl || modifiers.command || zoom_gesture {
                let factor = if zoom_gesture {
                    zoom_delta
                } else if scroll.y != 0. {
                    (scroll.y * 0.003).exp()
                } else {
                    1.
                };
                if (factor - 1.).abs() > 1e-4 {
                    let before = self.piano.zoom;
                    self.piano.zoom = (before * factor).clamp(12., 600.);
                    let pivot = (pointer.x - grid.left()).clamp(0., grid.width());
                    self.piano.scroll_x =
                        (self.piano.scroll_x + pivot) * self.piano.zoom / before - pivot;
                }
            } else if modifiers.alt {
                let before = self.piano.row_height;
                self.piano.row_height = (before * (scroll.y * 0.004).exp()).clamp(8., 28.);
                let pivot = (pointer.y - grid.top()).clamp(0., grid.height());
                self.piano.pitch += pivot / self.piano.row_height - pivot / before;
            } else if modifiers.shift {
                self.piano.scroll_x -= scroll.y + scroll.x;
            } else {
                self.piano.scroll_x -= scroll.x;
                self.piano.pitch += scroll.y / (self.piano.row_height * 2.);
            }
        }
        let zoom = self.piano.zoom;
        let row_height = self.piano.row_height;
        self.piano.pitch = self.piano.pitch.clamp(
            (grid.height() / row_height - 1.).clamp(0., 127.).ceil(),
            127.,
        );
        let max_scroll = (length as f32 * zoom - grid.width()).max(0.);
        if let Some(target) =
            self.take_tutorial_note_focus(ui, track, selection.as_ref().map(|(_, i, _, _)| *i))
            && let Some(n) = if target == SpotlightTarget::NoteTail {
                notes.notes.last()
            } else {
                notes.notes.get(1).or(notes.notes.first())
            }
        {
            self.piano.pitch = (f32::from(n.pitch) + grid.height() / (2. * row_height))
                .ceil()
                .clamp(0., 127.);
            let beat = n.start_beats
                + if target == SpotlightTarget::NoteTail {
                    n.length_beats
                } else {
                    0.
                };
            self.piano.scroll_x = beat as f32 * zoom - grid.width() * 0.5;
        }
        self.piano.scroll_x = self.piano.scroll_x.clamp(0., max_scroll);
        let zero = grid.left() - self.piano.scroll_x;
        let mut roll = Roll {
            grid,
            keys,
            velocity,
            zero,
            zoom,
            highest: self.piano.pitch.floor(),
            row_height,
            length,
        };
        // Fit both phrases while the menu is open. Keep the musician's normal
        // pan and zoom intact when the pointer leaves the option.
        if let Some(ghost) = &self.piano.line_ghost {
            let [low, high] = ghost.pitch_range;
            if low < roll.highest - grid.height() / row_height + 1. || high > roll.highest {
                roll.row_height = row_height.min(grid.height() / (high - low + 3.));
                roll.highest = ((low + high + grid.height() / roll.row_height - 1.) * 0.5).floor();
            }
            if roll.x(ghost.end) > grid.right() || roll.zero < grid.left() {
                roll.zero = grid.left();
                roll.zoom = zoom.min(grid.width() / ghost.end.max(MIN_NOTE) as f32);
            }
            roll.length = ghost.end;
        }
        let cursor_beat = self.position.beat - clip.start_beats;
        self.paint_roll(ui, doc, clip, &roll, area, cursor_beat, drums);
        if max_scroll > 0. {
            let bar = Rect::from_min_max(
                pos2(grid.left(), velocity.bottom() + 2.),
                pos2(grid.right(), area.bottom() - 2.),
            );
            if let Some(x) = super::timeline::scrollbar(
                ui,
                bar,
                "piano_h",
                self.piano.scroll_x,
                max_scroll,
                grid.width(),
                true,
            ) {
                self.piano.scroll_x = x;
            }
        }
        if let Some((_, index, _, _)) = selection {
            let painter = ui.painter_at(roll.grid);
            let from = clip.start_beats + roll.beat(roll.grid.left());
            let to = clip.start_beats + roll.beat(roll.grid.right()).min(roll.length);
            for (name, clips) in &doc.notes {
                if name == track {
                    continue;
                }
                for (i, notes) in clips.iter().enumerate() {
                    let Clip::Notes(other) = &doc.project.tracks[name].clips[i] else {
                        continue;
                    };
                    if from >= other.start_beats + other.length_beats || to <= other.start_beats {
                        continue;
                    }
                    for (_, mut note) in
                        notes.visible((from - other.start_beats).max(0.), to - other.start_beats)
                    {
                        note.start_beats += other.start_beats - clip.start_beats;
                        let rect = roll.note_rect(note);
                        if rect.intersects(roll.grid) {
                            painter.rect_stroke(
                                rect,
                                1.,
                                Stroke::new(1., FAINT.gamma_multiply(0.5)),
                                StrokeKind::Inside,
                            );
                        }
                    }
                }
            }
            let ruler = Rect::from_min_max(
                pos2(roll.grid.left(), area.top()),
                pos2(roll.grid.right(), roll.grid.top()),
            );
            let r = ui
                .interact(ruler, Id::unique("piano_ruler"), Sense::click_and_drag())
                .on_hover_cursor(if self.piano.ruler_zoom.is_some() {
                    CursorIcon::ResizeVertical
                } else {
                    CursorIcon::ZoomIn
                })
                .on_hover_text(
                    "Klik om te springen · sleep verticaal om te zoomen, zijwaarts om te schuiven · Shift+sleep om noten te kiezen",
                );
            if r.clicked()
                && let Some(p) = r.interact_pointer_pos()
            {
                self.piano_focus = true;
                let alt = ui.input(|i| i.modifiers.alt);
                let local = self.piano.snap(roll.beat(p.x), alt).min(roll.length);
                self.locate(clip.start_beats + local);
            }
            if r.drag_started()
                && let Some(start) = ui.input(|i| i.pointer.press_origin())
                && !ui.input(|i| i.modifiers.shift)
            {
                self.piano.ruler_zoom =
                    Some((start.x - roll.grid.left()).clamp(0., roll.grid.width()));
            }
            if r.dragged()
                && let Some(pivot) = self.piano.ruler_zoom
            {
                let delta = r.drag_delta();
                if delta.y.abs() > 0.01 {
                    let before = self.piano.zoom;
                    self.piano.zoom = (before * (delta.y * 0.012).exp()).clamp(12., 600.);
                    self.piano.scroll_x =
                        ((self.piano.scroll_x + pivot) * self.piano.zoom / before - pivot).max(0.);
                }
                if delta.x.abs() > 0.01 {
                    self.piano.scroll_x = (self.piano.scroll_x - delta.x).max(0.);
                }
            }
            if r.drag_stopped()
                && self.piano.ruler_zoom.take().is_none()
                && let Some(p) = r.interact_pointer_pos()
                && let Some(start) = ui.input(|i| i.pointer.press_origin())
            {
                let left = roll.beat(p.x.min(start.x));
                let right = roll.beat(p.x.max(start.x));
                self.piano.selected = doc.notes[track][index]
                    .visible(left, right)
                    .map(|(i, _)| i)
                    .collect();
            }
        }
        if !self.piano.hand_pan {
            self.piano_input(ui, doc, track, &roll);
            if let Some((_, index, _, _)) = selection {
                self.note_input(ui, doc, (track, index), clip, notes, &roll);
            } else {
                let response = ui.interact(roll.grid, Id::unique("empty_piano"), Sense::click());
                if response.double_clicked() {
                    self.new_note_clip(doc, &Channel::Track(track.into()), self.cue);
                }
            }
        }
        if selection.is_none() {
            ui.painter_at(roll.grid).text(
                roll.grid.center(),
                Align2::CENTER_CENTER,
                "Dubbelklik om een notenclip te maken",
                FontId::proportional(13.),
                MUTED,
            );
        }
        if let Some(ghost) = &self.piano.line_ghost {
            let mut bounds = roll.grid;
            if ghost.orbit.is_some() {
                bounds.max.x = bounds.max.x.min(roll.x(ghost.end));
            }
            let glass = ui.painter_at(bounds);
            let school = nada_core::samaveda::ChantSchool::from_project(&doc.project);
            // Work back from the right so cent labels never cover the next
            // attack on their pitch row, even when the roll is zoomed out.
            let mut next_attack = [bounds.right(); 128];
            for n in ghost.notes.iter().rev() {
                let rect = roll.note_rect(Note {
                    start_beats: n.start_beats,
                    pitch: n.pitch,
                    length_beats: n.length_beats,
                    velocity: n.velocity,
                });
                if !rect.intersects(bounds) {
                    continue;
                }
                if let Some(report) = &ghost.orbit {
                    let radius = (rect.height() * 0.45).clamp(2.8, 4.5);
                    let head = pos2(rect.left() + radius + 1., rect.center().y);
                    if rect.right() > head.x + radius {
                        glass.hline(head.x + radius..=rect.right(), head.y, (1., NEON));
                    }
                    glass.circle(head, radius, OBSIDIAN, Stroke::new(1.25, NEON));
                    if report
                        .collision_beats
                        .binary_search_by(|b| b.total_cmp(&n.start_beats))
                        .is_ok()
                    {
                        glass.circle_filled(head, 2., GOLD);
                    }
                    let row = &mut next_attack[usize::from(n.pitch)];
                    let label_left = head.x + radius + 4.;
                    if n.cents != 0. && rect.left() >= bounds.left() {
                        let label = glass.layout_no_wrap(
                            cent_label(n.cents),
                            FontId::proportional(roll.row_height.clamp(8., 10.)),
                            NEON_BRIGHT,
                        );
                        if label_left + label.size().x + 3. <= *row {
                            let at = pos2(label_left, head.y - label.size().y * 0.5);
                            glass.rect_filled(
                                Rect::from_min_size(at, label.size()).expand2(vec2(2., 0.)),
                                2.,
                                OBSIDIAN,
                            );
                            glass.galley(at, label, NEON_BRIGHT);
                        }
                    }
                    *row = rect.left();
                } else {
                    glass.rect_filled(rect, 2., NEON.gamma_multiply(0.45));
                    glass.rect_stroke(rect, 2., Stroke::new(1.25, NEON), StrokeKind::Inside);
                }
                if !n.ornament.is_none() {
                    let duration = (60. * n.length_beats / doc.project.tempo_bpm) as f32;
                    let points = (0..=24)
                        .map(|i| {
                            let t = i as f32 / 24.;
                            let (bend, _, _) =
                                n.ornament.eval_cents(t * duration, duration, school);
                            pos2(
                                rect.left() + t * rect.width(),
                                rect.center().y - bend * roll.row_height / 100.,
                            )
                        })
                        .collect();
                    glass.add(egui::Shape::line(points, Stroke::new(1.1, NEON)));
                }
                if ghost.orbit.is_none() {
                    roll.paint_cents(&glass, rect, n.cents);
                }
            }
        }
        ui.allocate_rect(area, Sense::hover());
    }

    pub(crate) fn lens_line_project(
        &self,
        title: &str,
    ) -> Option<(Project, Option<[nada_core::samaveda::EarAnchor; 2]>)> {
        let doc = self.doc.as_ref()?;
        let (track, index, _, _) = self.selected_notes(doc)?;
        let Some(shape) = LineShape::from_label(title) else {
            return self.lens_voice_project(title).map(|p| (p, None));
        };
        let mut next = doc.project.clone();
        let anchors = if let LineShape::Voice(op) = shape {
            nada_core::samaveda::apply_samavikara_anchored(&mut next, track, Some(index), op)
                .ok()?
                .1
        } else {
            shape.apply(&mut next, track, index).ok()?;
            None
        };
        Some((next, anchors))
    }

    pub(super) fn orbit_glass(
        &self,
    ) -> Option<(&nada_core::orbit_rhythm::OrbitReport, f64, Option<f64>)> {
        let doc = self.doc.as_ref()?;
        let ghost = self.piano.line_ghost.as_ref()?;
        let report = ghost.orbit.as_ref()?;
        let (_, _, clip, _) = self.selected_notes(doc)?;
        let local = self.position.beat - clip.start_beats;
        Some((
            report,
            doc.project.beats_per_bar(),
            (self.running && (0.0..clip.length_beats).contains(&local)).then(|| {
                clip.loop_beats
                    .map_or(local, |period| local.rem_euclid(period))
            }),
        ))
    }

    pub(super) fn lens_ladder(&self, title: &str, motion: bool) -> info_view::glass::Ladder {
        use info_view::glass::{Ladder, Syllable};
        use nada_core::samaveda::ChantSchool;
        let mut data = Ladder::default();
        let Some(doc) = self.doc.as_ref() else {
            return data;
        };
        data.school = ChantSchool::ALL
            .into_iter()
            .find(|s| s.label_nl() == title)
            .unwrap_or_else(|| ChantSchool::from_project(&doc.project));
        let Some((_, _, clip, notes)) = self.selected_notes(doc) else {
            return data;
        };
        let second = (60. / doc.project.tempo_bpm) as f32;
        let local = self.position.beat - clip.start_beats;
        if self.running
            && motion
            && local >= 0.
            && (local - clip.length_beats) * f64::from(second) < 0.3
        {
            let at = if let Some(period) = clip.loop_beats {
                let cycle = (local.min((clip.length_beats - 1e-9).max(0.)) / period).floor();
                data.preceding_loop = (cycle >= 1.).then_some(period as f32 * second);
                local - cycle * period
            } else {
                local
            };
            data.playhead = Some(at as f32 * second);
        }
        // Keep only the three latest selected onsets. Clip line indices need not be chronological.
        for &i in &self.piano.selected {
            let Some(note) = notes.notes.get(i) else {
                continue;
            };
            let start = note.start_beats as f32 * second;
            if data.count == 3 && start < data.notes[0].start {
                continue;
            }
            let syllable = Syllable {
                start,
                duration: note.length_beats as f32 * second,
                cents: f32::from(note.pitch) * 100.
                    + notes.cents.get(i).copied().unwrap_or_default(),
                ornament: notes.ornaments.get(i).copied().unwrap_or_default(),
            };
            if data.count == 3 {
                data.notes[0] = syllable;
            } else {
                data.notes[data.count] = syllable;
                data.count += 1;
            }
            data.notes[..data.count].sort_unstable_by(|a, b| a.start.total_cmp(&b.start));
        }
        if data.count > 0 {
            // One ground for the phrase preserves its actual intervals across octave boundaries.
            let beat = clip.start_beats + f64::from(data.notes[0].start / second);
            let root = f32::from(parse_tonic_pc(doc.project.key_at(beat))) * 100.;
            let tonic = root + 1200. * ((data.notes[0].cents - root) / 1200.).round();
            for n in &mut data.notes[..data.count] {
                n.cents -= tonic;
            }
        }
        data
    }

    pub(super) fn selected_notes<'a>(
        &self,
        doc: &'a Document,
    ) -> Option<(&'a str, usize, &'a NoteClip, &'a project_io::Notes)> {
        let Some(Channel::Track(track)) = &self.track else {
            return None;
        };
        let index = self.clip?;
        let (name, t) = doc.project.tracks.get_key_value(track)?;
        let Clip::Notes(clip) = t.clips.get(index)? else {
            return None;
        };
        Some((name, index, clip, &doc.notes.get(track)?[index]))
    }

    fn piano_toolbar(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        clip: &NoteClip,
        editable: bool,
        kind: &str,
    ) -> (bool, bool, Option<LineShape>, bool) {
        let drums = matches!(kind, "kit" | "drums");
        let mut quantise = false;
        let mut feel = false;
        let mut motif = None;
        let mut constrain = false;
        frame(PANEL, 13, 4).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                if action(ui, "Kies", !self.draw_tool)
                    .on_hover_text("Kies noten · 1")
                    .clicked()
                {
                    self.draw_tool = false;
                    self.piano_focus = true;
                }
                if action(ui, "Teken", self.draw_tool)
                    .on_hover_text("Teken noten · 2")
                    .clicked()
                {
                    self.draw_tool = true;
                    self.piano_focus = true;
                }
                if !drums
                    && ui
                        .add(Keycap::selectable(self.piano.guide, "Toetsen"))
                        .on_hover_text("Toon het klavier en de toonhoogtelijnen")
                        .clicked()
                {
                    self.piano.guide = !self.piano.guide;
                    self.piano_focus = true;
                }
                let grid_name = Grid::CHOICES
                    .iter()
                    .find(|(grid, _)| *grid == self.piano.grid)
                    .unwrap()
                    .1;
                egui::ComboBox::from_id_salt("piano_grid_step")
                    .width(52.)
                    .selected_text(grid_name)
                    .show_ui(ui, |ui| {
                        for (grid, name) in Grid::CHOICES {
                            if ui
                                .select_keycap_value(&mut self.piano.grid, grid, name)
                                .clicked()
                            {
                                self.piano_focus = true;
                            }
                        }
                    })
                    .response
                    .on_hover_text("Tijdraster · Houd Alt vast om los van het raster te slepen. Sleep een noot met Alt omhoog of omlaag om haar fijn te stemmen.");
                quantise = ui
                    .add_enabled(
                        editable
                            && !self.piano.selected.is_empty()
                            && self.piano.grid.step().is_some(),
                        Keycap::new("Zet op de tel"),
                    )
                    .on_hover_text("Schuif het begin van de gekozen noten naar de dichtstbijzijnde rasterlijn")
                    .on_disabled_hover_text("Kies noten en een tijdraster om ze op de tel te zetten")
                    .clicked();
                const FEEL_HELP: &str = "Geeft vlakke noten direct een natuurlijke frase-boog in aanslag en timing, met behoud van zuivere stemming en een vaste eerste tel.";
                let can_shape = editable && !clip.notes.trim().is_empty() && !self.pending && self.pending_change.is_none();
                if matches!(kind, "kit" | "drums" | "sub808") {
                    self.groove_tools(ui, doc, kind, editable && !self.pending && self.pending_change.is_none());
                }
                let response = ui.add_enabled(
                    can_shape,
                    Keycap::new("Levend spel").primary().accent(GOLD),
                );
                if can_shape {spotlight(ui, SpotlightTarget::LevendSpel, response.rect);}
                self.note_hover(&response, "Levend spel", FEEL_HELP, None);
                feel = response.clicked();
                if !self.info_view {
                    response.on_hover_text(FEEL_HELP);
                }
                motif = self.piano_motif_menu(ui, can_shape, !drums);
                if !drums {
                    ui.add_enabled_ui(self.pending_change.is_none(), |ui| {
                        self.reine_klank_switch(ui, doc);
                    });
                    let key = doc.project.key_at(clip.start_beats);
                    constrain = action(ui, "In toon", self.pitch_constraint)
                        .on_hover_text("Houd nieuwe en verplaatste noten binnen de toonsoort van dit deel")
                        .clicked();
                    if !key.is_empty() {
                        ui.label(small(crate::display_nl::key_label_nl(key)));
                    }
                }
                if clip.loop_beats.is_some() {
                    ui.label(small("Looppatroon"));
                }
            });
        });
        (quantise, feel, motif, constrain)
    }

    fn groove_tools(&mut self, ui: &mut Ui, doc: &Arc<Document>, kind: &str, editable: bool) {
        ui.add_enabled_ui(editable, |ui| {
            for (feel, name, help) in [
                (PocketFeel::Raster, "Raster", "Zet bas en slagwerk strak op dezelfde tel."),
                (PocketFeel::Zak, "Zak", "Houd kick en bas op de tel. Laat de snare erachter hangen en de hihat swingen."),
            ] {
                if ui.keycap(name).on_hover_text(help).clicked() {
                    let mut next = doc.project.clone();
                    match apply_drum_pocket(&mut next, feel) {
                        Ok(true) => {
                            self.piano.selected.clear();
                            self.edit(doc, next);
                        }
                        Ok(false) => {}
                        Err(e) => self.error(e),
                    }
                }
            }
            let mapped_hat = self.track.as_ref()
                .and_then(|ch| ch.track(&doc.project))
                .and_then(|track| track.instrument.as_ref())
                .is_some_and(|d| d.pads.contains_key("42"));
            if kind != "kit" && !mapped_hat {
                return;
            }
            let open = egui::Popup::is_id_open(ui.ctx(), ui.next_auto_id().with("popup"));
            let button = ui.add(Keycap::selectable(open, "Rol").disclosure());
            let roll = egui::Popup::menu(&button).gap(4.)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                ui.horizontal(|ui| {
                    ui.label(small("Daling"));
                    for (depth, label) in [(None, "Uit"), (Some(2), "−2 st"), (Some(3), "−3 st"),
                        (Some(4), "−4 st"), (Some(5), "−5 st")] {
                        ui.select_keycap_value(&mut self.piano.roll_drop, depth, label);
                    }
                });
                ui.keycap_toggle(&mut self.piano.roll_split, "Accenten op eigen spoor")
                    .on_hover_text("Geef de laatste tikken hun eigen richting of effect. De overige hihat blijft op dit spoor.");
                ui.separator();
                ui.horizontal(|ui| {
                    let mut selected = None;
                    for (division, label) in [
                        (RollDivision::TwentyFourth, "1/24"),
                        (RollDivision::ThirtySecond, "1/32"),
                        (RollDivision::FortyEighth, "1/48"),
                    ] {
                        if ui.keycap(label).clicked() {
                            selected = Some(division);
                            ui.close();
                        }
                    }
                    selected
                }).inner
            });
            button.on_hover_text("Schrijf een aanzwellende hihatrol van één tel vanaf je selectie of de afspeelkop.");
            if let Some(division) = roll.and_then(|popup| popup.inner) {
                self.write_hat_roll(doc, division);
            }
        });
    }

    fn write_hat_roll(&mut self, doc: &Arc<Document>, division: RollDivision) {
        let Some((track, index, line, notes)) = self.selected_notes(doc) else {
            return;
        };
        let end = line.loop_beats.unwrap_or(line.length_beats);
        let local = (self.position.beat - line.start_beats).max(0.);
        let cursor = line
            .loop_beats
            .map_or(local, |period| local.rem_euclid(period));
        let start = selected_notes(&notes.notes, &self.piano.selected)
            .map(|n| n.start_beats)
            .min_by(f64::total_cmp)
            .unwrap_or_else(|| cursor.floor().min((end - 1.).max(0.)));
        let length = (end - start).min(1.);
        let mut next = doc.project.clone();
        match write_hihat_roll(
            &mut next,
            track,
            index,
            start..start + length,
            division,
            self.piano.roll_drop,
            self.piano.roll_split,
        ) {
            Ok(true) => {
                self.piano.selected.clear();
                self.edit(doc, next);
            }
            Ok(false) => {}
            Err(error) => self.error(error),
        }
    }

    fn piano_motif_menu(&mut self, ui: &mut Ui, enabled: bool, melodic: bool) -> Option<LineShape> {
        self.piano.hover_shape = None;
        const LABEL: &str = "Vorm lijn";
        const HELP: &str = "Spiegel, keer om of rek je melodie uit met één klik. Behoudt exacte microtonen en is met Ctrl+Z direct omkeerbaar.";
        let menu = ui
            .add_enabled_ui(enabled, |ui| {
                let active = egui::Popup::is_id_open(ui.ctx(), ui.next_auto_id().with("popup"));
                let response = ui.add(Keycap::selectable(active, LABEL).disclosure());
                let selected = egui::Popup::menu(&response).gap(4.).show(|ui| {
                    for shape in MotifOp::ALL.into_iter().map(LineShape::Motif).chain([LineShape::Orbit]) {
                        let (help, family) = match shape {
                            LineShape::Motif(op) => (op.help_nl(), "motif"),
                            _ => ("Laat drie ritmes door je tonen lopen. Gouden kernen markeren waar ze samenvallen.", "orbit_rhythm"),
                        };
                        let label = shape.label();
                        let key = ui.add(Keycap::new(label).left().min_size(vec2(145., 0.)));
                        self.note_lens_family(&key, label, help, family);
                        if key.hovered() || (self.piano.hover_shape.is_none() && key.has_focus()) {
                            self.piano.hover_shape = Some(shape);
                        }
                        if key.clicked() {
                            ui.close();
                            return Some(shape);
                        }
                        if !self.info_view {
                            key.on_hover_text(help);
                        }
                    }
                    if melodic {
                        ui.separator();
                        let heading = ui.label(strong("Stemvormen", 13.).color(GOLD));
                        self.note_lens_family(&heading, "Stemvormen", SamavikaraOp::Vikarsana.help_nl(), "samaveda");
                        for op in SamavikaraOp::ALL {
                            let label = op.label_nl();
                            let key =
                                ui.add(Keycap::new(label).small().left().min_size(vec2(145., 0.)));
                            self.note_lens_family(&key, label, op.help_nl(), "samaveda");
                            if key.hovered()
                                || (self.piano.hover_shape.is_none() && key.has_focus())
                            {
                                self.piano.hover_shape = Some(LineShape::Voice(op));
                            }
                            if key.clicked() {
                                ui.close();
                                return Some(LineShape::Voice(op));
                            }
                            if !self.info_view {
                                key.on_hover_text(op.help_nl());
                            }
                        }
                    }
                    None
                });
                egui::InnerResponse::new(selected.and_then(|selected| selected.inner), response)
            })
            .inner;
        spotlight(ui, SpotlightTarget::VormLijn, menu.response.rect);
        self.note_lens_family(&menu.response, LABEL, HELP, "motif");
        if !self.info_view {
            menu.response.on_hover_text(HELP);
        }
        menu.inner
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_roll(
        &self,
        ui: &Ui,
        doc: &Document,
        clip: &NoteClip,
        roll: &Roll,
        area: Rect,
        beat: f64,
        drums: Option<&BTreeMap<String, nada_core::project::Pad>>,
    ) {
        let p = ui.painter_at(area);
        p.rect_filled(area, 0., DARK);
        p.rect_filled(roll.grid, 0., FIELD);
        p.rect_filled(roll.velocity, 0., FIELD);
        let notes_area = ui.painter_at(roll.grid);
        let keyboard = ui.painter_at(roll.keys);
        let left = roll.beat(roll.grid.left()).max(0.);
        let right = roll.beat(roll.grid.right()).min(roll.length);
        let kit = self
            .track
            .as_ref()
            .and_then(|ch| ch.track(&doc.project))
            .and_then(|t| t.instrument.as_ref())
            .filter(|d| d.kind == "kit")
            .map(|d| {
                nada_core::devices::kit::KitStyle::from_index(rack::param_value(d, "style") as u8)
            });
        let ranges = if self.piano.guide && drums.is_none() && self.pitch_constraint {
            let mut boundaries = vec![left, right];
            for section in doc.project.sections.values() {
                let start = section.start_beats - clip.start_beats;
                let end = start + section.length_beats;
                boundaries.extend([start, end].into_iter().filter(|b| left < *b && *b < right));
            }
            boundaries.sort_by(f64::total_cmp);
            boundaries
                .windows(2)
                .filter_map(|pair| {
                    let key = doc
                        .project
                        .key_at(clip.start_beats + (pair[0] + pair[1]) * 0.5);
                    Some((pair[0], pair[1], pitch_scale(key)?))
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let bottom = roll.pitch(roll.grid.bottom());
        let pure = (drums.is_none() && reine_klank(&doc.project)).then(|| {
            let tonic = parse_tonic_pc(&doc.project.key);
            let steps = project_ascent(&doc.project).profile().arohana_semis;
            (tonic, steps, ShrutiResolver::from_project(&doc.project))
        });
        for pitch in bottom..=roll.highest as u8 {
            let y = roll.y(pitch);
            let pc = pitch % 12;
            let black = matches!(pc, 1 | 3 | 6 | 8 | 10);
            let key = Rect::from_min_size(
                pos2(roll.keys.left(), y),
                vec2(roll.keys.width(), roll.row_height),
            );
            let row = Rect::from_min_size(
                pos2(roll.grid.left(), y),
                vec2(roll.grid.width(), roll.row_height),
            );
            let pressed = self.piano.key == Some(pitch)
                || self.held_keys.contains(&pitch)
                || self.audition.is(&AuditionOwner::PianoNote(pitch));
            if let Some(pads) = drums {
                let pad = pads.get(&pitch.to_string());
                let kit_voice = kit
                    .filter(|_| (35..=76).contains(&pitch))
                    .map(|style| crate::display_nl::drum_voice(style.piece(pitch)));
                if pad.is_some() || kit_voice.is_some() {
                    notes_area.rect_filled(row, 0., SAFFRON.gamma_multiply(0.10));
                }
                keyboard.rect_filled(key, 0., if pressed { RAISED } else { DARK });
                let text = pad.map_or_else(
                    || {
                        kit_voice
                            .map_or_else(|| pitch.to_string(), |name| format!("{pitch} · {name}"))
                    },
                    |pad| format!("{pitch} · {}", pad.sound),
                );
                keyboard
                    .with_clip_rect(key.intersect(roll.keys).shrink2(vec2(5., 0.)))
                    .text(
                        pos2(key.left() + 7., key.center().y),
                        Align2::LEFT_CENTER,
                        text,
                        FontId::proportional(roll.row_height.clamp(8., 11.)),
                        if pressed {
                            BONE
                        } else if pad.is_some() || kit_voice.is_some() {
                            GOLD
                        } else {
                            LINE
                        },
                    );
                continue;
            }
            if pressed || self.piano.guide {
                let color = if pressed {
                    SAFFRON
                } else if black {
                    FIELD
                } else {
                    PANEL
                };
                keyboard.rect_filled(key, 0., color);
            }
            if self.piano.guide && !black {
                notes_area.rect_filled(row, 0., PANEL.gamma_multiply(0.43));
            }
            for (start, end, (tonic, steps)) in &ranges {
                let interval = (pc + 12 - tonic) % 12;
                if steps.contains(&interval) {
                    let r = Rect::from_min_max(
                        pos2(roll.x(*start), y),
                        pos2(roll.x(*end), y + roll.row_height),
                    );
                    notes_area.rect_filled(
                        r,
                        0.,
                        SAFFRON.gamma_multiply(if interval == 0 { 0.18 } else { 0.09 }),
                    );
                }
            }
            if pc == 0 || pressed {
                keyboard.text(
                    pos2(key.right() - 7., key.center().y),
                    Align2::RIGHT_CENTER,
                    pitch_name(pitch),
                    FontId::proportional(roll.row_height.clamp(8., 10.)),
                    if pressed { BONE } else { FAINT },
                );
            }
            if pc == 0 && self.piano.guide {
                notes_area.hline(roll.grid.x_range(), y, Stroke::new(1., SOFT_LINE));
            }
            if let Some((tonic, steps, resolver)) = &pure {
                let interval = (pc + 12 - tonic) % 12;
                if steps.contains(&interval) {
                    let offset = resolver.cents_for(pitch, MelodicDir::Static, 1.);
                    let anchor = row.center().y - roll.row_height * offset / 100.;
                    let tint = GOLD.gamma_multiply(if interval == 0 { 0.48 } else { 0.24 });
                    notes_area.hline(roll.grid.x_range(), anchor, Stroke::new(0.9, tint));
                    keyboard.circle_filled(
                        pos2(key.left() + 8., anchor),
                        if interval == 0 { 2.4 } else { 1.4 },
                        tint,
                    );
                }
            }
        }
        let tempo_grid = ui.painter_at(Rect::from_min_max(
            pos2(roll.grid.left(), area.top()),
            pos2(roll.grid.right(), roll.velocity.bottom()),
        ));
        let bar = bar_beats(&doc.project);
        if let Some(step) = self.piano.grid.step() {
            let spacing = step * (10. / (roll.zoom * step as f32)).ceil().max(1.) as f64;
            let start = (left / spacing).ceil();
            let end = (right / spacing).floor();
            for i in (start as i64)..=(end as i64) {
                tempo_grid.vline(
                    roll.x(i as f64 * spacing),
                    roll.grid.top()..=roll.velocity.bottom(),
                    Stroke::new(1., SOFT_LINE),
                );
            }
        }
        let bar_step = (28. / (roll.zoom * bar as f32)).ceil().max(1.) as f64;
        let mut bar_number = (left / bar / bar_step).ceil() * bar_step;
        while bar_number * bar <= right {
            let x = roll.x(bar_number * bar);
            tempo_grid.vline(
                x,
                roll.grid.top()..=roll.velocity.bottom(),
                Stroke::new(1.0_f32, LINE),
            );
            tempo_grid.text(
                pos2(x + 5., area.top() + RULER / 2.),
                Align2::LEFT_CENTER,
                format!(
                    "{}",
                    ((clip.start_beats + bar_number * bar) / bar).floor() as u64 + 1
                ),
                FontId::proportional(11.),
                MUTED,
            );
            bar_number += bar_step;
        }
        p.hline(area.x_range(), roll.grid.top(), Stroke::new(1.0_f32, LINE));
        p.hline(
            area.x_range(),
            roll.velocity.top(),
            Stroke::new(1.0_f32, LINE),
        );
        p.vline(roll.grid.left(), area.y_range(), Stroke::new(1.0_f32, LINE));
        p.text(
            pos2(roll.keys.left() + 10., roll.velocity.center().y),
            Align2::LEFT_CENTER,
            "Aanslag",
            FontId::proportional(11.),
            MUTED,
        );
        if beat >= 0. && beat <= clip.length_beats {
            let x = roll.x(if let Some(period) = clip.loop_beats {
                beat.rem_euclid(period)
            } else {
                beat
            });
            tempo_grid.vline(
                x,
                roll.grid.top()..=roll.velocity.bottom(),
                Stroke::new(1.2_f32, SAFFRON),
            );
        }
    }

    fn piano_input(&mut self, ui: &mut Ui, doc: &Document, name: &str, roll: &Roll) {
        let allowed = |pitch: u8| {
            doc.project.tracks[name]
                .instrument
                .as_ref()
                .is_some_and(|d| d.kind != "drums" || d.pads.contains_key(&pitch.to_string()))
        };
        spotlight(ui, SpotlightTarget::PianoKeys, roll.keys);
        let resp = ui
            .interact(roll.keys, Id::unique("piano_keys"), Sense::drag())
            .on_hover_text("Klik om te luisteren · Shift+klik selecteert de noten op deze rij");
        if resp.is_pointer_button_down_on() {
            self.piano_focus = true;
            if ui.input(|i| i.modifiers.shift && i.pointer.primary_pressed())
                && let Some(p) = resp.interact_pointer_pos()
                && let Some((_, _, _, notes)) = self.selected_notes(doc)
            {
                self.piano.selected = notes
                    .notes
                    .iter()
                    .enumerate()
                    .filter(|(_, note)| note.pitch == roll.pitch(p.y))
                    .map(|(i, _)| i)
                    .collect();
            }
        }
        if (resp.dragged() || resp.is_pointer_button_down_on())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let next = roll
                .keys
                .contains(pos)
                .then(|| roll.pitch(pos.y))
                .filter(|&p| allowed(p));
            if self.piano.key != next {
                if let Some(pitch) = self.piano.key.take() {
                    self.audio(AudioCommand::Key(pitch, None));
                }
                if let Some(pitch) = next {
                    self.audio(AudioCommand::Key(pitch, Some(0.8)));
                }
                self.piano.key = next;
            }
        }
        if !ui.input(|i| i.pointer.primary_down())
            && let Some(pitch) = self.piano.key.take()
        {
            self.audio(AudioCommand::Key(pitch, None));
        }
    }

    fn note_input(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        selection: (&str, usize),
        clip: &NoteClip,
        cached: &project_io::Notes,
        roll: &Roll,
    ) {
        let notes = cached.notes.as_slice();
        let r = ui.interact(roll.grid, Id::unique("piano_grid"), Sense::click_and_drag());
        if let Some(n) = notes.get(1).or(notes.first()) {
            spotlight(
                ui,
                SpotlightTarget::NoteBody,
                roll.note_rect(*n).intersect(roll.grid),
            );
        }
        if let Some(n) = notes.last() {
            let mut handle = roll.note_rect(*n);
            handle.min.x = resize_edge(handle);
            spotlight(ui, SpotlightTarget::NoteTail, handle.intersect(roll.grid));
        }
        let v = ui.interact(
            roll.velocity,
            Id::unique("piano_velocity"),
            Sense::click_and_drag(),
        );
        let velocity_xy = |note: &Note| {
            pos2(
                roll.x(note.start_beats) + 2.,
                roll.velocity.bottom() - 3. - note.velocity as f32 * (roll.velocity.height() - 7.),
            )
        };
        let choice = |origin: Pos2, lane: bool| {
            notes
                .iter()
                .enumerate()
                .rev()
                .find(|&(_, &note)| {
                    if lane {
                        (velocity_xy(&note).x - origin.x).abs() < 8.
                    } else {
                        roll.note_rect(note).expand(1.).contains(origin)
                    }
                })
                .map(|(i, note)| (i, *note))
        };
        let pos = ui
            .ctx()
            .pointer_interact_pos()
            .or_else(|| ui.ctx().pointer_latest_pos());
        if r.hovered() {
            let cursor = pos
                .and_then(|p| choice(p, false).map(|(_, n)| (p, roll.note_rect(n))))
                .map_or(CursorIcon::Crosshair, |(p, rect)| {
                    if p.x >= resize_edge(rect) {
                        CursorIcon::ResizeHorizontal
                    } else {
                        CursorIcon::Grab
                    }
                });
            ui.ctx().set_cursor_icon(cursor);
        }
        if r.is_pointer_button_down_on()
            || v.is_pointer_button_down_on()
            || r.clicked()
            || v.clicked()
        {
            self.piano_focus = true;
        }
        let in_key = self.pitch_constraint;
        let allowed =
            |pitch, beat| allows_pitch(doc, selection.0, clip.start_beats + beat, pitch, in_key);
        let begin = |this: &mut Self, origin: Pos2, velocity: bool| {
            if let Some((index, note)) = choice(origin, velocity) {
                let mode = if velocity {
                    Mode::Velocity
                } else if ui.input(|i| i.modifiers.alt) {
                    Mode::Bend
                } else if origin.x >= resize_edge(roll.note_rect(note)) {
                    Mode::Resize
                } else {
                    Mode::Move
                };
                if !this.piano.selected.contains(&index) {
                    this.piano.selected = BTreeSet::from([index]);
                }
                this.piano.gesture = Some(Gesture {
                    index: Some(index),
                    origin,
                    note,
                    mode,
                });
            } else if !velocity && this.draw_tool {
                let alt = ui.input(|i| i.modifiers.alt);
                let start = this.piano.snap(roll.beat(origin.x), alt).max(0.);
                let pitch = roll.pitch(origin.y);
                let pitch = if alt
                    || !reine_klank(&doc.project)
                    || doc.project.tracks[selection.0]
                        .instrument
                        .as_ref()
                        .is_some_and(|instrument| {
                            matches!(instrument.kind.as_str(), "kit" | "drums")
                        }) {
                    pitch
                } else {
                    pure_draw_pitch(&doc.project, pitch, |pitch| allowed(pitch, start))
                };
                if start < roll.length && allowed(pitch, start) {
                    let note = Note {
                        start_beats: start,
                        pitch,
                        length_beats: (roll.length - start).min(this.note_length),
                        velocity: 0.8,
                    };
                    this.hear_note(pitch);
                    this.piano.gesture = Some(Gesture {
                        index: None,
                        origin,
                        note,
                        mode: Mode::Draw,
                    });
                }
            } else if !velocity {
                this.piano.selection_box = Some(origin);
            }
        };
        if (r.drag_started() || v.drag_started())
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            begin(self, origin, v.drag_started());
        }
        let commit_pointer = if r.drag_stopped() || v.drag_stopped() {
            true
        } else if r.clicked()
            && let Some(origin) = r.interact_pointer_pos()
        {
            if let Some((index, _)) = choice(origin, false) {
                if ui.input(|i| i.modifiers.shift) {
                    if !self.piano.selected.remove(&index) {
                        self.piano.selected.insert(index);
                    }
                } else {
                    self.piano.selected = BTreeSet::from([index]);
                }
                false
            } else if self.draw_tool {
                begin(self, origin, false);
                true
            } else {
                self.piano.selected.clear();
                false
            }
        } else if v.clicked()
            && let Some(origin) = v.interact_pointer_pos()
        {
            begin(self, origin, true);
            true
        } else {
            false
        };
        let gesture = self.piano.gesture.zip(pos);
        let (ghost, change) = gesture.map_or((None, None), |(g, pos)| {
            let dx = f64::from((pos.x - g.origin.x) / roll.zoom);
            let alt = ui.input(|i| i.modifiers.alt);
            let snap = |beat| self.piano.snap(beat, alt);
            let mut n = g.note;
            let change = match g.mode {
                Mode::Draw => {
                    if dx.abs() > 0.05 {
                        let available = roll.length - n.start_beats;
                        n.length_beats = (snap(n.start_beats + dx) - n.start_beats)
                            .clamp(MIN_NOTE.min(available), available);
                    }
                    return (Some(n), None);
                }
                Mode::Resize => {
                    let end = n.start_beats + n.length_beats;
                    let delta = if dx == 0. { 0. } else { snap(end + dx) - end };
                    group_resize(notes, &self.piano.selected, roll.length, delta, MIN_NOTE)
                }
                Mode::Move => {
                    let delta = if dx == 0. {
                        0.
                    } else {
                        snap(n.start_beats + dx) - n.start_beats
                    };
                    let pitch = ((g.origin.y - pos.y) / roll.row_height).round();
                    group_move(
                        notes,
                        &self.piano.selected,
                        roll.length,
                        delta,
                        pitch,
                        allowed,
                    )
                }
                Mode::Velocity => {
                    let velocity = ((roll.velocity.bottom() - 3. - pos.y)
                        / (roll.velocity.height() - 7.))
                        .clamp(0., 1.);
                    Change::Velocity(f64::from(velocity) - n.velocity)
                }
                Mode::Bend => {
                    let fine = if ui.input(|i| i.modifiers.shift) {
                        0.2
                    } else {
                        2.
                    };
                    Change::Bend(((g.origin.y - pos.y) * fine).round())
                }
            };
            (Some(moved(n, change)), Some(change))
        });
        if let Some((g, _)) = gesture
            && matches!(g.mode, Mode::Bend)
            && let Some(Change::Bend(delta)) = change
        {
            let base = g.index.map_or(0., |i| cent(&cached.cents, i));
            if self.piano.drag_pitch.is_none() {
                self.piano.drag_pitch = Some(g.note.pitch);
                self.audio(AudioCommand::Key(g.note.pitch, Some(0.8)));
            }
            self.audio(AudioCommand::Bend(f64::from(base + delta) / 100.));
        }
        if let Some(((g, _), note)) = gesture.zip(ghost)
            && matches!(g.mode, Mode::Move)
        {
            let previous = self
                .piano
                .drag_pitch
                .replace(note.pitch)
                .unwrap_or(g.note.pitch);
            if note.pitch != previous {
                self.hear_note(note.pitch);
            }
        }
        let p = ui.painter_at(roll.grid);
        let lane = ui.painter_at(roll.velocity);
        let bend = match change {
            Some(Change::Bend(delta)) => delta,
            _ => 0.,
        };
        let draw = |note, selected, cents: f32| {
            let rect = roll.note_rect(note);
            if rect.intersects(roll.grid) {
                p.rect_filled(
                    rect,
                    2.,
                    if self.piano.line_ghost.is_some() {
                        MUTED.gamma_multiply(0.65)
                    } else if selected {
                        GOLD
                    } else {
                        Color32::from_rgb(155, 119, 70)
                    },
                );
                if selected {
                    p.rect_stroke(rect, 2., Stroke::new(1.0_f32, BONE), StrokeKind::Inside);
                }
                if self.piano.line_ghost.is_none() {
                    roll.paint_cents(&p, rect, cents);
                }
            }
            let xy = velocity_xy(&note);
            if roll.velocity.x_range().contains(xy.x) {
                let color = if selected {
                    GOLD
                } else {
                    GOLD.gamma_multiply(0.78)
                };
                lane.line_segment(
                    [pos2(xy.x, roll.velocity.bottom() - 2.), xy],
                    Stroke::new(1.7_f32, color),
                );
                lane.circle_filled(xy, if selected { 3.4 } else { 2.5 }, color);
            }
        };
        let left = roll.beat(roll.grid.left() - 8.);
        let right = roll.beat(roll.grid.right());
        for (i, note) in cached.visible(left, right) {
            if change.is_none() || !self.piano.selected.contains(&i) {
                draw(
                    note,
                    self.piano.selected.contains(&i),
                    cent(&cached.cents, i),
                );
            }
        }
        if let Some(change) = change {
            for &i in &self.piano.selected {
                if let Some(n) = notes.get(i) {
                    draw(moved(*n, change), true, cent(&cached.cents, i) + bend);
                }
            }
        } else if let Some(note) = ghost {
            draw(note, true, 0.);
        }
        if let Some(((g, _), note)) = gesture.zip(ghost)
            && note.length_beats > 0.
            && (commit_pointer
                || (self.preview_due() && ui.input(|i| i.pointer.delta() != Vec2::ZERO)))
        {
            let mut draft = notes.to_vec();
            if let Some(change) = change {
                for &i in &self.piano.selected {
                    if let Some(n) = draft.get_mut(i) {
                        *n = moved(*n, change);
                    }
                }
            } else {
                draft.push(note);
            }
            let bent = matches!(g.mode, Mode::Bend).then(|| {
                let mut cents = cached.cents.clone();
                cents.resize(notes.len(), 0.);
                for &i in &self.piano.selected {
                    if let Some(c) = cents.get_mut(i) {
                        *c = (*c + bend).clamp(-1200., 1200.);
                    }
                }
                cents
            });
            if commit_pointer {
                if g.index.is_none() {
                    self.piano.selected = BTreeSet::from([draft.len() - 1]);
                }
                if matches!(g.mode, Mode::Draw | Mode::Resize) {
                    self.note_length = note.length_beats;
                }
                if let Some(cents) = &bent {
                    if let Some(pitch) = self.piano.drag_pitch {
                        self.audio(AudioCommand::Key(pitch, None));
                    }
                    self.audio(AudioCommand::Bend(0.));
                    if bend != 0. {
                        self.edit(doc, tuned_project(doc, selection, clip, &draft, cents));
                    }
                } else {
                    self.save_notes(doc, selection, clip, &draft);
                }
            } else if let Some(cents) = bent.filter(|_| bend != 0.) {
                self.preview(doc, || tuned_project(doc, selection, clip, &draft, &cents));
            } else if draft != notes {
                self.preview(doc, || note_project(doc, selection, clip, &draft));
            } else if self.preview_at.take().is_some() {
                self.send(Command::Restore);
            }
        }
        if let Some(rect) = self
            .piano
            .selection_box
            .zip(pos)
            .map(|(o, p)| Rect::from_two_pos(o, p))
        {
            p.rect_filled(rect, 0., SAFFRON.gamma_multiply(0.2));
            p.rect_stroke(rect, 0., Stroke::new(1., SAFFRON), StrokeKind::Inside);
            if commit_pointer {
                self.piano.selected = notes
                    .iter()
                    .enumerate()
                    .filter(|(_, note)| rect.intersects(roll.note_rect(**note)))
                    .map(|(i, _)| i)
                    .collect();
                self.piano.selection_box = None;
            }
        }
        if commit_pointer {
            self.piano.cancel();
        }

        if r.secondary_clicked()
            && let Some((index, _)) = pos.and_then(|p| choice(p, false))
        {
            let kept = cached
                .tuned()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, n)| n);
            self.piano.selected.clear();
            self.save_tuned(doc, selection, kept);
        }
    }

    pub fn piano_keys(&mut self, ctx: &Context, doc: &Arc<Document>, paste: bool) {
        if self.piano.gesture.is_some() {
            return;
        }
        let Some((track, index, clip, cached)) = self.selected_notes(doc) else {
            return;
        };
        let selection = (track, index);
        let length = clip.loop_beats.unwrap_or(clip.length_beats);
        let notes = cached.notes.as_slice();
        let allowed = |pitch: u8, beat| {
            allows_pitch(
                doc,
                track,
                clip.start_beats + beat,
                pitch,
                self.pitch_constraint,
            )
        };
        let pressed = |mods, key| ctx.input_mut(|i| i.consume_key(mods, key));
        if pressed(Modifiers::COMMAND, Key::Num1) {
            self.piano.grid = self.piano.grid.narrower();
            ctx.request_repaint();
            return;
        }
        if pressed(Modifiers::COMMAND, Key::Num2) {
            self.piano.grid = self.piano.grid.wider();
            ctx.request_repaint();
            return;
        }
        if pressed(Modifiers::COMMAND, Key::Num3) {
            self.piano.grid = self.piano.grid.toggle_triplet();
            ctx.request_repaint();
            return;
        }
        if pressed(Modifiers::COMMAND, Key::Num4) {
            self.piano.grid = self.piano.grid.toggle_snap();
            ctx.request_repaint();
            return;
        }
        if pressed(Modifiers::COMMAND, Key::A) {
            self.piano.selected = (0..notes.len()).collect();
            ctx.request_repaint();
            return;
        }
        let copy = ctx.input(|i| {
            i.events
                .iter()
                .any(|event| matches!(event, egui::Event::Copy))
        });
        let cut = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Cut)))
            || pressed(Modifiers::COMMAND, Key::X);
        if cut || copy || pressed(Modifiers::COMMAND, Key::C) {
            let copied: Vec<_> = cached
                .tuned()
                .enumerate()
                .filter(|(i, _)| self.piano.selected.contains(i))
                .map(|(_, n)| n)
                .collect();
            if !copied.is_empty() {
                self.note_clipboard = copied;
                if cut {
                    let selected = std::mem::take(&mut self.piano.selected);
                    self.save_tuned(
                        doc,
                        selection,
                        cached
                            .tuned()
                            .enumerate()
                            .filter(|(i, _)| !selected.contains(i))
                            .map(|(_, n)| n),
                    );
                }
            }
            return;
        }
        if pressed(Modifiers::COMMAND, Key::U) && !self.piano.selected.is_empty() {
            let step = self.piano.grid.step().unwrap_or(0.25);
            let mut draft = notes.to_vec();
            for &i in &self.piano.selected {
                if let Some(note) = draft.get_mut(i) {
                    let latest = ((length - note.length_beats) / step).floor().max(0.);
                    note.start_beats = ((note.start_beats / step).round().min(latest)) * step;
                }
            }
            self.save_notes(doc, selection, clip, &draft);
            return;
        }
        if paste {
            if let Some(start) = self
                .note_clipboard
                .iter()
                .map(|n| n.start_beats)
                .reduce(f64::min)
            {
                let beat = if self.running {
                    self.position.beat
                } else {
                    self.cue
                } - clip.start_beats;
                let at = if clip.loop_beats.is_some() && (0. ..clip.length_beats).contains(&beat) {
                    beat.rem_euclid(length)
                } else {
                    beat.clamp(0., length)
                };
                let mut draft = cached.tuned().collect::<Vec<_>>();
                draft.extend(self.note_clipboard.iter().filter_map(|n| {
                    let start_beats = at + (n.start_beats - start);
                    let length_beats = n.length_beats.min(length - start_beats);
                    (length_beats >= MIN_NOTE.min(n.length_beats) && allowed(n.pitch, start_beats))
                        .then_some(nada_core::TunedNote {
                            start_beats,
                            length_beats,
                            ..*n
                        })
                }));
                if draft.len() > notes.len() {
                    self.piano.selected = (notes.len()..draft.len()).collect();
                    self.save_tuned(doc, selection, draft);
                }
            }
            return;
        }
        if !ctx.input(|i| {
            i.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        pressed: true,
                        key: Key::Delete
                            | Key::Backspace
                            | Key::D
                            | Key::E
                            | Key::ArrowUp
                            | Key::ArrowDown
                            | Key::S,
                        ..
                    }
                )
            })
        }) {
            return;
        }
        let mut draft = cached.tuned().collect::<Vec<_>>();
        if pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace) {
            if !self.piano.selected.is_empty() {
                let selected = std::mem::take(&mut self.piano.selected);
                self.save_tuned(
                    doc,
                    selection,
                    draft
                        .into_iter()
                        .enumerate()
                        .filter(|(i, _)| !selected.contains(i))
                        .map(|(_, n)| n),
                );
            }
            return;
        } else if pressed(Modifiers::COMMAND, Key::D) {
            let range = self
                .piano
                .selected
                .iter()
                .filter_map(|&i| notes.get(i))
                .fold(None, |range: Option<(f64, f64)>, n| {
                    let end = n.start_beats + n.length_beats;
                    Some(range.map_or((n.start_beats, end), |(a, b)| {
                        (a.min(n.start_beats), b.max(end))
                    }))
                });
            if let Some((start, end)) = range {
                let first = draft.len();
                for &i in &self.piano.selected {
                    if let Some(n) = draft.get(i).copied()
                        && n.start_beats + end - start + n.length_beats <= length
                    {
                        draft.push(nada_core::TunedNote {
                            start_beats: n.start_beats + end - start,
                            ..n
                        });
                    }
                }
                if draft.len() > first {
                    self.piano.selected = (first..draft.len()).collect();
                }
            }
        } else {
            let step = if pressed(Modifiers::SHIFT, Key::ArrowUp)
                || pressed(Modifiers::COMMAND, Key::ArrowUp)
            {
                12
            } else if pressed(Modifiers::SHIFT, Key::ArrowDown)
                || pressed(Modifiers::COMMAND, Key::ArrowDown)
            {
                -12
            } else if pressed(Modifiers::NONE, Key::ArrowUp) {
                1
            } else if pressed(Modifiers::NONE, Key::ArrowDown) {
                -1
            } else {
                0
            };
            if step != 0 {
                let change = group_move(
                    notes,
                    &self.piano.selected,
                    length,
                    0.,
                    step as f32,
                    allowed,
                );
                let mut pitch = None;
                for &i in &self.piano.selected {
                    if let Some(n) = draft.get_mut(i) {
                        let next = moved(notes[i], change);
                        if next.pitch != n.pitch {
                            pitch = Some(pitch.map_or(next.pitch, |p: u8| p.min(next.pitch)));
                            n.pitch = next.pitch;
                        }
                    }
                }
                if let Some(pitch) = pitch {
                    self.hear_note(pitch);
                }
            }
            if pressed(Modifiers::NONE, Key::S) || pressed(Modifiers::COMMAND, Key::E) {
                let cue = self.cue - clip.start_beats;
                for &i in &self.piano.selected {
                    if let Some(n) = draft.get(i).copied()
                        && n.start_beats < cue
                        && cue < n.start_beats + n.length_beats
                    {
                        draft[i].length_beats = cue - n.start_beats;
                        draft.push(nada_core::TunedNote {
                            start_beats: cue,
                            length_beats: n.start_beats + n.length_beats - cue,
                            ..n
                        });
                    }
                }
            }
        }
        if !cached.tuned().eq(draft.iter().copied()) {
            self.save_tuned(doc, selection, draft);
        }
    }

    fn save_tuned(
        &mut self,
        doc: &Arc<Document>,
        (track, index): (&str, usize),
        notes: impl IntoIterator<Item = nada_core::TunedNote>,
    ) {
        use std::fmt::Write as _;
        let mut project = doc.project.clone();
        let Clip::Notes(clip) = &mut project.tracks.get_mut(track).unwrap().clips[index] else {
            return;
        };
        clip.notes.clear();
        for n in notes {
            let _ = writeln!(clip.notes, "{}", n.to_line());
        }
        self.edit(doc, project);
    }

    fn save_notes(
        &mut self,
        doc: &Arc<Document>,
        (track, index): (&str, usize),
        clip: &NoteClip,
        notes: &[Note],
    ) {
        self.edit(doc, note_project(doc, (track, index), clip, notes));
    }
}

/// The project with these notes in the clip; each note keeps the cents it had.
fn note_project(
    doc: &Document,
    (track, index): (&str, usize),
    clip: &NoteClip,
    notes: &[Note],
) -> Project {
    let cached = &doc.notes[track][index];
    let cents = crate::model::carry_expression(&cached.notes, &cached.cents, notes);
    tuned_project(doc, (track, index), clip, notes, &cents)
}

fn tuned_project(
    doc: &Document,
    (track, index): (&str, usize),
    clip: &NoteClip,
    notes: &[Note],
    cents: &[f32],
) -> Project {
    let mut project = doc.project.clone();
    let mut clip = clip.clone();
    let cached = &doc.notes[track][index];
    let ornaments = crate::model::carry_expression(&cached.notes, &cached.ornaments, notes);
    clip.notes = crate::model::ornamented_text(notes, cents, &ornaments);
    project.tracks.get_mut(track).unwrap().clips[index] = Clip::Notes(clip);
    project
}

fn cent(cents: &[f32], index: usize) -> f32 {
    cents.get(index).copied().unwrap_or(0.)
}

fn pure_draw_pitch(project: &Project, pitch: u8, allowed: impl Fn(u8) -> bool) -> u8 {
    let tonic = parse_tonic_pc(&project.key);
    let steps = project_ascent(project).profile().arohana_semis;
    // Store the musical row and let the transport resolve its tuning and direction.
    // The cents column stays free for an expressive detune of the note itself.
    (pitch.saturating_sub(6)..=pitch.saturating_add(6).min(127))
        .filter(|&candidate| {
            steps.contains(&((candidate % 12 + 12 - tonic) % 12)) && allowed(candidate)
        })
        .min_by_key(|candidate| candidate.abs_diff(pitch))
        .unwrap_or(pitch)
}

fn allows_pitch(doc: &Document, track: &str, beat: f64, pitch: u8, in_key: bool) -> bool {
    let Some(instrument) = &doc.project.tracks[track].instrument else {
        return false;
    };
    if instrument.kind == "drums" {
        return instrument.pads.contains_key(&pitch.to_string());
    }
    instrument.kind == "kit"
        || !in_key
        || pitch_scale(doc.project.key_at(beat))
            .is_none_or(|(tonic, steps)| steps.contains(&((pitch % 12 + 12 - tonic) % 12)))
}

fn resize_edge(rect: Rect) -> f32 {
    rect.right() - 6_f32.min(rect.width() * 0.35)
}

fn selected_notes<'a>(
    notes: &'a [Note],
    selected: &'a BTreeSet<usize>,
) -> impl Iterator<Item = &'a Note> {
    selected.iter().filter_map(|&i| notes.get(i))
}

#[derive(Clone, Copy)]
enum Change {
    Move {
        beats: f64,
        pitch: i16,
    },
    Resize(f64),
    Velocity(f64),
    /// Cents added to each selected note; the notes themselves stay.
    Bend(f32),
}

fn moved(mut note: Note, change: Change) -> Note {
    match change {
        Change::Move { beats, pitch } => {
            note.start_beats += beats;
            note.pitch = (i16::from(note.pitch) + pitch) as u8;
        }
        Change::Resize(beats) => note.length_beats += beats,
        Change::Velocity(delta) => note.velocity = (note.velocity + delta).clamp(0., 1.),
        Change::Bend(_) => {}
    }
    note
}

fn group_move(
    notes: &[Note],
    selected: &BTreeSet<usize>,
    length: f64,
    beats: f64,
    pitch: f32,
    allowed: impl Fn(u8, f64) -> bool,
) -> Change {
    let (mut left, mut right, mut low, mut high) = (-length, length, -127i16, 127i16);
    for n in selected_notes(notes, selected) {
        left = left.max(-n.start_beats);
        right = right.min((length - n.start_beats - n.length_beats).max(0.));
        low = low.max(-i16::from(n.pitch));
        high = high.min(127 - i16::from(n.pitch));
    }
    let beats = beats.clamp(left, right);
    let mut pitch = (pitch as i16).clamp(low, high);
    if pitch != 0
        && !selected_notes(notes, selected)
            .all(|n| allowed((i16::from(n.pitch) + pitch) as u8, n.start_beats + beats))
    {
        pitch = 0;
    }
    Change::Move { beats, pitch }
}

fn group_resize(
    notes: &[Note],
    selected: &BTreeSet<usize>,
    length: f64,
    beats: f64,
    min: f64,
) -> Change {
    let (mut low, mut high) = (-length, length);
    for n in selected_notes(notes, selected) {
        low = low.max(min.min(n.length_beats) - n.length_beats);
        high = high.min((length - n.start_beats - n.length_beats).max(0.));
    }
    Change::Resize(beats.clamp(low, high))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> [Note; 2] {
        [
            Note {
                start_beats: 0.5,
                pitch: 120,
                length_beats: 1.,
                velocity: 0.8,
            },
            Note {
                start_beats: 1.5,
                pitch: 126,
                length_beats: 2.,
                velocity: 0.6,
            },
        ]
    }

    #[test]
    fn moving_a_selection_clamps_one_delta_for_the_whole_group() {
        let notes = pair();
        let selected = BTreeSet::from([0, 1]);
        let change = group_move(&notes, &selected, 4., 2., 5., |_, _| true);
        let [a, b] = notes.map(|n| moved(n, change));
        assert_eq!((a.start_beats, b.start_beats), (1., 2.));
        assert_eq!((a.pitch, b.pitch), (121, 127));

        let change = group_move(&notes, &selected, 4., -2., -127., |_, _| true);
        let [a, b] = notes.map(|n| moved(n, change));
        assert_eq!((a.start_beats, b.start_beats), (0., 1.));
        assert_eq!((a.pitch, b.pitch), (0, 6));
    }

    #[test]
    fn resizing_a_selection_clamps_one_delta_for_the_whole_group() {
        let notes = pair();
        let selected = BTreeSet::from([0, 1]);
        let change = group_resize(&notes, &selected, 4., 2., 0.25);
        assert_eq!(notes.map(|n| moved(n, change).length_beats), [1.5, 2.5]);
        let change = group_resize(&notes, &selected, 4., -2., 0.25);
        assert_eq!(notes.map(|n| moved(n, change).length_beats), [0.25, 1.25]);
    }
}

#[cfg(test)]
mod lens_tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect};
    use egui::{Event, Shape};

    #[test]
    fn hovering_each_line_shape_draws_its_notes_without_editing() {
        let mut app = TestUi::new();
        app.size = vec2(1280., 760.);
        let base = app.open_empty_project();
        let mut project = Project::default();
        let instrument = crate::model::device("synth", &project.sounds);
        let name = crate::model::add_track(&mut project, "Melodie", Some(instrument));
        project
            .tracks
            .get_mut(&name)
            .unwrap()
            .clips
            .push(Clip::Notes(NoteClip {
                start_beats: 0.,
                length_beats: 8.,
                loop_beats: None,
                notes: "0 C4+23c 1.5 0.7\n2 E4+0.022c 0.7 0.8\n4 G4 1.3 0.8\n7 D4 0.7 0.65".into(),
            }));
        app.studio.doc = Some(Arc::new(base.with_project(project.clone())));
        app.studio.switch_main_mode(MainMode::Studio);
        app.studio.select(Channel::Track(name), Some(0));
        app.studio.editor = Editor::Notes;
        app.studio.info_view = false;

        let frame = app.draw(vec![]);
        app.click(text_rect(&frame, "Vorm lijn").center());
        for shape in MotifOp::ALL
            .into_iter()
            .map(LineShape::Motif)
            .chain([LineShape::Orbit])
            .chain(SamavikaraOp::ALL.into_iter().map(LineShape::Voice))
        {
            let frame = app.draw(vec![]);
            let pos = text_rect(&frame, shape.label()).center();
            let frame = app.draw(vec![Event::PointerMoved(pos)]);
            let ghost = app.studio.piano.line_ghost.as_ref().unwrap();
            assert!(
                ghost.shape == shape && !ghost.notes.is_empty(),
                "{}",
                shape.label()
            );
            if let Some(report) = &ghost.orbit {
                let heads: Vec<_> = frame
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Circle(c)
                            if c.stroke.color == NEON
                                && c.fill == OBSIDIAN
                                && s.clip_rect.contains(c.center) =>
                        {
                            Some(c.center)
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(heads.len(), ghost.notes.len());
                let cores = frame.shapes.iter().filter(|s| matches!(&s.shape, Shape::Circle(c) if c.fill == GOLD && c.radius == 2. && heads.contains(&c.center))).count();
                assert!(!report.collision_beats.is_empty());
                assert_eq!(
                    cores,
                    ghost
                        .notes
                        .iter()
                        .filter(|n| report.collision_beats.contains(&n.start_beats))
                        .count()
                );
                assert_eq!(app.studio.doc.as_ref().unwrap().project, project);
                continue;
            }
            let visible = frame
                .shapes
                .iter()
                .filter(|s| {
                    matches!(&s.shape, Shape::Rect(r) if r.fill == NEON.gamma_multiply(0.45)
                    && s.clip_rect.contains(r.rect.center()))
                })
                .count();
            assert_eq!(visible, ghost.notes.len(), "{}", shape.label());
            if shape == LineShape::Motif(MotifOp::DoubleBreath) {
                let first_rect = |fill| {
                    frame
                        .shapes
                        .iter()
                        .filter_map(|s| match &s.shape {
                            Shape::Rect(r)
                                if r.fill == fill && s.clip_rect.contains(r.rect.center()) =>
                            {
                                Some(r.rect)
                            }
                            _ => None,
                        })
                        .min_by(|a, b| a.left().total_cmp(&b.left()))
                        .unwrap()
                };
                let original = first_rect(MUTED.gamma_multiply(0.65));
                let preview = first_rect(NEON.gamma_multiply(0.45));
                assert_eq!(preview.left(), original.left());
                assert_eq!(preview.y_range(), original.y_range());
                text_rect(&frame, "+23c");
                text_rect(&frame, "+0.022c");
            }
            assert_eq!(app.studio.doc.as_ref().unwrap().project, project);
        }
        app.draw(vec![Event::PointerMoved(pos2(2., 2.))]);
        assert!(app.studio.piano.line_ghost.is_none());
    }
}
