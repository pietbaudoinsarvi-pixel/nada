use super::*;
use crate::model::{pitch_name, pitch_scale};
use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, pos2,
};

const KEYBOARD: f32 = 68.;
const ROW: f32 = 12.;
const RULER: f32 = 23.;
const VELOCITY: f32 = 48.;

#[derive(Default)]
pub struct Piano {
    initialized: bool,
    pitch: f32,
    scroll_x: f32,
    selected: BTreeSet<usize>,
    selection_box: Option<Pos2>,
    gesture: Option<Gesture>,
    key: Option<u8>,
}
impl Piano {
    pub fn cancel(&mut self) {
        self.selection_box = None;
        self.gesture = None;
    }
    pub fn pressed_key(&self) -> Option<u8> {
        self.key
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
}

struct Roll {
    keys: Rect,
    grid: Rect,
    velocity: Rect,
    zero: f32,
    zoom: f32,
    highest: f32,
    length: f64,
}

impl Roll {
    fn x(&self, beat: f64) -> f32 {
        self.zero + beat as f32 * self.zoom
    }
    fn y(&self, pitch: u8) -> f32 {
        self.grid.top() + (self.highest - f32::from(pitch)) * ROW
    }
    fn beat(&self, x: f32) -> f64 {
        f64::from((x - self.zero) / self.zoom).max(0.)
    }
    fn pitch(&self, y: f32) -> u8 {
        (self.highest - ((y - self.grid.top()) / ROW).floor()).clamp(0., 127.) as u8
    }
    fn note_rect(&self, note: Note) -> Rect {
        let x = self.x(note.start_beats);
        let y = self.y(note.pitch) + 1.;
        Rect::from_min_max(
            pos2(x, y),
            pos2(
                self.x(note.start_beats + note.length_beats).max(x + 3.),
                y + ROW - 2.,
            ),
        )
    }
}

impl Studio {
    pub fn piano_panel(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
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
                ui.label(strong("Choose an instrument track", 18.));
                ui.label(small("Double-click a note clip to edit it."));
            });
            return;
        };
        let (quantise, constrain) = self.piano_toolbar(ui, doc, clip, selection.is_some());
        self.pitch_constraint ^= constrain;
        if quantise && let Some((track, index, clip, notes)) = &selection {
            let mut draft = notes.notes.clone();
            for &i in &self.piano.selected {
                if let Some(note) = draft.get_mut(i) {
                    let end = clip.loop_beats.unwrap_or(clip.length_beats);
                    let latest = ((end - note.length_beats) * 4.).floor().max(0.);
                    note.start_beats = (note.start_beats * 4.).round().min(latest) * 0.25;
                }
            }
            self.save_notes(doc, (track, *index), clip, &draft);
        }
        let area = ui.available_rect_before_wrap();
        if area.height() < RULER + VELOCITY + ROW * 2. || area.width() < KEYBOARD + 50. {
            return;
        }
        let grid = Rect::from_min_max(
            pos2(area.left() + KEYBOARD, area.top() + RULER),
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
            let (low, high) = if notes.notes.is_empty() {
                (60, 72)
            } else {
                (notes.low, notes.high)
            };
            let center = (f32::from(low) + f32::from(high)) * 0.5;
            self.piano.pitch = (center + grid.height() / (ROW * 2.)).ceil();
            self.piano.initialized = true;
        }
        let length = clip.loop_beats.unwrap_or(clip.length_beats);
        let zoom = self.zoom.max(32.);
        if ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| area.contains(p))
        {
            let (scroll, shift) = ui.input(|i| (i.smooth_scroll_delta(), i.modifiers.shift));
            if shift {
                self.piano.scroll_x -= scroll.y + scroll.x;
            } else {
                self.piano.scroll_x -= scroll.x;
                self.piano.pitch += scroll.y / (ROW * 2.);
            }
        }
        self.piano.pitch = self
            .piano
            .pitch
            .clamp((grid.height() / ROW).ceil() - 1., 127.);
        let max_scroll = (length as f32 * zoom - grid.width()).max(0.);
        self.piano.scroll_x = self.piano.scroll_x.clamp(0., max_scroll);
        let zero = grid.left() - self.piano.scroll_x;
        let roll = Roll {
            grid,
            keys,
            velocity,
            zero,
            zoom,
            highest: self.piano.pitch.floor(),
            length,
        };
        let cursor_beat = self.position.beat - clip.start_beats;
        self.paint_roll(ui, doc, clip, &roll, area, cursor_beat);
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
            let r = ui.interact(ruler, Id::unique("piano_ruler"), Sense::click_and_drag());
            if r.clicked()
                && let Some(p) = r.interact_pointer_pos()
            {
                self.piano_focus = true;
                self.locate(clip.start_beats + self.beat(roll.beat(p.x)));
            }
            if r.drag_stopped()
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
        self.piano_input(ui, doc, track, &roll);
        if let Some((_, index, _, _)) = selection {
            self.note_input(ui, doc, (track, index), clip, notes, &roll);
        } else {
            let response = ui.interact(roll.grid, Id::unique("empty_piano"), Sense::click());
            if response.double_clicked() {
                self.new_note_clip(doc, &Channel::Track(track.into()), self.cue);
            } else {
                ui.painter_at(roll.grid).text(
                    roll.grid.center(),
                    Align2::CENTER_CENTER,
                    "Double-click to create a note clip",
                    FontId::proportional(13.),
                    MUTED,
                );
            }
        }
        ui.allocate_rect(area, Sense::hover());
    }

    fn selected_notes<'a>(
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
        doc: &Document,
        clip: &NoteClip,
        editable: bool,
    ) -> (bool, bool) {
        let mut quantise = false;
        let mut constrain = false;
        frame(PANEL, 13, 4).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                if action(ui, "Select", !self.draw_tool)
                    .on_hover_text("Select · 1")
                    .clicked()
                {
                    self.draw_tool = false;
                    self.piano_focus = true;
                }
                if action(ui, "Draw", self.draw_tool)
                    .on_hover_text("Draw · 2")
                    .clicked()
                {
                    self.draw_tool = true;
                    self.piano_focus = true;
                }
                quantise = ui
                    .add_enabled(
                        editable && !self.piano.selected.is_empty(),
                        egui::Button::new("Quantise"),
                    )
                    .on_hover_text("Snap selected starts to the quarter-beat grid")
                    .clicked();
                let key = doc.project.key_at(clip.start_beats);
                constrain = action(ui, "In key", self.pitch_constraint)
                    .on_hover_text("Keep new or moved notes in the section key")
                    .clicked();
                if !key.is_empty() {
                    ui.label(small(key));
                }
                if clip.loop_beats.is_some() {
                    ui.label(small("Loop pattern"));
                }
            });
        });
        (quantise, constrain)
    }

    fn paint_roll(
        &self,
        ui: &Ui,
        doc: &Document,
        clip: &NoteClip,
        roll: &Roll,
        area: Rect,
        beat: f64,
    ) {
        let p = ui.painter_at(area);
        p.rect_filled(area, 0., DARK);
        p.rect_filled(roll.grid, 0., FIELD);
        p.rect_filled(roll.velocity, 0., FIELD);
        let notes_area = ui.painter_at(roll.grid);
        let keyboard = ui.painter_at(roll.keys);
        let left = roll.beat(roll.grid.left()).max(0.);
        let right = roll.beat(roll.grid.right()).min(roll.length);
        let mut boundaries = vec![left, right];
        for section in doc.project.sections.values() {
            let start = section.start_beats - clip.start_beats;
            let end = start + section.length_beats;
            if left < start && start < right {
                boundaries.push(start);
            }
            if left < end && end < right {
                boundaries.push(end);
            }
        }
        boundaries.sort_by(f64::total_cmp);
        let ranges: Vec<_> = boundaries
            .windows(2)
            .map(|pair| {
                (
                    pair[0],
                    pair[1],
                    pitch_scale(
                        doc.project
                            .key_at(clip.start_beats + (pair[0] + pair[1]) * 0.5),
                    ),
                )
            })
            .collect();
        let bottom = roll.pitch(roll.grid.bottom());
        for pitch in bottom..=roll.highest as u8 {
            let y = roll.y(pitch);
            let pc = pitch % 12;
            let black = matches!(pc, 1 | 3 | 6 | 8 | 10);
            let key = Rect::from_min_size(pos2(roll.keys.left(), y), vec2(KEYBOARD, ROW));
            let pressed = self.piano.key == Some(pitch) || self.held_keys.contains(&pitch);
            keyboard.rect_filled(
                key,
                0.,
                if pressed {
                    SAFFRON
                } else if black {
                    RAISED
                } else {
                    Color32::from_rgb(116, 104, 88)
                },
            );
            if black {
                keyboard.rect_filled(
                    Rect::from_min_size(key.min, vec2(KEYBOARD * 0.60, ROW - 1.)),
                    0.,
                    DARK,
                );
            }
            if pc == 0 || pressed {
                keyboard.text(
                    pos2(key.right() - 7., key.center().y),
                    Align2::RIGHT_CENTER,
                    pitch_name(pitch),
                    FontId::proportional(10.),
                    BONE,
                );
            }
            keyboard.hline(key.x_range(), key.bottom(), Stroke::new(1.0_f32, DARK));
            let base = if black { FIELD } else { PANEL };
            notes_area.rect_filled(
                Rect::from_min_max(pos2(roll.grid.left(), y), pos2(roll.grid.right(), y + ROW)),
                0.,
                base,
            );
            for (start, end, key) in &ranges {
                if let Some((tonic, notes)) = key {
                    let interval = (pc + 12 - tonic) % 12;
                    if notes.contains(&interval) {
                        let r = Rect::from_min_max(
                            pos2(roll.x(*start), y),
                            pos2(roll.x(*end), y + ROW),
                        );
                        notes_area.rect_filled(
                            r,
                            0.,
                            if interval == 0 {
                                Color32::from_rgb(66, 52, 36)
                            } else {
                                Color32::from_rgb(48, 42, 34)
                            },
                        );
                    }
                }
            }
            notes_area.hline(
                roll.grid.x_range(),
                y,
                Stroke::new(1.0_f32, if pc == 0 { LINE } else { SOFT_LINE }),
            );
        }
        let tempo_grid = ui.painter_at(Rect::from_min_max(
            pos2(roll.grid.left(), area.top()),
            pos2(roll.grid.right(), roll.velocity.bottom()),
        ));
        let bar = bar_beats(&doc.project);
        let spacing = if roll.zoom > 85. { 0.25 } else { 1. };
        let start = (left / spacing).floor();
        let end = (right / spacing).ceil();
        for i in (start as i64)..=(end as i64) {
            let b = i as f64 * spacing;
            tempo_grid.vline(
                roll.x(b),
                roll.grid.top()..=roll.velocity.bottom(),
                Stroke::new(1.0_f32, SOFT_LINE),
            );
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
            "Velocity",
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
        let resp = ui
            .interact(roll.keys, Id::unique("piano_keys"), Sense::drag())
            .on_hover_text("Play these keys · computer keys A W C E D F T B Y H U J K");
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
                    if p.x >= rect.right() - 6. {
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
                } else if origin.x >= roll.note_rect(note).right() - 6. {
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
                let start = this.beat(roll.beat(origin.x)).max(0.);
                let pitch = roll.pitch(origin.y);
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
        let ghost = self.piano.gesture.zip(pos).map(|(g, pos)| {
            let mut n = g.note;
            let dx = f64::from((pos.x - g.origin.x) / roll.zoom);
            let free = ui.input(|i| i.modifiers.alt);
            let snap = |beat| if free { beat } else { self.beat(beat) };
            let min = (if free { 0.001 } else { self.grid_min() }).min(roll.length);
            match g.mode {
                Mode::Draw | Mode::Resize => {
                    let duration = if matches!(g.mode, Mode::Draw) && dx.abs() <= 0.05 {
                        n.length_beats
                    } else {
                        let end = if matches!(g.mode, Mode::Draw) {
                            n.start_beats + dx
                        } else {
                            n.start_beats + n.length_beats + dx
                        };
                        snap(end) - n.start_beats
                    };
                    n.length_beats = duration.clamp(
                        min.min(roll.length - n.start_beats),
                        roll.length - n.start_beats,
                    );
                }
                Mode::Move => {
                    n.start_beats =
                        snap(n.start_beats + dx).clamp(0., (roll.length - n.length_beats).max(0.));
                    let pitch = (i16::from(n.pitch) - ((pos.y - g.origin.y) / ROW).round() as i16)
                        .clamp(0, 127) as u8;
                    if allowed(pitch, n.start_beats) {
                        n.pitch = pitch;
                    }
                }
                Mode::Velocity => {
                    n.velocity = f64::from(
                        ((roll.velocity.bottom() - 3. - pos.y) / (roll.velocity.height() - 7.))
                            .clamp(0., 1.),
                    )
                }
            }
            (g.index, n)
        });
        let p = ui.painter_at(roll.grid);
        let lane = ui.painter_at(roll.velocity);
        let draw = |note, selected| {
            let rect = roll.note_rect(note);
            if rect.intersects(roll.grid) {
                p.rect_filled(
                    rect,
                    2.,
                    if selected {
                        GOLD
                    } else {
                        Color32::from_rgb(155, 119, 70)
                    },
                );
                if selected {
                    p.rect_stroke(rect, 2., Stroke::new(1.0_f32, BONE), StrokeKind::Inside);
                }
            }
            let xy = velocity_xy(&note);
            if roll.velocity.x_range().contains(xy.x) {
                let color = if selected {
                    GOLD
                } else {
                    Color32::from_rgb(147, 112, 67)
                };
                lane.line_segment(
                    [pos2(xy.x, roll.velocity.bottom() - 2.), xy],
                    Stroke::new(1.3_f32, color),
                );
                lane.circle_filled(xy, if selected { 3.4 } else { 2.5 }, color);
            }
        };
        let moved = |i: usize, note: Note| {
            let Some((Some(index), changed)) = ghost else {
                return note;
            };
            if i == index {
                return changed;
            }
            if matches!(self.piano.gesture.map(|g| g.mode), Some(Mode::Velocity))
                && self.piano.selected.contains(&i)
            {
                return Note {
                    velocity: (note.velocity + changed.velocity - notes[index].velocity)
                        .clamp(0., 1.),
                    ..note
                };
            }
            note
        };
        let left = roll.beat(roll.grid.left() - 8.);
        let right = roll.beat(roll.grid.right());
        let dragged = ghost.and_then(|(i, _)| i);
        for (i, note) in cached.visible(left, right) {
            if dragged != Some(i) {
                draw(moved(i, note), self.piano.selected.contains(&i));
            }
        }
        if let Some((Some(i), note)) = ghost {
            draw(note, self.piano.selected.contains(&i));
        }
        if let Some((None, note)) = ghost {
            draw(note, true);
        }
        if let Some((index, note)) = ghost
            && note.length_beats > 0.
            && (commit_pointer
                || (self.preview_due() && ui.input(|i| i.pointer.delta() != Vec2::ZERO)))
        {
            let mut draft: Vec<_> = notes
                .iter()
                .copied()
                .enumerate()
                .map(|(i, n)| moved(i, n))
                .collect();
            if index.is_none() {
                draft.push(note);
            }
            let project = note_project(doc, selection, clip, &draft);
            if commit_pointer {
                if index.is_none() {
                    self.piano.selected = BTreeSet::from([draft.len() - 1]);
                }
                if matches!(
                    self.piano.gesture.map(|g| g.mode),
                    Some(Mode::Draw | Mode::Resize)
                ) {
                    self.note_length = note.length_beats;
                }
                self.edit(doc, project);
            } else if draft != notes {
                self.preview(doc, || project);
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
            self.piano.gesture = None;
        }

        if r.secondary_clicked()
            && let Some((index, _)) = pos.and_then(|p| choice(p, false))
        {
            let mut draft = notes.to_vec();
            draft.remove(index);
            self.piano.selected.clear();
            self.save_notes(doc, selection, clip, &draft);
        }
    }

    pub fn piano_keys(&mut self, ctx: &Context, doc: &Arc<Document>) {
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
        if !ctx.input(|i| {
            i.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        pressed: true,
                        key: Key::Delete
                            | Key::Backspace
                            | Key::D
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
        let mut draft = notes.to_vec();
        if pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace) {
            draft = draft
                .into_iter()
                .enumerate()
                .filter(|(i, _)| !self.piano.selected.contains(i))
                .map(|(_, n)| n)
                .collect();
            self.piano.selected.clear();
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
                    if let Some(n) = notes.get(i)
                        && n.start_beats + end - start + n.length_beats <= length
                    {
                        draft.push(Note {
                            start_beats: n.start_beats + end - start,
                            ..*n
                        });
                    }
                }
                if draft.len() > first {
                    self.piano.selected = (first..draft.len()).collect();
                }
            }
        } else {
            let step = if pressed(Modifiers::SHIFT, Key::ArrowUp) {
                12
            } else if pressed(Modifiers::SHIFT, Key::ArrowDown) {
                -12
            } else if pressed(Modifiers::NONE, Key::ArrowUp) {
                1
            } else if pressed(Modifiers::NONE, Key::ArrowDown) {
                -1
            } else {
                0
            };
            if step != 0 {
                for &i in &self.piano.selected {
                    if let Some(n) = draft.get_mut(i) {
                        let pitch = (i16::from(n.pitch) + step).clamp(0, 127) as u8;
                        if allowed(pitch, n.start_beats) {
                            n.pitch = pitch;
                        }
                    }
                }
            }
            if pressed(Modifiers::NONE, Key::S) {
                let cue = self.cue - clip.start_beats;
                for &i in &self.piano.selected {
                    if let Some(n) = notes.get(i)
                        && n.start_beats < cue
                        && cue < n.start_beats + n.length_beats
                    {
                        draft[i].length_beats = cue - n.start_beats;
                        draft.push(Note {
                            start_beats: cue,
                            length_beats: n.start_beats + n.length_beats - cue,
                            ..*n
                        });
                    }
                }
            }
        }
        if draft != notes {
            self.save_notes(doc, selection, clip, &draft);
        }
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

fn note_project(
    doc: &Document,
    (track, index): (&str, usize),
    clip: &NoteClip,
    notes: &[Note],
) -> Project {
    let mut project = doc.project.clone();
    let mut clip = clip.clone();
    clip.notes = note_text(notes);
    project.tracks.get_mut(track).unwrap().clips[index] = Clip::Notes(clip);
    project
}

fn allows_pitch(doc: &Document, track: &str, beat: f64, pitch: u8, in_key: bool) -> bool {
    if in_key
        && let Some((tonic, steps)) = pitch_scale(doc.project.key_at(beat))
        && !steps.contains(&((pitch % 12 + 12 - tonic) % 12))
    {
        return false;
    }
    doc.project.tracks[track]
        .instrument
        .as_ref()
        .is_some_and(|d| d.kind != "drums" || d.pads.contains_key(&pitch.to_string()))
}
