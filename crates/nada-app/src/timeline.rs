use super::*;
use crate::{
    model::{
        add_track, clip_range, device, remove_channel, rename_channel, set_start, trim_clip, unique,
    },
    panels::SoundDrag,
    rack::{setting, unit, value_at},
};
use eframe::egui::{
    Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Painter, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, UiBuilder, pos2,
};
use nada_core::{
    SAMPLE_RATE,
    devices::Control,
    project::{AudioClip, Bus, Device, Pad, Section, Setting, resolve_target},
};

const HEADER: f32 = 211.;
const ROW: f32 = 47.;
const LANE: f32 = 60.;
const SECTION: f32 = 27.;
const RULER: f32 = 27.;

#[derive(Clone, Copy)]
enum Edge {
    Move,
    Repeat,
    Left,
    Right,
}

#[derive(Clone)]
pub struct Gesture {
    kind: DragKind,
    edge: Edge,
    origin: Pos2,
    start: f64,
    end: f64,
}
#[derive(Clone)]
enum DragKind {
    Clip(String, usize),
    Section(String),
    Loop,
}
pub struct AutomationDrag {
    index: usize,
    origin: (f64, Setting),
}

struct Chart {
    area: Rect,
    body: Rect,
    x0: f32,
    beats: f32,
    scroll: f32,
}

impl Chart {
    fn x(&self, beat: f64) -> f32 {
        (beat as f32 * self.beats).mul_add(1., self.x0)
    }
    fn beat(&self, x: f32) -> f64 {
        f64::from((x - self.x0) / self.beats)
    }
    fn row(&self, y: f32, height: f32) -> Rect {
        Rect::from_min_size(
            pos2(self.area.left(), self.body.top() + y - self.scroll),
            vec2(self.area.width(), height),
        )
    }
}

impl Studio {
    pub fn arrangement(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let mut zoom_slider = self.zoom;
        let (top, _) = ui.allocate_exact_size(vec2(ui.available_width(), 49.), Sense::hover());
        ui.scope_builder(
            UiBuilder::new().max_rect(top.shrink2(vec2(14., 5.))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.;
                    ui.label(strong(title(doc), 20.));
                    ui.add_space(9.);
                    ui.label(label("ARRANGEMENT"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let add = ui.menu_button("+ Track", |ui| {
                            for (label, instrument) in [
                                (
                                    "Instrument track",
                                    Some(device("synth", &doc.project.sounds)),
                                ),
                                ("Audio track", None),
                            ] {
                                if ui.button(label).clicked() {
                                    let mut project = doc.project.clone();
                                    let name = add_track(
                                        &mut project,
                                        if instrument.is_some() {
                                            "keys"
                                        } else {
                                            "audio"
                                        },
                                        instrument,
                                    );
                                    self.select(Channel::Track(name), None);
                                    self.edit(doc, project);
                                    ui.close();
                                }
                            }
                            if ui.button("Return track").clicked() {
                                let mut project = doc.project.clone();
                                let name = unique("return", |n| project.returns.contains_key(n));
                                project.returns.insert(name.clone(), Bus::default());
                                if !project.return_order.is_empty() {
                                    project.return_order.push(name.clone());
                                }
                                self.select(Channel::Return(name), None);
                                self.edit(doc, project);
                                ui.close();
                            }
                        });
                        if let Some(sound) = add.response.dnd_release_payload::<SoundDrag>() {
                            self.drop_sound(doc, &sound.0, None, None);
                        }
                        add.response
                            .on_hover_text("Add a track or drop a sound here to make a sampler");
                        if action(ui, "Snap", self.snap)
                            .on_hover_text("Snap to the quarter-beat grid")
                            .clicked()
                        {
                            self.snap = !self.snap;
                        }
                        if action(ui, "Follow", self.follow && !self.follow_suspended)
                            .on_hover_text("Follow playback by pages")
                            .clicked()
                        {
                            self.follow = !self.follow || self.follow_suspended;
                            self.follow_suspended = false;
                        }
                        ui.spacing_mut().slider_width = 86.;
                        ui.add(
                            egui::Slider::new(&mut zoom_slider, 12.0..=220.)
                                .logarithmic(true)
                                .show_value(false),
                        )
                        .on_hover_text("Horizontal zoom · Ctrl+wheel or = / −");
                        ui.label(small("Zoom"));
                    });
                });
            },
        );

        let area = ui.available_rect_before_wrap();
        let w = area.width();
        let h = area.height();
        if w < HEADER + 55. || h < SECTION + RULER + 30. {
            return;
        }
        let channels: Vec<_> = doc
            .project
            .order
            .iter()
            .cloned()
            .map(Channel::Track)
            .chain(doc.project.ordered_returns().cloned().map(Channel::Return))
            .chain([Channel::Master])
            .collect();
        let mut rows = Vec::with_capacity(channels.len());
        let mut total = 0.;
        for channel in channels {
            let automation = self
                .automation
                .as_ref()
                .is_some_and(|(track, _)| track == &channel);
            let height = ROW
                + doc
                    .clip_layer_count
                    .get(channel.name())
                    .copied()
                    .unwrap_or(0) as f32
                    * 12.;
            rows.push((channel, total, automation, height));
            total += height + if automation { LANE } else { 0. };
        }
        let body = Rect::from_min_max(
            pos2(area.left(), area.top() + SECTION + RULER),
            area.max - vec2(10., 16.),
        );
        let grid = Rect::from_min_max(pos2(body.left() + HEADER, body.top()), body.max);
        let bar = bar_beats(&doc.project);
        let pointer = ui.ctx().pointer_hover_pos().filter(|p| area.contains(*p));
        self.timeline_pivot = pointer.map_or(grid.width() * 0.5, |p| {
            (p.x - grid.left()).clamp(0., grid.width())
        });
        if zoom_slider != self.zoom {
            self.zoom_at(zoom_slider / self.zoom, self.timeline_pivot);
        }
        if pointer.is_some() {
            let (scroll, modifiers) = ui.input(|i| (i.smooth_scroll_delta(), i.modifiers));
            if modifiers.command && scroll.y != 0. {
                self.zoom_at((scroll.y * 0.003).exp(), self.timeline_pivot);
            } else if scroll != Vec2::ZERO {
                self.follow_suspended = true;
                if modifiers.shift {
                    self.timeline_scroll.x -= scroll.y + scroll.x;
                } else {
                    self.timeline_scroll.x -= scroll.x;
                    self.timeline_scroll.y -= scroll.y;
                }
            }
        }
        if self.running && self.follow && !self.follow_suspended && self.arrange_gesture.is_none() {
            let play = self.position.beat as f32 * self.zoom;
            if play < self.timeline_scroll.x || play >= self.timeline_scroll.x + grid.width() {
                self.timeline_scroll.x = (play / grid.width()).floor() * grid.width();
            }
        }
        let max_x = ((doc.end + 4. * bar).min(1.0e9) as f32 * self.zoom - grid.width()).max(0.);
        let max_y = (total - body.height()).max(0.);
        self.timeline_scroll.x = self.timeline_scroll.x.clamp(0., max_x);
        self.timeline_scroll.y = self.timeline_scroll.y.clamp(0., max_y);
        let chart = Chart {
            area,
            body,
            x0: grid.left() - self.timeline_scroll.x,
            beats: self.zoom,
            scroll: self.timeline_scroll.y,
        };

        let p = ui.painter_at(area);
        p.rect_filled(grid, 0., FIELD);
        p.rect_filled(
            Rect::from_min_max(area.min, pos2(grid.left(), body.bottom())),
            0.,
            PANEL,
        );
        p.vline(grid.left(), area.y_range(), Stroke::new(1.0_f32, LINE));
        let mut body_ui = ui.new_child(UiBuilder::new().id_salt("track_rows").max_rect(body));
        body_ui.set_clip_rect(body);
        let grid_painter = ui.painter_at(grid);
        self.draw_time_grid(&grid_painter, &chart, grid, bar);

        let target = self.arrange_gesture.as_ref().and_then(|drag| {
            let pointer = ui
                .ctx()
                .pointer_interact_pos()
                .or_else(|| ui.input(|i| i.pointer.latest_pos()))?;
            Some(self.drag_target(
                doc,
                &chart,
                &rows,
                drag,
                pointer,
                ui.input(|i| i.modifiers.alt),
            ))
        });
        self.sections(ui, doc, &chart, grid, target);
        self.ruler(ui, &chart, grid, bar, target);

        let mut clip_hits = Vec::new();
        for (lane, (channel, y, automation, height)) in rows.iter().enumerate() {
            let row = chart.row(*y, *height);
            if !row
                .expand2(vec2(0., if *automation { LANE } else { 0. }))
                .intersects(body)
            {
                continue;
            }
            let header = Rect::from_min_max(row.min, pos2(grid.left(), row.top() + ROW));
            if header.intersects(body) {
                self.track_header(&mut body_ui, doc, channel, header);
            }
            let track_grid = Rect::from_min_max(
                pos2(grid.left(), row.top()),
                pos2(grid.right(), row.bottom()),
            );
            if track_grid.intersects(grid) {
                let id = Id::unique(("track_lane", channel));
                let resp =
                    body_ui.interact(track_grid.intersect(grid), id, Sense::click_and_drag());
                grid_painter.hline(
                    grid.x_range(),
                    row.bottom(),
                    Stroke::new(1.0_f32, SOFT_LINE),
                );
                if resp.clicked() {
                    self.piano_focus = false;
                    self.select(channel.clone(), None);
                }
                if resp.drag_started() && self.arrange_gesture.is_none() && !self.draw_tool {
                    self.piano_focus = false;
                    self.timeline_box = ui.input(|i| i.pointer.press_origin());
                }
                if let Some(track) = channel.track(&doc.project) {
                    let clicked_beat = resp
                        .interact_pointer_pos()
                        .map_or(self.position.beat, |p| chart.beat(p.x));
                    if resp.double_clicked() || (resp.clicked() && self.draw_tool) {
                        self.new_note_clip(doc, channel, self.beat(clicked_beat).max(0.));
                    }
                    resp.context_menu(|ui| {
                        if ui.button("New note clip here").clicked() {
                            self.new_note_clip(
                                doc,
                                channel,
                                self.beat(chart.beat(
                                    ui.ctx().pointer_latest_pos().map_or(grid.left(), |p| p.x),
                                ))
                                .max(0.),
                            );
                            ui.close();
                        }
                    });
                    let name = channel.name();
                    for (index, clip) in track.clips.iter().enumerate() {
                        let (start, length) = clip_range(clip);
                        let active = self
                            .clips_selected
                            .iter()
                            .any(|(track, clip)| track == name && *clip == index)
                            || (self.track.as_ref() == Some(channel) && self.clip == Some(index));
                        let drag = self.arrange_gesture.as_ref().filter(|g| matches!(&g.kind, DragKind::Clip(track, i) if track == name && *i == index));
                        let (start, end) = if let (Some(_), Some((a, b, _))) = (drag, target) {
                            (a, b)
                        } else if let (Some(gesture), Some((a, _, _))) =
                            (&self.arrange_gesture, target)
                            && matches!(gesture.kind, DragKind::Clip(..))
                            && matches!(gesture.edge, Edge::Move)
                            && active
                        {
                            let moved = start + a - gesture.start;
                            (moved, moved + length)
                        } else {
                            (start, start + length)
                        };
                        let new_row = if drag.is_some() {
                            target
                                .and_then(|(_, _, index)| index)
                                .and_then(|i| rows.get(i))
                                .map(|(_, y, _, _)| chart.row(*y, ROW))
                                .unwrap_or(row)
                        } else {
                            row
                        };
                        let x1 = chart.x(start);
                        let x2 = chart.x(end);
                        let stack = doc.clip_layers[name][index] as f32;
                        let bounds = Rect::from_min_max(
                            pos2(x1, new_row.top() + 4. + stack * 12.),
                            pos2(x2.max(x1 + 6.), new_row.top() + ROW - 4. + stack * 12.),
                        );
                        if !bounds.intersects(grid) && drag.is_none() {
                            continue;
                        }
                        if self.timeline_box.is_some() {
                            clip_hits.push((name.to_owned(), index, bounds.intersect(grid)));
                        }
                        self.clip_widget(
                            &mut body_ui,
                            doc,
                            &chart,
                            grid,
                            channel,
                            index,
                            clip,
                            bounds,
                            active,
                            lane,
                        );
                    }
                    let live_clip = self
                        .take
                        .as_ref()
                        .filter(|take| take.channel == name && take.count.is_none())
                        .map(|take| (take.start, self.position.beat.max(take.start)))
                        .or_else(|| {
                            self.audio_progress
                                .as_ref()
                                .filter(|(track, _, _)| track == name)
                                .map(|(_, start, duration)| (*start, *start + *duration))
                        });
                    if let Some((start, end)) = live_clip {
                        let rect = Rect::from_min_max(
                            pos2(chart.x(start), row.top() + 4.),
                            pos2(chart.x(end).max(chart.x(start) + 6.), row.bottom() - 4.),
                        )
                        .intersect(grid);
                        if rect.is_positive() {
                            grid_painter.rect_filled(rect, 3., SAFFRON.gamma_multiply(0.38));
                            grid_painter.rect_stroke(
                                rect,
                                3.,
                                Stroke::new(1., SAFFRON),
                                StrokeKind::Inside,
                            );
                        }
                    }
                }
                if let Some(payload) = resp.dnd_release_payload::<SoundDrag>() {
                    let beat = ui
                        .ctx()
                        .pointer_interact_pos()
                        .map_or(self.position.beat, |p| chart.beat(p.x));
                    self.drop_sound(
                        doc,
                        &payload.0,
                        Some(channel),
                        Some(self.beat(beat).max(0.)),
                    );
                }
            }
            if *automation {
                self.automation_lane(&mut body_ui, doc, channel, &chart, grid, *y + *height);
            }
        }
        if let Some(origin) = self.timeline_box
            && let Some(pointer) = ui.ctx().pointer_latest_pos()
        {
            let selection = Rect::from_two_pos(origin, pointer).intersect(grid);
            grid_painter.rect_filled(selection, 0., SAFFRON.gamma_multiply(0.18));
            grid_painter.rect_stroke(selection, 0., Stroke::new(1., SAFFRON), StrokeKind::Inside);
            if ui.input(|i| i.pointer.primary_released()) {
                let found: BTreeSet<_> = clip_hits
                    .into_iter()
                    .filter(|(_, _, rect)| rect.is_positive() && selection.intersects(*rect))
                    .map(|(name, index, _)| (name, index))
                    .collect();
                if let Some((name, index)) = found.first() {
                    self.select(Channel::Track(name.clone()), Some(*index));
                }
                self.clips_selected = found;
                self.timeline_box = None;
            }
        }
        let content_end =
            (body.top() + total - self.timeline_scroll.y).clamp(body.top(), body.bottom());
        let empty = Rect::from_min_max(pos2(grid.left(), content_end), grid.max);
        if empty.is_positive() {
            let resp = body_ui.interact(empty, Id::unique("empty_arrangement"), Sense::drag());
            if resp.drag_started() && self.arrange_gesture.is_none() && !self.draw_tool {
                self.piano_focus = false;
                self.timeline_box = ui.input(|i| i.pointer.press_origin());
            }
            if let Some(payload) = resp.dnd_release_payload::<SoundDrag>() {
                let at = ui
                    .ctx()
                    .pointer_interact_pos()
                    .map_or(self.position.beat, |p| chart.beat(p.x));
                self.drop_sound(doc, &payload.0, None, Some(self.beat(at).max(0.)));
            }
        }
        if grid.x_range().contains(chart.x(self.position.beat)) {
            let x = chart.x(self.position.beat);
            p.vline(
                x,
                (area.top() + SECTION)..=body.bottom(),
                Stroke::new(1.35_f32, SAFFRON),
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    pos2(x - 4., area.top() + SECTION),
                    pos2(x + 4., area.top() + SECTION),
                    pos2(x, area.top() + SECTION + 7.),
                ],
                SAFFRON,
                Stroke::NONE,
            ));
        }
        if let (Some(gesture), Some((start, end, destination))) =
            (self.arrange_gesture.clone(), target)
        {
            if ui.input(|i| i.pointer.primary_released()) {
                self.arrange_gesture = None;
                self.finish_arrange(doc, &rows, gesture, start, end, destination);
            } else if let DragKind::Clip(name, index) = &gesture.kind
                && matches!(gesture.edge, Edge::Move)
                && self.preview_due()
                && ui.input(|i| i.pointer.delta() != Vec2::ZERO)
            {
                let mut project = doc.project.clone();
                self.move_selection(
                    doc,
                    &mut project,
                    name,
                    *index,
                    destination.and_then(|i| rows.get(i).map(|r| &r.0)),
                    start,
                );
                self.preview(doc, || project);
            }
        } else if ui.input(|i| i.pointer.primary_released()) {
            self.arrange_gesture = None;
        }

        let hbar = Rect::from_min_max(
            pos2(grid.left() + 2., body.bottom() + 4.),
            pos2(grid.right() - 2., area.bottom() - 4.),
        );
        if let Some(v) = scrollbar(
            ui,
            hbar,
            "timeline_h",
            self.timeline_scroll.x,
            max_x,
            grid.width(),
            true,
        ) {
            self.follow_suspended |= self.timeline_scroll.x != v;
            self.timeline_scroll.x = v;
        }
        let vbar = Rect::from_min_max(
            pos2(grid.right() + 2., body.top()),
            pos2(area.right() - 2., body.bottom()),
        );
        if let Some(v) = scrollbar(
            ui,
            vbar,
            "timeline_v",
            self.timeline_scroll.y,
            max_y,
            body.height(),
            false,
        ) {
            self.follow_suspended |= self.timeline_scroll.y != v;
            self.timeline_scroll.y = v;
        }

        ui.allocate_rect(area, Sense::hover());
    }

    pub fn arrangement_keys(&mut self, ctx: &Context, doc: &Arc<Document>) {
        if self.arrange_gesture.is_some() {
            return;
        }
        let operation = ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Delete)
                || i.consume_key(Modifiers::NONE, Key::Backspace)
            {
                Some(ClipAction::Delete)
            } else if i.consume_key(Modifiers::COMMAND, Key::D) {
                Some(ClipAction::Duplicate)
            } else if i.consume_key(Modifiers::NONE, Key::S) {
                Some(ClipAction::Split)
            } else {
                None
            }
        });
        if let (Some(operation), Some(Channel::Track(name)), Some(index)) =
            (operation, &self.track, self.clip)
        {
            let name = name.clone();
            if self.clips_selected.len() > 1 {
                self.edit_clip_group(doc, operation);
            } else {
                self.clip_action(doc, &name, index, operation);
            }
        }
    }

    fn edit_clip_group(&mut self, doc: &Arc<Document>, action: ClipAction) {
        let mut project = doc.project.clone();
        let chosen: Vec<_> = self
            .clips_selected
            .iter()
            .filter_map(|(name, i)| {
                let clip = doc.project.tracks.get(name)?.clips.get(*i)?;
                Some((name, *i, clip, clip_range(clip)))
            })
            .collect();
        let start = chosen
            .iter()
            .map(|(_, _, _, (start, _))| *start)
            .fold(f64::INFINITY, f64::min);
        let end = chosen
            .iter()
            .map(|(_, _, _, (start, len))| start + len)
            .fold(0., f64::max);
        let distance = end - start;
        let mut next = BTreeSet::new();
        let mut copied: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        for (name, index, clip, (start, length)) in chosen.into_iter().rev() {
            let clips = &mut project.tracks.get_mut(name).unwrap().clips;
            match action {
                ClipAction::Delete => {
                    clips.remove(index);
                }
                ClipAction::Duplicate => {
                    let mut clip = clip.clone();
                    set_start(&mut clip, start + distance);
                    next.insert((name.clone(), clips.len()));
                    clips.push(clip);
                    copied.entry(name).or_default().push(start..start + length);
                }
                ClipAction::Split if start < self.cue && self.cue < start + length => {
                    let seconds = sample_seconds(doc, clip);
                    clips[index] = trim_clip(clip, start, self.cue, &doc.project, seconds);
                    next.insert((name.clone(), clips.len()));
                    clips.push(trim_clip(
                        clip,
                        self.cue,
                        start + length,
                        &doc.project,
                        seconds,
                    ));
                }
                ClipAction::Split => {
                    next.insert((name.clone(), index));
                }
            }
        }
        for (track, ranges) in copied {
            shift_automation(&mut project, track, track, &ranges, end - start, true);
        }
        if let Some((track, index)) = next.first() {
            self.select(Channel::Track(track.clone()), Some(*index));
        } else {
            self.clip = None;
        }
        self.clips_selected = next;
        self.edit(doc, project);
    }

    fn draw_time_grid(&self, p: &Painter, chart: &Chart, grid: Rect, bar: f64) {
        let (first, last) = (chart.beat(grid.left()).max(0.), chart.beat(grid.right()));
        let minor = if self.zoom >= 92. {
            0.25
        } else if self.zoom >= 26. {
            1.
        } else {
            4.
        };
        let mut beat = (first / minor).floor() * minor;
        while beat <= last {
            let x = chart.x(beat);
            p.vline(x, grid.y_range(), Stroke::new(1.0_f32, SOFT_LINE));
            beat += minor;
        }
        let step = (4. / (bar as f32 * self.zoom)).ceil().max(1.) as f64;
        let step = step * bar;
        let mut beat = (first / step).floor() * step;
        while beat <= last {
            p.vline(chart.x(beat), grid.y_range(), Stroke::new(1.0_f32, LINE));
            beat += step;
        }
    }

    fn ruler(
        &mut self,
        ui: &mut Ui,
        chart: &Chart,
        grid: Rect,
        bar: f64,
        ghost: Option<(f64, f64, Option<usize>)>,
    ) {
        let rect = Rect::from_min_max(
            pos2(grid.left(), chart.area.top() + SECTION),
            pos2(grid.right(), chart.body.top()),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0., PANEL);
        let drag = self
            .arrange_gesture
            .as_ref()
            .is_some_and(|g| matches!(g.kind, DragKind::Loop));
        if self.looping || drag {
            let (start, end) = if drag {
                ghost.map_or((self.loop_range.start, self.loop_range.end), |(a, b, _)| {
                    (a, b)
                })
            } else {
                (self.loop_range.start, self.loop_range.end)
            };
            let r = Rect::from_min_max(
                pos2(chart.x(start), rect.top() + 3.),
                pos2(chart.x(end), rect.bottom() - 3.),
            );
            p.rect_filled(r, 2., Color32::from_rgb(77, 61, 40));
            p.hline(r.x_range(), r.top(), Stroke::new(1.5_f32, SAFFRON));
            p.vline(r.left(), r.y_range(), Stroke::new(1.0_f32, SAFFRON));
            p.vline(r.right(), r.y_range(), Stroke::new(1.0_f32, SAFFRON));
        }
        let step = (26. / (bar as f32 * self.zoom)).ceil().max(1.) as f64;
        let start = (chart.beat(rect.left()) / bar / step).floor().max(0.) * step;
        let mut i = start;
        while chart.x(i * bar) <= rect.right() {
            let x = chart.x(i * bar);
            p.vline(
                x,
                rect.bottom() - 6. ..=rect.bottom(),
                Stroke::new(1.0_f32, MUTED),
            );
            p.text(
                pos2(x + 6., rect.center().y - 1.),
                Align2::LEFT_CENTER,
                format!("{}", i as u64 + 1),
                FontId::proportional(12.),
                MUTED,
            );
            i += step;
        }
        p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0_f32, LINE));
        let response = ui
            .interact(rect, Id::unique("time_ruler"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Crosshair)
            .on_hover_text("Click to seek · drag a loop range");
        if response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            self.piano_focus = false;
            self.locate(self.beat(chart.beat(pointer.x)).max(0.));
        }
        if response.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let beat = self.beat(chart.beat(origin.x)).max(0.);
            let (start, end, edge) =
                if self.looping && (origin.x - chart.x(self.loop_range.start)).abs() <= 8. {
                    (self.loop_range.start, self.loop_range.end, Edge::Left)
                } else if self.looping && (origin.x - chart.x(self.loop_range.end)).abs() <= 8. {
                    (self.loop_range.start, self.loop_range.end, Edge::Right)
                } else {
                    (beat, beat, Edge::Right)
                };
            self.arrange_gesture = Some(Gesture {
                kind: DragKind::Loop,
                edge,
                origin,
                start,
                end,
            });
        }
    }

    fn sections(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        chart: &Chart,
        grid: Rect,
        ghost: Option<(f64, f64, Option<usize>)>,
    ) {
        let band = Rect::from_min_size(
            pos2(grid.left(), chart.area.top()),
            vec2(grid.width(), SECTION),
        );
        let label_rect = Rect::from_min_size(chart.area.min, vec2(HEADER, SECTION + RULER));
        ui.scope_builder(
            UiBuilder::new().max_rect(label_rect.shrink2(vec2(12., 4.))),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(label("SECTIONS"));
                    if ui
                        .small_button("+")
                        .on_hover_text("Add a named section at the playhead")
                        .clicked()
                    {
                        self.add_section(doc, self.position.beat);
                    }
                });
                ui.label(small("TRACK / MIXER"));
            },
        );
        let response = ui.interact(band, Id::unique("sections_band"), Sense::click());
        if response.double_clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.add_section(doc, chart.beat(p.x).max(0.));
        }
        let painter = ui.painter_at(band);
        painter.rect_filled(band, 0., DARK);
        painter.hline(band.x_range(), band.bottom(), Stroke::new(1.0_f32, LINE));
        let mut sections: Vec<_> = doc.project.sections.iter().collect();
        sections.sort_by(|(a, section_a), (b, section_b)| {
            section_a
                .start_beats
                .total_cmp(&section_b.start_beats)
                .then_with(|| a.cmp(b))
        });
        for (name, section) in sections {
            let dragging = self
                .arrange_gesture
                .as_ref()
                .is_some_and(|g| matches!(&g.kind, DragKind::Section(n) if n == name));
            let (start, end) = if dragging {
                ghost.map_or(
                    (
                        section.start_beats,
                        section.start_beats + section.length_beats,
                    ),
                    |(a, b, _)| (a, b),
                )
            } else {
                (
                    section.start_beats,
                    section.start_beats + section.length_beats,
                )
            };
            let rect = Rect::from_min_max(
                pos2(chart.x(start) + 1., band.top() + 3.),
                pos2(chart.x(end) - 1., band.bottom() - 3.),
            );
            if !rect.is_positive() || !rect.intersects(band) {
                continue;
            }
            let selected = self.section.as_ref() == Some(name);
            painter.rect_filled(
                rect,
                4.,
                if selected {
                    Color32::from_rgb(84, 65, 43)
                } else {
                    RAISED
                },
            );
            painter.rect_stroke(
                rect,
                4.,
                Stroke::new(1.0_f32, if selected { SAFFRON } else { LINE }),
                StrokeKind::Inside,
            );
            let pointer = ui.ctx().pointer_hover_pos();
            let edge = pointer.map_or(Edge::Move, |p| hit_edge(rect, p));
            let r = ui
                .interact(
                    rect.intersect(band),
                    Id::unique(("section", name)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(edge_cursor(edge));
            let clipped = painter.with_clip_rect(rect.intersect(band).shrink2(vec2(5., 0.)));
            let text = section
                .key
                .as_ref()
                .map_or_else(|| name.clone(), |key| format!("{name}    /    {key}"));
            clipped.text(
                pos2(rect.left().max(band.left()) + 8., rect.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(12.),
                if selected { GOLD } else { MUTED },
            );
            if r.clicked() || r.secondary_clicked() || r.drag_started() {
                self.section = Some(name.clone());
            }
            if r.drag_started()
                && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            {
                self.arrange_gesture = Some(Gesture {
                    kind: DragKind::Section(name.clone()),
                    edge: hit_edge(rect, origin),
                    origin,
                    start,
                    end,
                });
            }
            let key = section.key.as_deref().unwrap_or("");
            egui::Popup::context_menu(&r)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.label(label("SECTION NAME"));
                    if let Some(next) =
                        text_field(ui, Id::unique(("section_name", name)), name, 120., "Name")
                    {
                        self.update_section(doc, name, &next, section.clone());
                        ui.close();
                    }
                    ui.label(label("KEY CHANGE"));
                    if let Some(next) = text_field(
                        ui,
                        Id::unique(("section_key", name)),
                        key,
                        120.,
                        &doc.project.key,
                    ) {
                        let mut s = section.clone();
                        s.key = (!next.trim().is_empty()).then(|| next.trim().into());
                        self.update_section(doc, name, name, s);
                        ui.close();
                    }
                    if ui.button("Delete section").clicked() {
                        let mut project = doc.project.clone();
                        project.sections.remove(name);
                        self.edit(doc, project);
                        ui.close();
                    }
                });
        }
    }

    fn add_section(&mut self, doc: &Arc<Document>, beat: f64) {
        let mut project = doc.project.clone();
        let name = unique("section", |n| project.sections.contains_key(n));
        let bar = bar_beats(&project);
        project.sections.insert(
            name.clone(),
            Section {
                start_beats: (beat / bar).floor() * bar,
                length_beats: bar,
                key: None,
            },
        );
        self.section = Some(name);
        self.edit(doc, project);
    }
    fn update_section(&mut self, doc: &Arc<Document>, original: &str, new: &str, value: Section) {
        let new = new.trim();
        let mut project = doc.project.clone();
        if original != new && project.sections.contains_key(new) {
            self.error("A section already has that name.");
            return;
        }
        project.sections.remove(original);
        project.sections.insert(new.into(), value);
        self.section = Some(new.into());
        self.edit(doc, project);
    }

    fn track_header(&mut self, ui: &mut Ui, doc: &Arc<Document>, channel: &Channel, rect: Rect) {
        let index = doc
            .project
            .order
            .iter()
            .position(|name| name == channel.name());
        let color = index.map_or(FAINT, |i| COLORS[i % COLORS.len()]);
        let selected = self.track.as_ref() == Some(channel);
        let p = ui.painter_at(rect.intersect(ui.clip_rect()));
        p.rect_filled(rect, 0., if selected { RAISED } else { PANEL });
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(3., rect.height() - 1.)),
            0.,
            color,
        );
        p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0_f32, LINE));
        let channel_type = match channel {
            Channel::Track(name) => doc.project.tracks[name]
                .instrument
                .as_ref()
                .map_or("Audio", |d| d.kind.as_str()),
            Channel::Return(_) => "Return",
            Channel::Master => "Output",
        };
        let id = Id::unique(("track_header", channel));
        let response = ui.interact(rect.intersect(ui.clip_rect()), id, Sense::click());
        if response.clicked() {
            self.piano_focus = false;
            self.select(channel.clone(), None);
        }
        if response.double_clicked() && *channel != Channel::Master {
            self.rename = Some(channel.clone());
        }
        if response.dnd_hover_payload::<SoundDrag>().is_some()
            && matches!(channel, Channel::Track(_))
        {
            p.rect_stroke(
                rect.shrink(1.),
                2.,
                Stroke::new(1.0_f32, SAFFRON),
                StrokeKind::Inside,
            );
        }
        if let Some(payload) = response.dnd_release_payload::<SoundDrag>() {
            self.drop_sound(doc, &payload.0, Some(channel), None);
        }
        let mut mix = channel.mixer(&doc.project);
        let mut next_mix = false;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(id)
                .max_rect(rect.shrink2(vec2(9., 2.))),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(3., 0.);
                ui.spacing_mut().interact_size.y = 18.;
                ui.spacing_mut().button_padding = vec2(4., 1.);
                ui.horizontal(|ui| {
                    if self.rename.as_ref() == Some(channel) {
                        let name_id = id.with("rename");
                        if !ui
                            .data(|d| d.get_temp::<bool>(name_id.with("focused")).unwrap_or(false))
                        {
                            ui.memory_mut(|m| m.request_focus(name_id));
                            ui.data_mut(|d| d.insert_temp(name_id.with("focused"), true));
                        }
                        if let Some(name) =
                            text_field(ui, name_id, channel.name(), 90., "Track name")
                        {
                            let mut project = doc.project.clone();
                            if let Some(renamed) =
                                rename_channel(&mut project, channel, name.trim())
                            {
                                self.select(renamed, self.clip);
                                self.edit(doc, project);
                            } else {
                                self.error("A track already has that name.");
                            }
                            self.rename = None;
                        }
                        if ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter)) {
                            self.rename = None;
                            ui.data_mut(|d| d.remove::<bool>(name_id.with("focused")));
                        }
                    } else {
                        let response = ui.add(
                            egui::Label::new(strong(channel.name(), 14.)).sense(Sense::click()),
                        );
                        if response.clicked() {
                            self.select(channel.clone(), None);
                        }
                        if response.double_clicked() && *channel != Channel::Master {
                            self.rename = Some(channel.clone());
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(channel_type).size(11.).color(color));
                    });
                });
                ui.horizontal(|ui| {
                    if action(ui, "M", mix.2).on_hover_text("Mute").clicked() {
                        mix.2 = !mix.2;
                        next_mix = true;
                    }
                    if *channel != Channel::Master
                        && action(ui, "S", mix.3).on_hover_text("Solo").clicked()
                    {
                        mix.3 = !mix.3;
                        next_mix = true;
                    }
                    if let Channel::Track(name) = channel
                        && action(ui, "R", self.armed.as_ref() == Some(name))
                            .on_hover_text("Arm this track")
                            .clicked()
                    {
                        self.armed = (self.armed.as_ref() != Some(name)).then(|| name.clone());
                    }
                    if let Some(gain) =
                        text_field(ui, id.with("gain"), &format!("{:.1}", mix.0), 32., "Gain")
                        && let Ok(gain) = gain.parse()
                    {
                        mix.0 = gain;
                        next_mix = true;
                    }
                    if let Some(pan) =
                        text_field(ui, id.with("pan"), &format!("{:.2}", mix.1), 34., "Pan")
                        && let Ok(pan) = pan.parse()
                    {
                        mix.1 = pan;
                        next_mix = true;
                    }
                    meter(ui, self.peak(channel), vec2(34., 8.));
                })
                .response
                .on_hover_text("Gain in dB · pan from −1 to +1");
            },
        );
        if next_mix {
            let mut project = doc.project.clone();
            channel.mix(&mut project, mix);
            self.edit(doc, project);
        }
        response.context_menu(|ui| {
            if *channel != Channel::Master && ui.button("Rename").clicked() {
                self.rename = Some(channel.clone());
                ui.data_mut(|d| d.remove::<bool>(id.with("rename").with("focused")));
                ui.close();
            }
            let returns;
            let order = match channel {
                Channel::Track(_) => doc.project.order.as_slice(),
                Channel::Return(_) => {
                    returns = doc.project.ordered_returns().cloned().collect::<Vec<_>>();
                    returns.as_slice()
                }
                Channel::Master => &[],
            };
            if let Some(i) = order.iter().position(|name| name == channel.name()) {
                for (label, target) in [
                    ("Move track up", i.checked_sub(1)),
                    ("Move track down", (i + 1 < order.len()).then_some(i + 1)),
                ] {
                    if let Some(target) = target
                        && ui.button(label).clicked()
                    {
                        let mut project = doc.project.clone();
                        match channel {
                            Channel::Track(_) => project.order.swap(i, target),
                            Channel::Return(_) => {
                                project.return_order = order.to_vec();
                                project.return_order.swap(i, target);
                            }
                            Channel::Master => (),
                        }
                        self.edit(doc, project);
                        ui.close();
                    }
                }
            }
            ui.menu_button("Automation", |ui| {
                for path in ["gain_db", "pan", "mute", "solo"]
                    .into_iter()
                    .filter(|p| *p != "solo" || *channel != Channel::Master)
                    .chain(
                        channel
                            .automation(&doc.project)
                            .keys()
                            .map(String::as_str)
                            .filter(|p| p.contains('.')),
                    )
                {
                    if ui.button(path).clicked() {
                        self.toggle_lane(channel.clone(), path.into());
                        ui.close();
                    }
                }
            });
            if *channel != Channel::Master && ui.button("Remove track").clicked() {
                let mut project = doc.project.clone();
                remove_channel(&mut project, channel);
                self.edit(doc, project);
                ui.close();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn clip_widget(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        chart: &Chart,
        grid: Rect,
        channel: &Channel,
        index: usize,
        clip: &Clip,
        rect: Rect,
        selected: bool,
        color_index: usize,
    ) {
        let bounds = rect.intersect(grid);
        if !bounds.is_positive() {
            return;
        }
        let painter = ui.painter_at(bounds);
        let name = channel.name();
        let color = COLORS[color_index % COLORS.len()];
        painter.rect_filled(
            rect,
            4.,
            color.gamma_multiply(if selected { 0.31 } else { 0.22 }),
        );
        painter.rect_stroke(
            rect,
            4.,
            Stroke::new(
                if selected { 1.5_f32 } else { 1. },
                if selected {
                    SAFFRON
                } else {
                    color.gamma_multiply(0.66)
                },
            ),
            StrokeKind::Inside,
        );
        let edge = ui
            .ctx()
            .pointer_hover_pos()
            .map_or(Edge::Move, |p| hit_edge(rect, p));
        let response = ui
            .interact(
                bounds,
                Id::unique(("clip", name, index)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(edge_cursor(edge));
        match edge {
            Edge::Repeat => {
                response.clone().on_hover_text("Drag to extend repeats");
            }
            Edge::Left | Edge::Right => {
                response
                    .clone()
                    .on_hover_text("Drag to trim · Alt moves freely");
            }
            Edge::Move => {}
        }
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            self.piano_focus = false;
            let key = (name.to_owned(), index);
            let toggle = response.clicked() && ui.input(|i| i.modifiers.shift);
            let keep = response.drag_started() && self.clips_selected.contains(&key);
            let mut selection = (toggle || keep).then(|| self.clips_selected.clone());
            self.select(channel.clone(), Some(index));
            if let Some(selection) = &mut selection {
                if !toggle || !selection.remove(&key) {
                    selection.insert(key.clone());
                }
                self.clips_selected = std::mem::take(selection);
                if self.clips_selected.is_empty() {
                    self.clip = None;
                } else if !self.clips_selected.contains(&key)
                    && let Some((name, index)) = self.clips_selected.first().cloned()
                {
                    self.track = Some(Channel::Track(name));
                    self.clip = Some(index);
                    self.send_selected_track();
                }
            }
        }
        if response.double_clicked() && matches!(clip, Clip::Notes(_)) {
            self.editor = Editor::Notes;
            self.piano_focus = true;
        }
        if response.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let (start, length) = clip_range(clip);
            self.arrange_gesture = Some(Gesture {
                kind: DragKind::Clip(name.into(), index),
                edge: hit_edge(rect, origin),
                origin,
                start,
                end: start + length,
            });
        }
        if let Some(payload) = response.dnd_release_payload::<SoundDrag>() {
            let beat = response
                .interact_pointer_pos()
                .or_else(|| ui.ctx().pointer_latest_pos())
                .map_or(self.position.beat, |p| chart.beat(p.x));
            self.drop_sound(
                doc,
                &payload.0,
                Some(channel),
                Some(self.beat(beat).max(0.)),
            );
        }
        if rect.width() >= 22. {
            let at = pos2(rect.right() - 5., rect.top() + 6.);
            painter.line_segment(
                [at - vec2(2., 0.), at + vec2(2., 0.)],
                Stroke::new(1., MUTED),
            );
            painter.line_segment(
                [at - vec2(0., 2.), at + vec2(0., 2.)],
                Stroke::new(1., MUTED),
            );
        }
        let title = match clip {
            Clip::Audio(audio) => {
                let file = &doc.project.sounds[&audio.sound].file;
                if let Some(problem) = doc.assets.media_error(&audio.sound) {
                    painter.rect_filled(rect, 4., CLIP.gamma_multiply(0.25));
                    response.clone().on_hover_text(problem);
                    format!("Missing · {file}")
                } else {
                    self.waveform(doc, audio, rect, bounds, chart.beats, &painter, color);
                    let pixels_per_ms = chart.beats * doc.project.tempo_bpm as f32 / 60_000.;
                    let height = rect.height() - 5.;
                    for (edge, direction, length) in [
                        (rect.left(), 1., audio.fade_in_ms),
                        (rect.right(), -1., audio.fade_out_ms),
                    ] {
                        if length > 0. {
                            let x = edge
                                + direction
                                    * (length as f32 * pixels_per_ms).clamp(2., rect.width());
                            painter.line_segment(
                                [pos2(edge, rect.top() + height), pos2(x, rect.top() + 3.)],
                                Stroke::new(1., BONE),
                            );
                        }
                    }
                    if audio.gain_db == 0. {
                        audio.sound.clone()
                    } else {
                        format!("{}  {:+.1} dB", audio.sound, audio.gain_db)
                    }
                }
            }
            Clip::Notes(notes) => {
                let cached = &doc.notes[name][index];
                let period = notes.loop_beats.unwrap_or(notes.length_beats);
                let lo = cached.low;
                let hi = cached.high;
                let pitch_range = f32::from(hi.saturating_sub(lo).max(1));
                let lo_lap = (((bounds.left() - rect.left()).max(0.) / chart.beats) as f64
                    / period)
                    .floor()
                    .max(0.);
                let left = f64::from(bounds.left() - rect.left()) / f64::from(chart.beats);
                let right = f64::from(bounds.right() - rect.left()) / f64::from(chart.beats);
                let mut at = lo_lap * period;
                // Very short loop periods collapse to the primary pattern at this zoom.
                let repeats = notes.loop_beats.is_some() && period * f64::from(chart.beats) > 3.;
                while at <= right {
                    for (_, note) in cached.visible((left - at).max(0.), right - at) {
                        let x = rect.left() + ((at + note.start_beats) as f32) * chart.beats;
                        let y = rect.bottom() - 5. - f32::from(note.pitch - lo) / pitch_range * 16.;
                        let end =
                            (x + note.length_beats as f32 * chart.beats).min(rect.right() - 3.);
                        if end > x.max(bounds.left()) && x < bounds.right() {
                            painter.line_segment(
                                [pos2(x.max(rect.left() + 4.), y), pos2(end, y)],
                                Stroke::new(1.6_f32, color),
                            );
                        }
                    }
                    if !repeats {
                        break;
                    }
                    at += period;
                }
                if notes.loop_beats.is_some() {
                    "Notes  ·  loop".to_owned()
                } else {
                    "Notes".to_owned()
                }
            }
        };
        if rect.width() > 44. {
            painter.text(
                pos2(bounds.left() + 8., rect.top() + 10.),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(11.),
                if selected { BONE } else { MUTED },
            );
        }
        response.context_menu(|ui| {
            if matches!(clip, Clip::Notes(_)) && ui.button("Open piano roll").clicked() {
                self.editor = Editor::Notes;
                ui.close();
            }
            for (text, action) in [
                ("Duplicate", ClipAction::Duplicate),
                ("Split at playhead", ClipAction::Split),
                ("Delete clip", ClipAction::Delete),
            ] {
                if ui.button(text).clicked() {
                    self.clip_action(doc, name, index, action);
                    ui.close();
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn waveform(
        &self,
        doc: &Document,
        audio: &AudioClip,
        rect: Rect,
        bounds: Rect,
        zoom: f32,
        painter: &Painter,
        color: Color32,
    ) {
        let Some(wave) = doc.assets.waveform(&audio.sound) else {
            return;
        };
        let offset = (audio.offset_s * f64::from(SAMPLE_RATE)) as usize;
        let length = wave.frames().saturating_sub(offset);
        if length == 0 {
            return;
        }
        let bpm = if audio.tempo_fit {
            doc.project.sounds[&audio.sound]
                .source_tempo_bpm
                .unwrap_or(doc.project.tempo_bpm)
        } else {
            doc.project.tempo_bpm
        };
        let frames_per_pixel = 60. * f64::from(SAMPLE_RATE) / bpm / f64::from(zoom);
        let top = rect.top() + 18.;
        let mid = top + (rect.bottom() - top - 2.) * 0.5;
        let x0 = ((bounds.left() + 2.) as i32).max(rect.left().ceil() as i32);
        let x1 = (bounds.right() - 2.) as i32;
        let draw = |x: i32, lo: usize, hi: usize| {
            if let Some(peak) = wave.peaks(lo..hi) {
                let x = x as f32;
                let min = peak.min[0].min(peak.min[1]).clamp(-1., 1.);
                let max = peak.max[0].max(peak.max[1]).clamp(-1., 1.);
                let gain = (mid - top) * 1.9;
                painter.line_segment(
                    [
                        pos2(x, (mid - max * gain).max(top)),
                        pos2(x, (mid - min * gain).min(rect.bottom() - 3.)),
                    ],
                    Stroke::new(0.9_f32, color),
                );
            }
        };
        for x in (x0..x1).step_by(2) {
            let elapsed = (f64::from(x as f32 - rect.left()).max(0.) * frames_per_pixel) as usize;
            if !audio.loop_on && elapsed >= length {
                break;
            }
            let start = elapsed % length;
            let size = (frames_per_pixel as usize * 2).max(1).min(length - start);
            let lo = if audio.reverse {
                wave.frames() - start - size
            } else {
                offset + start
            };
            draw(x, lo, lo + size);
        }
    }

    fn drag_target(
        &self,
        doc: &Document,
        chart: &Chart,
        rows: &[(Channel, f32, bool, f32)],
        drag: &Gesture,
        pointer: Pos2,
        free: bool,
    ) -> (f64, f64, Option<usize>) {
        let delta = f64::from((pointer.x - drag.origin.x) / chart.beats);
        let snap = |beat| if free { beat } else { self.beat(beat) };
        let min = if free { 0.001 } else { self.grid_min() };
        let (a, b) = if matches!(drag.kind, DragKind::Loop) && drag.start == drag.end {
            let other = snap(drag.start + delta).max(0.);
            (
                drag.start.min(other),
                drag.start.max(other).max(drag.start.min(other) + min),
            )
        } else {
            match drag.edge {
                Edge::Move => {
                    let earliest = if matches!(drag.kind, DragKind::Clip(..)) {
                        self.clips_selected
                            .iter()
                            .filter_map(|(name, i)| doc.project.tracks.get(name)?.clips.get(*i))
                            .map(|c| clip_range(c).0)
                            .fold(drag.start, f64::min)
                    } else {
                        drag.start
                    };
                    let start = snap(drag.start + delta).max(drag.start - earliest);
                    (start, start + drag.end - drag.start)
                }
                Edge::Left => (
                    snap(drag.start + delta)
                        .max(0.)
                        .min((drag.end - min).max(0.)),
                    drag.end,
                ),
                Edge::Right | Edge::Repeat => {
                    (drag.start, snap(drag.end + delta).max(drag.start + min))
                }
            }
        };
        let y = pointer.y - chart.body.top() + chart.scroll;
        let destination = if matches!(drag.kind, DragKind::Clip(..))
            && matches!(drag.edge, Edge::Move)
            && self.clips_selected.len() <= 1
        {
            rows.iter().position(|(ch, top, _, height)| {
                matches!(ch, Channel::Track(_)) && *top <= y && y < *top + *height
            })
        } else {
            None
        };
        (a, b, destination)
    }

    fn finish_arrange(
        &mut self,
        doc: &Arc<Document>,
        rows: &[(Channel, f32, bool, f32)],
        gesture: Gesture,
        start: f64,
        end: f64,
        destination: Option<usize>,
    ) {
        let mut project = doc.project.clone();
        match gesture.kind {
            DragKind::Loop => {
                self.loop_range = start..end;
                self.looping = true;
                self.set_loop();
            }
            DragKind::Section(name) => {
                if let Some(s) = project.sections.get_mut(&name) {
                    s.start_beats = start;
                    s.length_beats = end - start;
                }
                self.edit(doc, project);
            }
            DragKind::Clip(name, index) => {
                if matches!(gesture.edge, Edge::Move) {
                    if let Some((track, index)) = self.move_selection(
                        doc,
                        &mut project,
                        &name,
                        index,
                        destination.and_then(|i| rows.get(i).map(|r| &r.0)),
                        start,
                    ) && self.clips_selected.len() <= 1
                    {
                        self.select(Channel::Track(track), Some(index));
                    }
                } else if let Some(clip) = doc
                    .project
                    .tracks
                    .get(&name)
                    .and_then(|t| t.clips.get(index))
                {
                    let next = if matches!(gesture.edge, Edge::Repeat) {
                        let mut next = clip.clone();
                        match &mut next {
                            Clip::Audio(c) => {
                                c.length_beats = end - start;
                                c.loop_on = true;
                            }
                            Clip::Notes(c) => {
                                let period = c.loop_beats.unwrap_or(c.length_beats);
                                c.loop_beats = Some(period);
                                c.length_beats = (end - start).max(period);
                            }
                        }
                        next
                    } else {
                        trim_clip(clip, start, end, &doc.project, sample_seconds(doc, clip))
                    };
                    project.tracks.get_mut(&name).unwrap().clips[index] = next;
                }
                self.edit(doc, project);
            }
        }
    }

    fn move_selection(
        &self,
        doc: &Document,
        project: &mut Project,
        name: &str,
        index: usize,
        destination: Option<&Channel>,
        start: f64,
    ) -> Option<(String, usize)> {
        let (before, _) = clip_range(doc.project.tracks.get(name)?.clips.get(index)?);
        let delta = start - before;
        if self.clips_selected.len() <= 1 {
            return move_clip(project, name, index, destination, start);
        }
        let mut ranges: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        for (track, index) in &self.clips_selected {
            let Some(clip) = project
                .tracks
                .get_mut(track)
                .and_then(|t| t.clips.get_mut(*index))
            else {
                continue;
            };
            let (at, length) = clip_range(clip);
            ranges.entry(track).or_default().push(at..at + length);
            set_start(clip, (at + delta).max(0.));
        }
        for (track, ranges) in ranges {
            shift_automation(project, track, track, &ranges, delta, false);
        }
        Some((name.into(), index))
    }

    pub(crate) fn new_note_clip(&mut self, doc: &Arc<Document>, channel: &Channel, beat: f64) {
        let mut project = doc.project.clone();
        let bar = bar_beats(&project);
        let Some(track) = channel.track_mut(&mut project) else {
            return;
        };
        if track.instrument.is_none() {
            self.error("Choose an instrument for this track first.");
            return;
        }
        let index = track.clips.len();
        track.clips.push(Clip::Notes(NoteClip {
            start_beats: beat,
            length_beats: bar,
            ..NoteClip::default()
        }));
        self.select(channel.clone(), Some(index));
        self.editor = Editor::Notes;
        self.edit(doc, project);
    }

    fn clip_action(&mut self, doc: &Arc<Document>, name: &str, i: usize, action: ClipAction) {
        let mut project = doc.project.clone();
        let Some(clip) = doc.project.tracks.get(name).and_then(|t| t.clips.get(i)) else {
            return;
        };
        let p = &doc.project;
        let (start, duration) = clip_range(clip);
        let clips = &mut project.tracks.get_mut(name).unwrap().clips;
        match action {
            ClipAction::Delete => {
                clips.remove(i);
                self.clip = None;
            }
            ClipAction::Duplicate => {
                let mut clip = clip.clone();
                set_start(&mut clip, start + duration);
                let index = clips.len();
                clips.push(clip);
                shift_automation(
                    &mut project,
                    name,
                    name,
                    &[start..start + duration],
                    duration,
                    true,
                );
                self.select(Channel::Track(name.into()), Some(index));
            }
            ClipAction::Split => {
                let beat = self.cue;
                if !(start < beat && beat < start + duration) {
                    self.error("Move the playhead inside the clip to split it.");
                    return;
                }
                let sec = sample_seconds(doc, clip);
                clips[i] = trim_clip(clip, start, beat, p, sec);
                let index = clips.len();
                clips.push(trim_clip(clip, beat, start + duration, p, sec));
                self.select(Channel::Track(name.into()), Some(index));
            }
        }
        self.edit(doc, project);
    }

    pub fn drop_sound(
        &mut self,
        doc: &Arc<Document>,
        name: &str,
        into: Option<&Channel>,
        beat: Option<f64>,
    ) {
        let Some(sound) = doc.project.sounds.get(name) else {
            return;
        };
        let mut project = doc.project.clone();
        let track = match into {
            Some(Channel::Track(name)) => name.clone(),
            Some(_) => {
                self.error("Sounds can go on audio or instrument tracks.");
                return;
            }
            None => add_track(
                &mut project,
                name,
                beat.is_none().then(|| Device {
                    kind: "sampler".into(),
                    sound: Some(name.into()),
                    ..Device::default()
                }),
            ),
        };
        let t = project.tracks.get_mut(&track).unwrap();
        let index = if let Some(beat) = beat {
            let length = doc.assets.waveform(name).map_or(1., |w| {
                w.frames() as f64 / f64::from(SAMPLE_RATE) * project.tempo_bpm / 60.
            });
            let index = t.clips.len();
            t.clips.push(Clip::Audio(AudioClip {
                start_beats: beat,
                length_beats: length,
                sound: name.into(),
                ..AudioClip::default()
            }));
            Some(index)
        } else if let Some(device) = &mut t.instrument {
            match device.kind.as_str() {
                "sampler" | "texture" => device.sound = Some(name.into()),
                "drums" => {
                    let pitch = sound.root_note.unwrap_or(36).to_string();
                    device.pads.entry(pitch).or_insert_with(Pad::default).sound = name.into();
                }
                _ => {
                    t.instrument = Some(Device {
                        kind: "sampler".into(),
                        sound: Some(name.into()),
                        ..Device::default()
                    });
                    t.automation
                        .retain(|path, _| !path.starts_with("instrument."));
                }
            }
            None
        } else {
            t.instrument = Some(Device {
                kind: "sampler".into(),
                sound: Some(name.into()),
                ..Device::default()
            });
            None
        };
        self.select(Channel::Track(track), index);
        if beat.is_none() {
            self.editor = Editor::Devices;
        }
        self.edit(doc, project);
    }

    pub fn toggle_lane(&mut self, channel: Channel, path: String) {
        let target = (channel, path);
        self.automation = (self.automation.as_ref() != Some(&target)).then_some(target);
        self.automation_drag = None;
    }

    fn automation_lane(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        chart: &Chart,
        grid: Rect,
        y: f32,
    ) {
        let Some((_, path)) = self.automation.clone() else {
            return;
        };
        let track = channel.track(&doc.project);
        let empty = BTreeMap::new();
        let resolve = resolve_target(
            &path,
            track.and_then(|t| t.instrument.as_ref()),
            channel.fx(&doc.project),
            track.map_or(&empty, |t| &t.sends),
        );
        let Ok((_, param)) = resolve else {
            self.automation = None;
            return;
        };
        let row = chart.row(y, LANE);
        let rect = Rect::from_min_max(
            pos2(grid.left(), row.top()),
            pos2(grid.right(), row.bottom()),
        );
        let p = ui.painter_at(rect.intersect(grid));
        let header = Rect::from_min_max(row.min, pos2(grid.left(), row.bottom()));
        ui.scope_builder(
            UiBuilder::new().max_rect(header.shrink2(vec2(10., 8.))),
            |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button("×").on_hover_text("Close lane").clicked() {
                        self.automation = None;
                    }
                    ui.add(egui::Label::new(small(&path)).truncate());
                });
            },
        );
        p.rect_filled(rect, 0., Color32::from_rgb(34, 28, 23));
        let plot = rect.shrink2(vec2(0., 8.));
        let points = channel
            .automation(&doc.project)
            .get(&path)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let r = ui.interact(
            rect.intersect(grid),
            Id::unique(("automation", channel, &path)),
            Sense::click_and_drag(),
        );
        let pointer = r
            .interact_pointer_pos()
            .or_else(|| ui.ctx().pointer_latest_pos());
        let position = |beat: f64, v: &Setting| {
            pos2(
                chart.x(beat),
                plot.bottom()
                    - plot.height() * unit(param, v.value(param).unwrap_or(param.default)) as f32,
            )
        };
        let nearest = |pos: Pos2| {
            points
                .iter()
                .position(|(beat, value)| position(*beat, value).distance(pos) < 9.)
        };
        if r.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(index) = nearest(origin)
        {
            self.automation_drag = Some(AutomationDrag {
                index,
                origin: points[index].clone(),
            });
        }
        let from_pointer = |p: Pos2, snap: bool| {
            let beat = chart.beat(p.x).max(0.);
            let beat = if snap {
                (beat * 4.).round() * 0.25
            } else {
                beat
            };
            let value = value_at(
                param,
                f64::from(((plot.bottom() - p.y) / plot.height()).clamp(0., 1.)),
            );
            (beat, setting(param, value))
        };
        let ghost = self
            .automation_drag
            .as_ref()
            .and_then(|drag| pointer.map(|p| (drag.index, from_pointer(p, self.snap))));
        let mut previous = None;
        for (i, point) in points.iter().enumerate() {
            let (beat, value) = ghost
                .as_ref()
                .filter(|(index, _)| *index == i)
                .map_or(point, |(_, p)| p);
            let xy = position(*beat, value);
            if let Some(last) = previous {
                if matches!(param.control, Control::Continuous) {
                    p.line_segment([last, xy], Stroke::new(1.2_f32, GOLD));
                } else {
                    let step = pos2(xy.x, last.y);
                    p.line_segment([last, step], Stroke::new(1.2_f32, GOLD));
                    p.line_segment([step, xy], Stroke::new(1.2_f32, GOLD));
                }
            }
            p.circle_filled(xy, 3.6, GOLD);
            previous = Some(xy);
        }
        if points.is_empty() {
            p.text(
                pos2(plot.left() + 12., plot.center().y),
                Align2::LEFT_CENTER,
                "Double-click to add a point",
                FontId::proportional(12.),
                FAINT,
            );
        }
        let edit = if r.drag_stopped() {
            let drag = self.automation_drag.take();
            drag.and_then(|drag| {
                pointer.map(|p| {
                    (
                        Some(drag.index),
                        Some(from_pointer(p, self.snap)),
                        Some(drag.origin),
                    )
                })
            })
        } else if r.secondary_clicked() {
            pointer.and_then(nearest).map(|i| (Some(i), None, None))
        } else if r.double_clicked() {
            pointer
                .filter(|p| nearest(*p).is_none())
                .map(|p| (None, Some(from_pointer(p, self.snap)), None))
        } else {
            None
        };
        if let Some((old, add, original)) = edit {
            let mut project = doc.project.clone();
            let lane = channel
                .automation_mut(&mut project)
                .entry(path.clone())
                .or_default();
            if let Some(i) = old {
                if i >= lane.len() || original.is_some_and(|point| point != lane[i]) {
                    return;
                }
                lane.remove(i);
            }
            if let Some((beat, value)) = add {
                let frame_per_beat = f64::from(SAMPLE_RATE) * 60. / doc.project.tempo_bpm;
                let frame = (beat * frame_per_beat).round();
                lane.retain(|(b, _)| (*b * frame_per_beat).round() != frame);
                lane.push((beat, value));
                lane.sort_by(|(a, _), (b, _)| a.total_cmp(b));
            }
            if lane.is_empty() {
                channel.automation_mut(&mut project).remove(&path);
            }
            self.edit(doc, project);
        }
        r.on_hover_text("Click to add · drag to move · right-click a point to remove");
    }
}

fn sample_seconds(doc: &Document, c: &Clip) -> Option<f64> {
    match c {
        Clip::Audio(a) => doc
            .assets
            .waveform(&a.sound)
            .map(|w| w.frames() as f64 / f64::from(SAMPLE_RATE)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum ClipAction {
    Duplicate,
    Split,
    Delete,
}

fn shift_automation(
    project: &mut Project,
    from: &str,
    to: &str,
    ranges: &[Range<f64>],
    delta: f64,
    copy: bool,
) {
    if delta == 0. && from == to {
        return;
    }
    let source = project.tracks[from].automation.clone();
    for (path, points) in source {
        let target = &project.tracks[to];
        let Ok((_, param)) =
            resolve_target(&path, target.instrument.as_ref(), &target.fx, &target.sends)
        else {
            continue;
        };
        let inside = |beat: f64| ranges.iter().any(|range| range.contains(&beat));
        let belongs = |beat, value: &Setting| inside(beat) && value.value(param).is_ok();
        let shifted: Vec<_> = points
            .iter()
            .filter(|(beat, value)| belongs(*beat, value))
            .map(|(beat, setting)| ((beat + delta).max(0.), setting.clone()))
            .collect();
        if shifted.is_empty() {
            continue;
        }
        if !copy {
            project
                .tracks
                .get_mut(from)
                .unwrap()
                .automation
                .get_mut(&path)
                .unwrap()
                .retain(|(beat, value)| !belongs(*beat, value));
        }
        let points = project
            .tracks
            .get_mut(to)
            .unwrap()
            .automation
            .entry(path)
            .or_default();
        for point in shifted {
            match points.binary_search_by(|p| p.0.total_cmp(&point.0)) {
                Ok(i) => points[i] = point,
                Err(i) => points.insert(i, point),
            }
        }
    }
}

fn move_clip(
    project: &mut Project,
    old: &str,
    index: usize,
    destination: Option<&Channel>,
    beat: f64,
) -> Option<(String, usize)> {
    let target = match destination {
        Some(Channel::Track(n)) => n.as_str(),
        _ => old,
    };
    let mut clip = project.tracks.get(old)?.clips.get(index)?.clone();
    let (start, length) = clip_range(&clip);
    set_start(&mut clip, beat);
    if target == old {
        project.tracks.get_mut(old)?.clips[index] = clip;
        shift_automation(
            project,
            old,
            target,
            &[start..start + length],
            beat - start,
            false,
        );
        return Some((old.into(), index));
    }
    project.tracks.get_mut(old)?.clips.remove(index);
    let t = project.tracks.get_mut(target)?;
    if matches!(clip, Clip::Notes(_)) && t.instrument.is_none() {
        t.instrument = Some(Device {
            kind: "synth".into(),
            ..Device::default()
        });
    }
    let index = t.clips.len();
    t.clips.push(clip);
    shift_automation(
        project,
        old,
        target,
        &[start..start + length],
        beat - start,
        false,
    );
    Some((target.into(), index))
}

fn hit_edge(rect: Rect, pos: Pos2) -> Edge {
    let limit = (rect.width() * 0.25).min(7.);
    if rect.width() >= 22. && pos.x >= rect.right() - 10. && pos.y < rect.top() + 13. {
        Edge::Repeat
    } else if pos.x <= rect.left() + limit {
        Edge::Left
    } else if pos.x >= rect.right() - limit {
        Edge::Right
    } else {
        Edge::Move
    }
}
fn edge_cursor(edge: Edge) -> CursorIcon {
    match edge {
        Edge::Move => CursorIcon::Grab,
        _ => CursorIcon::ResizeHorizontal,
    }
}

pub(crate) fn scrollbar(
    ui: &mut Ui,
    bar: Rect,
    id: &str,
    offset: f32,
    max: f32,
    view: f32,
    horizontal: bool,
) -> Option<f32> {
    if max <= 0. || !bar.is_positive() {
        return None;
    }
    let p = ui.painter();
    p.rect_filled(bar, 3., DARK);
    let length = if horizontal {
        bar.width()
    } else {
        bar.height()
    };
    let size = (view / (view + max) * length).max(22.).min(length);
    let travel = length - size;
    let shift = offset / max * travel;
    let (movement, size) = if horizontal {
        (vec2(shift, 0.), vec2(size, bar.height()))
    } else {
        (vec2(0., shift), vec2(bar.width(), size))
    };
    let thumb = Rect::from_min_size(bar.min + movement, size);
    let response = ui.interact(bar.expand(2.), Id::unique(id), Sense::click_and_drag());
    p.rect_filled(
        thumb,
        3.,
        if response.hovered() || response.dragged() {
            MUTED
        } else {
            LINE
        },
    );
    let state = response.id.with("grab");
    let axis = |p: Pos2| if horizontal { p.x } else { p.y };
    if response.drag_started()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        let grab = if thumb.contains(origin) {
            axis(origin) - axis(thumb.min)
        } else {
            (if horizontal { size.x } else { size.y }) / 2.
        };
        ui.data_mut(|d| d.insert_temp(state, grab));
    }
    if (response.clicked() || response.dragged())
        && travel > 0.
        && let Some(point) = response.interact_pointer_pos()
    {
        let grab = if response.clicked() {
            (if horizontal { size.x } else { size.y }) / 2.
        } else {
            ui.data(|d| d.get_temp::<f32>(state)).unwrap_or(0.)
        };
        return Some(((axis(point) - axis(bar.min) - grab) / travel * max).clamp(0., max));
    }
    None
}
