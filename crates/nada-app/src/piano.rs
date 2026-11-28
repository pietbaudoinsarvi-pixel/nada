use super::*;
use crate::model::{pitch_name, pitch_scale};
use eframe::egui::{
    Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Pos2, Rect, Sense, Stroke, StrokeKind,
    pos2,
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
    pub selected: Option<usize>,
    gesture: Option<Gesture>,
    key: Option<u8>,
}
impl Piano {
    pub fn cancel(&mut self) {
        self.selected = None;
        self.gesture = None;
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
        let Some((track, index, clip, notes)) = self.selected_notes(doc) else {
            frame(INK, 21, 19).show(ui, |ui| {
                ui.label(strong("Choose a note clip", 18.));
                ui.add_space(6.);
                ui.label(small("Double-click a note clip to edit it, or double-click an empty instrument lane to create one."));
            });
            return;
        };
        self.piano_toolbar(ui, doc, clip);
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
            let low = notes.iter().map(|n| n.pitch).min().unwrap_or(60);
            let high = notes.iter().map(|n| n.pitch).max().unwrap_or(72);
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
        self.piano_input(ui, doc, &track, &roll);
        self.note_input(ui, doc, (&track, index), clip, notes, &roll);
        ui.allocate_rect(area, Sense::hover());
    }

    fn selected_notes<'a>(
        &self,
        doc: &'a Document,
    ) -> Option<(String, usize, &'a NoteClip, &'a [Note])> {
        let Some(Channel::Track(track)) = &self.track else {
            return None;
        };
        let index = self.clip?;
        let Clip::Notes(clip) = doc.project.tracks.get(track)?.clips.get(index)? else {
            return None;
        };
        Some((track.clone(), index, clip, &doc.notes.get(track)?[index]))
    }

    fn piano_toolbar(&self, ui: &mut Ui, doc: &Document, clip: &NoteClip) {
        frame(PANEL, 13, 4).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                ui.label(strong("Notes", 14.));
                let key = doc.project.key_at(clip.start_beats);
                if !key.is_empty() {
                    ui.label(small(key));
                }
                if clip.loop_beats.is_some() {
                    ui.label(small("Loop pattern"));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(small("Draw on the grid · drag an edge to resize"));
                });
            });
        });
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
            .on_hover_text("Play these keys · computer keys A W S E D F T G Y H U J K");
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
        notes: &[Note],
        roll: &Roll,
    ) {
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
        let allowed = |pitch: u8| {
            doc.project.tracks[selection.0]
                .instrument
                .as_ref()
                .is_some_and(|d| d.kind != "drums" || d.pads.contains_key(&pitch.to_string()))
        };
        let begin = |this: &mut Self, origin: Pos2, velocity: bool| {
            if let Some((index, note)) = choice(origin, velocity) {
                let mode = if velocity {
                    Mode::Velocity
                } else if origin.x >= roll.note_rect(note).right() - 6. {
                    Mode::Resize
                } else {
                    Mode::Move
                };
                this.piano.selected = Some(index);
                this.piano.gesture = Some(Gesture {
                    index: Some(index),
                    origin,
                    note,
                    mode,
                });
            } else if !velocity {
                let start = this.beat(roll.beat(origin.x)).max(0.);
                let pitch = roll.pitch(origin.y);
                if start < roll.length && allowed(pitch) {
                    let note = Note {
                        start_beats: start,
                        pitch,
                        length_beats: (roll.length - start).min(0.5),
                        velocity: 0.8,
                    };
                    this.piano.gesture = Some(Gesture {
                        index: None,
                        origin,
                        note,
                        mode: Mode::Draw,
                    });
                }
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
                self.piano.selected = Some(index);
                false
            } else {
                begin(self, origin, false);
                true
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
            let min = self.grid_min().min(roll.length);
            match g.mode {
                Mode::Draw | Mode::Resize => {
                    let end = if matches!(g.mode, Mode::Draw) && dx.abs() > 0.05 {
                        n.start_beats + dx
                    } else {
                        n.start_beats + n.length_beats + dx
                    };
                    n.length_beats = (self.beat(end) - n.start_beats).clamp(
                        min.min(roll.length - n.start_beats),
                        roll.length - n.start_beats,
                    );
                }
                Mode::Move => {
                    n.start_beats = self
                        .beat(n.start_beats + dx)
                        .clamp(0., (roll.length - n.length_beats).max(0.));
                    let pitch = (i16::from(n.pitch) - ((pos.y - g.origin.y) / ROW).round() as i16)
                        .clamp(0, 127) as u8;
                    if allowed(pitch) {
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
        for (i, &note) in notes.iter().enumerate() {
            draw(
                ghost
                    .filter(|(index, _)| *index == Some(i))
                    .map_or(note, |(_, n)| n),
                self.piano.selected == Some(i),
            );
        }
        if let Some((None, note)) = ghost {
            draw(note, true);
        }
        if commit_pointer {
            self.piano.gesture = None;
            if let Some((index, note)) = ghost
                && note.length_beats > 0.
            {
                let mut draft = notes.to_vec();
                if let Some(index) = index {
                    draft[index] = note;
                } else {
                    draft.push(note);
                }
                self.piano.selected = Some(index.unwrap_or(draft.len() - 1));
                self.save_notes(doc, selection, clip, &draft);
            }
        }
        let delete = !ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(Key::Delete));
        let picked = if r.secondary_clicked() {
            pos.and_then(|p| choice(p, false)).map(|(i, _)| i)
        } else if delete {
            self.piano.selected
        } else {
            None
        };
        if let Some(index) = picked.filter(|&i| i < notes.len()) {
            let mut draft = notes.to_vec();
            draft.remove(index);
            self.piano.selected = None;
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
        let mut project = doc.project.clone();
        let mut clip = clip.clone();
        clip.notes = note_text(notes);
        project.tracks.get_mut(track).unwrap().clips[index] = Clip::Notes(clip);
        self.edit(doc, project);
    }
}
