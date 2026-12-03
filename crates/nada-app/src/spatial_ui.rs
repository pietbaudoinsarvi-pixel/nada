//! Track placement and output translation, on the same compass as the listening lens.
use super::*;
use crate::glyphs::{self, Glyph, GlyphState};
use egui::{
    Align2, Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind,
};
use nada_core::project::{ListenMode, SpacePreset, TrackSpace};
use std::f32::consts::{PI, TAU};

pub(crate) fn other_mode(mode: ListenMode) -> ListenMode {
    match mode {
        ListenMode::Koptelefoon => ListenMode::Speakers,
        ListenMode::Speakers => ListenMode::Koptelefoon,
    }
}

pub(crate) fn listen_rocker(ui: &Ui, rect: Rect, mode: ListenMode) -> Response {
    let resp = ui.interact(rect, Id::unique("richting_listen_rocker"), Sense::click());
    crate::spotlight(ui, crate::SpotlightTarget::ListenMode, rect);
    let help = match mode {
        ListenMode::Koptelefoon => "Luister via speakers",
        ListenMode::Speakers => "Luister via koptelefoon",
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), help));
    let p = ui.painter();
    p.rect(
        rect,
        5.,
        OBSIDIAN,
        Stroke::new(1., LINE),
        StrokeKind::Inside,
    );
    for (i, glyph) in [Glyph::Headphones, Glyph::Speakers].into_iter().enumerate() {
        let active = (i == 0) == (mode == ListenMode::Koptelefoon);
        let half =
            Rect::from_min_size(rect.min + vec2(i as f32 * 30., 0.), vec2(30., 22.)).shrink(1.5);
        let travel = if active { 1. } else { 0. };
        let face = half.translate(vec2(0., travel));
        if active {
            p.rect_filled(face, 3., FIELD);
            recessed_bevel(p, face, 3.);
        } else {
            paint_brushed_surface(ui, face, 3., 0.8, true);
        }
        let state = if resp.hovered() || active {
            GlyphState::Hover
        } else {
            GlyphState::Idle
        };
        glyphs::paint_glyph(p, face.translate(vec2(-2., 0.)), glyph, state, 0.);
        if active {
            let dpi = p.pixels_per_point();
            let at = face.right_center() - vec2(3.8, 0.);
            let center = egui::pos2((at.x * dpi).round() / dpi, (at.y * dpi).round() / dpi);
            p.circle_filled(center, 3.6, GOLD.gamma_multiply(0.25));
            p.circle_filled(center, 2.45, GOLD);
        }
    }
    if resp.has_focus() {
        p.rect_stroke(rect, 5., Stroke::new(1., NEON_BRIGHT), StrokeKind::Inside);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(help)
}

/// Zero degrees is always twelve o'clock.
pub(super) fn bearing(angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    vec2(sin, -cos)
}

pub(super) fn head(p: &Painter, c: Pos2, r: f32) {
    p.circle_filled(c + vec2(0.6, 1.2), r + 0.6, OBSIDIAN);
    for sign in [-1., 1.] {
        let ear = c + vec2(sign * r, 0.1 * r);
        p.circle_filled(ear, (r * 0.28).max(0.8), BRONZE);
    }
    p.circle(c, r, RAISED, Stroke::new(1., MUTED));
    p.add(Shape::convex_polygon(
        vec![
            c + vec2(-0.43, -0.75) * r,
            c + vec2(0., -1.60) * r,
            c + vec2(0.43, -0.75) * r,
        ],
        GOLD,
        Stroke::NONE,
    ));
}

fn source_color(name: &str, placement: Option<TrackSpace>, selected: bool) -> Color32 {
    if placement.is_none() {
        FAINT
    } else if selected {
        NEON_BRIGHT
    } else {
        track_color(name)
    }
}

pub(super) fn source(p: &Painter, c: Pos2, r: f32, rear: bool, color: Color32) {
    if rear {
        p.circle_stroke(c, r, Stroke::new(1.7, color));
    } else {
        p.circle_filled(c, r, color);
        if r >= 4. {
            p.circle_filled(
                c - vec2(0.24, 0.32) * r,
                r * 0.32,
                color.lerp_to_gamma(BONE, 0.66),
            );
        }
    }
}

pub(crate) fn puck(
    ui: &Ui,
    rect: Rect,
    id: Id,
    space: Option<TrackSpace>,
    pan: f32,
) -> (Response, mixer::DragEdit) {
    let resp = ui.interact(
        rect,
        id,
        if space.is_some() {
            Sense::click()
        } else {
            Sense::click_and_drag()
        },
    );
    let (shown_pan, edit) = if space.is_some() {
        (0., mixer::DragEdit::None)
    } else {
        mixer::pan_gesture(ui, &resp, pan)
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Richting"));
    let p = ui.painter();
    let c = rect.center()
        + vec2(
            0.,
            if resp.is_pointer_button_down_on() {
                1.
            } else {
                0.
            },
        );
    p.circle(
        c,
        11.,
        FIELD,
        Stroke::new(
            1.,
            if resp.hovered() || resp.has_focus() {
                NEON_BRIGHT
            } else {
                LINE
            },
        ),
    );
    p.circle_stroke(c, 9.5, Stroke::new(1., SOFT_LINE));
    head(p, c, 2.8);
    let angle = space
        .map_or(shown_pan * 90., |s| s.angle_deg as f32)
        .to_radians();
    source(
        p,
        c + bearing(angle) * 7.6,
        2.1,
        angle.cos() < 0.,
        if space.is_some() { NEON_BRIGHT } else { FAINT },
    );
    let help = if space.is_some() {
        "Richting · open de luisterkoepel"
    } else {
        "Richting · klik voor de luisterkoepel, sleep voor links/rechts"
    };
    (
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(help),
        edit,
    )
}

fn distance_unit(m: f64) -> f32 {
    ((m.clamp(0.25, 12.) / 0.25).ln() / 48_f64.ln()) as f32
}

fn distance_at(t: f32) -> f64 {
    0.25 * 48_f64.powf(f64::from(t.clamp(0., 1.)))
}

fn shell_radius(distance: f64, radius: f32) -> f32 {
    19. + (radius - 19.) * distance_unit(distance)
}

fn arc(p: &Painter, c: Pos2, r: f32, a: f32, b: f32, stroke: Stroke) {
    p.add(Shape::line(
        (0..=48)
            .map(|i| c + bearing(a + (b - a) * i as f32 / 48.) * r)
            .collect(),
        stroke,
    ));
}

fn compass(p: &Painter, c: Pos2, r: f32) {
    p.circle_filled(c + vec2(1., 3.), r + 9., OBSIDIAN);
    p.circle(c, r + 8., RAISED, Stroke::new(1., SOFT_LINE));
    arc(p, c, r + 7.6, -PI * 0.62, 0.4, Stroke::new(1.4, MUTED));
    p.circle(c, r + 4., OBSIDIAN, Stroke::new(1.2, LINE));
    // Concentric, slightly offset surfaces give the concave glass its single work light.
    for i in (0..32).rev() {
        let t = i as f32 / 32.;
        p.circle_filled(
            c - vec2(0.085, 0.12) * r * (1. - t),
            r * t + 0.8,
            NEON_DEEP.lerp_to_gamma(OBSIDIAN, 0.45 + t * 0.55),
        );
    }
    for m in [0.35, 1., 3.5, 12.] {
        let ring = shell_radius(m, r);
        p.circle_stroke(
            c,
            ring,
            Stroke::new(
                1.,
                if m == 1. {
                    BRONZE.gamma_multiply(0.75)
                } else {
                    SOFT_LINE.gamma_multiply(0.70)
                },
            ),
        );
    }
    for i in 0..72 {
        let d = bearing(i as f32 * TAU / 72.);
        let major = i % 6 == 0;
        p.line_segment(
            [c + d * (r - if major { 6. } else { 2. }), c + d * r],
            Stroke::new(1., if major { BRONZE } else { LINE }),
        );
    }
    for i in 0..4 {
        let d = bearing(i as f32 * PI / 2.);
        p.line_segment(
            [c + d * 16., c + d * (r - 8.)],
            Stroke::new(0.75, SOFT_LINE.gamma_multiply(0.65)),
        );
    }
    for (text, x, y, align) in [
        ("VOOR", 0., -1., Align2::CENTER_BOTTOM),
        ("ACHTER", 0., 1., Align2::CENTER_TOP),
        ("L", -1., 0., Align2::RIGHT_CENTER),
        ("R", 1., 0., Align2::LEFT_CENTER),
    ] {
        p.text(
            c + vec2(x, y) * (r + 11.),
            align,
            text,
            FontId::monospace(9.5),
            MUTED,
        );
    }
    p.text(
        c + bearing(2.07) * shell_radius(1., r),
        Align2::LEFT_TOP,
        "1 m",
        FontId::monospace(10.),
        GOLD,
    );
    head(p, c, 8.5);
}

impl Studio {
    pub(crate) fn open_richting(&mut self, name: &str) {
        self.select(Channel::Track(name.into()), None);
        self.spatial_open = true;
    }

    pub(crate) fn close_richting(&mut self, ctx: &Context) {
        if self.spatial_drag.take().is_some() {
            ctx.stop_dragging();
            self.preview_at = None;
            if self.pending_change.is_some() {
                self.hear_change(self.hear_after);
            } else {
                self.restore_heard_project();
            }
        }
        self.spatial_open = false;
    }

    fn set_space(
        &mut self,
        doc: &Arc<Document>,
        name: &str,
        value: Option<TrackSpace>,
        commit: bool,
    ) {
        let mut project = doc.project.clone();
        let Some(track) = project.tracks.get_mut(name) else {
            return;
        };
        if commit
            && name == "vloeibare_snaar"
            && track.space != value
            && value.is_some_and(|s| s.angle_deg.abs() > 90.)
        {
            self.tutorial_action(StepGoal::Richting);
        }
        track.space = value;
        self.spatial_drag = if commit {
            None
        } else {
            value.map(|s| (name.into(), s))
        };
        self.edit_heard_project(doc, project, commit);
    }

    fn space_at(&self, name: &str, doc: &Document) -> Option<TrackSpace> {
        self.spatial_drag
            .as_ref()
            .filter(|(track, _)| track == name)
            .map(|(_, s)| *s)
            .or_else(|| doc.project.tracks.get(name)?.space)
    }

    pub(crate) fn richting_window(&mut self, ctx: &Context) {
        if !self.spatial_open {
            return;
        }
        let Some(saved) = self.doc.clone() else {
            return;
        };
        let Some(doc) = self.heard_document(&saved) else {
            self.close_richting(ctx);
            self.error("Het voorstel kan niet worden geopend in Richting.");
            return;
        };
        let Some(Channel::Track(selected)) = self
            .track
            .clone()
            .filter(|ch| ch.track(&doc.project).is_some())
        else {
            self.close_richting(ctx);
            return;
        };
        let width = (ctx.content_rect().width() - 48.).clamp(280., 560.);
        let mut close = false;
        egui::Window::new("Richting")
            .id(Id::unique("richting_dome"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, vec2(0., -8.))
            .frame(cockpit_frame(false).inner_margin(14))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 5.;
                ui.horizontal(|ui| {
                    ui.label(strong("Richting", 21.));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = ui.add(Keycap::new("Sluiten").small()).clicked();
                    });
                });
                if let Some(line) = self.tutorial_instruction() {
                    ui.label(strong(line, 13.).color(GOLD));
                }
                if close {
                    return;
                }
                paint_brushed_surface(
                    ui,
                    ui.available_rect_before_wrap().intersect(ui.clip_rect()),
                    4.,
                    0.24,
                    false,
                );
                let diameter = (width * 0.625).min((ctx.content_rect().height() - 246.).max(156.));
                ui.horizontal_top(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(diameter, diameter), Sense::hover());
                    self.draw_orbs(ui, rect, &doc, &selected);
                    ui.vertical(|ui| {
                        // Short ensembles sit opposite the listener. Longer lists use the full height.
                        let rows = doc.project.order.len() as f32 * 49.;
                        ui.add_space(((diameter - rows) * 0.40).clamp(8., 72.));
                        egui::ScrollArea::vertical()
                            .id_salt("richting_sporen")
                            .max_height((diameter - 24.).max(32.))
                            .show(ui, |ui| {
                                for name in &doc.project.order {
                                    let active =
                                        self.track.as_ref().is_some_and(|ch| ch.name() == name);
                                    let label = crate::display_nl::human_label(name);
                                    let r = ui.add(
                                        Keycap::new(label)
                                            .accent(NEON)
                                            .selected(active)
                                            .left()
                                            .truncate()
                                            .min_size(vec2(ui.available_width(), 26.)),
                                    );
                                    let placement = self.space_at(name, &doc);
                                    let color = source_color(name, placement, active);
                                    let rear = placement.is_some_and(|s| s.angle_deg.abs() > 90.);
                                    source(
                                        ui.painter(),
                                        r.rect.right_center() - vec2(12., 0.),
                                        4.2,
                                        rear,
                                        color,
                                    );
                                    if r.clicked() {
                                        self.select(Channel::Track(name.clone()), None);
                                    }
                                    if let Some(space) = placement {
                                        let place = SpacePreset::ALL
                                            .into_iter()
                                            .find(|preset| preset.space() == space)
                                            .map(|preset| {
                                                format!(
                                                    "{} · {:.2} m",
                                                    preset.label_nl(),
                                                    space.distance_m
                                                )
                                            })
                                            .unwrap_or_else(|| {
                                                format!(
                                                    "{:.0}° · {:.0}° hoog · {:.2} m",
                                                    space.angle_deg,
                                                    space.height_deg,
                                                    space.distance_m
                                                )
                                            });
                                        ui.add(egui::Label::new(small(place)).truncate());
                                    }
                                }
                            });
                    });
                });
                ui.label(small("Trek de klank achter je oor."));
                ui.separator();
                let Some(Channel::Track(current)) = self.track.clone() else {
                    return;
                };
                let value = self.space_at(&current, &doc);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    for preset in SpacePreset::ALL {
                        let label = preset.label_nl();
                        let space = preset.space();
                        let key = ui.add(
                            Keycap::new(label)
                                .small()
                                .min_size(vec2(0., 22.))
                                .selected(value == Some(space)),
                        );
                        if preset == SpacePreset::BehindShoulder {
                            spotlight(ui, SpotlightTarget::RichtingBehind, key.rect);
                        }
                        if key.clicked() {
                            self.set_space(&doc, &current, Some(space), true);
                        }
                    }
                });
                ui.add_space(3.);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    for axis in Axis::ALL {
                        let mut space = self.space_at(&current, &doc).unwrap_or_default();
                        let mut unit = axis.unit(space);
                        let label = axis.label();
                        ui.vertical(|ui| {
                            ui.set_width(((width - 104.) / 4. - 5.).clamp(65., 111.));
                            ui.vertical_centered(|ui| {
                                let resp = titanium_dial(
                                    ui,
                                    &mut unit,
                                    axis.unit(TrackSpace::default()),
                                    label,
                                );
                                let dragging = self
                                    .spatial_drag
                                    .as_ref()
                                    .is_some_and(|(track, _)| track == &current);
                                if (resp.drag_stopped() && dragging)
                                    || (resp.changed() && !resp.drag_stopped())
                                {
                                    axis.set(&mut space, unit);
                                    self.set_space(
                                        &doc,
                                        &current,
                                        Some(space),
                                        !resp.dragged() || resp.drag_stopped(),
                                    );
                                }
                                ui.label(small(label));
                                ui.label(
                                    egui::RichText::new(axis.readout(space))
                                        .monospace()
                                        .size(11.)
                                        .color(BONE),
                                );
                            });
                        });
                    }
                    if ui.add(Keycap::new("Midden (uit)").small()).clicked() {
                        self.set_space(&doc, &current, None, true);
                    }
                });
            });
        if close {
            self.close_richting(ctx);
        }
    }

    fn draw_orbs(&mut self, ui: &mut Ui, rect: Rect, doc: &Arc<Document>, selected: &str) {
        let c = rect.center();
        let r = rect.width() * 0.5 - 24.;
        let p = ui.painter().clone();
        compass(&p, c, r);
        // The selected source gets the top hit target when several share a place.
        for name in doc
            .project
            .order
            .iter()
            .filter(|n| n.as_str() != selected)
            .chain(doc.project.order.iter().filter(|n| n.as_str() == selected))
        {
            let current = self.space_at(name, doc);
            let mut s = current.unwrap_or_default();
            let dir = bearing(s.angle_deg.to_radians() as f32);
            let floor = c + dir * shell_radius(s.distance_m, r);
            let lift = s.height_deg as f32 / 90. * 17.;
            let at = floor - vec2(0., lift);
            let rear = dir.y > 0.00001;
            let response = ui.interact(
                Rect::from_center_size(at, vec2(23., 23.)),
                Id::unique(("richting_bron", name)),
                Sense::click_and_drag(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name)
            });
            if response.clicked() || response.drag_started() {
                self.select(Channel::Track(name.clone()), None);
            }
            if response.dragged() {
                let delta = if response.drag_started() {
                    response.total_drag_delta().unwrap_or_default()
                } else {
                    response.drag_delta()
                };
                if delta != Vec2::ZERO {
                    let v = floor + delta - c;
                    s.angle_deg = f64::from(v.x.atan2(-v.y).to_degrees());
                    s.distance_m = distance_at((v.length() - 19.) / (r - 19.));
                }
                let wheel = ui.input(|i| i.smooth_scroll_delta().y);
                s.height_deg = (s.height_deg + f64::from(wheel) * 0.20).clamp(-60., 90.);
                if current != Some(s) {
                    self.set_space(doc, name, Some(s), false);
                }
            } else if response.drag_stopped()
                && self
                    .spatial_drag
                    .as_ref()
                    .is_some_and(|(track, _)| track == name)
            {
                self.set_space(doc, name, Some(s), true);
            }
            let chosen = name == selected;
            let color = source_color(name, current, chosen);
            if chosen && current.is_some() {
                p.line_segment(
                    [c + dir * 16., floor - dir * 13.],
                    Stroke::new(1., NEON_SOFT.gamma_multiply(0.48)),
                );
                let azimuth = s.angle_deg.to_radians() as f32;
                arc(
                    &p,
                    c,
                    r + 2.5,
                    azimuth - 0.045,
                    azimuth + 0.045,
                    Stroke::new(1.6, NEON_SOFT),
                );
            }
            if rear {
                for i in 0..6 {
                    let start = i as f32 * TAU / 6.;
                    arc(
                        &p,
                        floor,
                        11.5,
                        start,
                        start + 0.52,
                        Stroke::new(1., BRONZE),
                    );
                }
            }
            if lift.abs() > 0.5 || response.hovered() || response.dragged() {
                p.circle_filled(floor, 3.2, OBSIDIAN);
                p.line_segment([floor, at], Stroke::new(1.6, BRONZE));
            }
            if chosen {
                p.circle_stroke(at, 9.5, Stroke::new(2.5, NEON_GLOW));
                p.circle_stroke(at, 9.5, Stroke::new(0.8, NEON_SOFT));
            }
            source(&p, at, if chosen { 6. } else { 5. }, rear, color);
            response
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text(format!(
                    "{} · sleep om te plaatsen, draai het wiel voor hoogte",
                    crate::display_nl::human_label(name)
                ));
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Axis {
    Angle,
    Height,
    Distance,
    Orbit,
}

impl Axis {
    pub(crate) const ALL: [Self; 4] = [Self::Angle, Self::Height, Self::Distance, Self::Orbit];

    pub(crate) fn for_path(path: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|axis| axis.path() == path)
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Angle => "space.angle_deg",
            Self::Height => "space.height_deg",
            Self::Distance => "space.distance_m",
            Self::Orbit => "space.orbit",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Angle => "Hoek",
            Self::Height => "Hoogte",
            Self::Distance => "Afstand",
            Self::Orbit => "Omloop",
        }
    }
    fn unit(self, s: TrackSpace) -> f32 {
        match self {
            Self::Angle => ((s.angle_deg + 180.) / 360.) as f32,
            Self::Height => ((s.height_deg + 60.) / 150.) as f32,
            Self::Distance => distance_unit(s.distance_m),
            Self::Orbit => s.orbit as f32,
        }
    }
    fn set(self, s: &mut TrackSpace, t: f32) {
        match self {
            Self::Angle => s.angle_deg = (f64::from(t) * 360. - 180.).round(),
            Self::Height => s.height_deg = (f64::from(t) * 150. - 60.).round(),
            Self::Distance => s.distance_m = (distance_at(t) * 100.).round() / 100.,
            Self::Orbit => s.orbit = (f64::from(t) * 100.).round() / 100.,
        }
    }
    fn readout(self, s: TrackSpace) -> String {
        match self {
            Self::Angle => format!("{:.0}°", s.angle_deg),
            Self::Height => format!("{:.0}°", s.height_deg),
            Self::Distance => format!("{:.2} m", s.distance_m),
            Self::Orbit => format!("{:.0}%", s.orbit * 100.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::TestUi;
    use egui::{Event, PointerButton};

    fn drag_richting(ui: &mut TestUi) -> (Arc<Document>, String, Pos2) {
        ui.size = vec2(1280., 760.);
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        let name = model::add_track(&mut project, "Fluit", None);
        let doc = Arc::new(base.with_project(project));
        ui.studio.doc = Some(doc.clone());
        ui.studio.open_richting(&name);
        for _ in 0..3 {
            ui.draw(vec![]);
        }
        let start = ui
            .ctx
            .read_response(Id::unique(("richting_bron", &name)))
            .unwrap()
            .rect
            .center();
        let end = start + vec2(35., 13.);
        ui.draw(vec![Event::PointerMoved(start)]);
        ui.draw(vec![button(start, true)]);
        ui.draw(vec![Event::PointerMoved(end)]);
        assert!(ui.studio.spatial_drag.is_some());
        (doc, name, end)
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        }
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn richting_undo_mid_drag_cannot_commit_on_release() {
        for release_in_same_frame in [false, true] {
            let mut ui = TestUi::new();
            let (doc, name, end) = drag_richting(&mut ui);
            let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
            let mut events = vec![Event::ModifiersChanged(ctrl), key(Key::Z, ctrl)];
            if release_in_same_frame {
                events.push(button(end, false));
            }
            ui.draw(events);
            assert!(ui.studio.spatial_drag.is_none());
            if !release_in_same_frame {
                let end = end + vec2(12., -3.);
                ui.draw(vec![
                    Event::ModifiersChanged(Modifiers::NONE),
                    Event::PointerMoved(end),
                ]);
                ui.draw(vec![button(end, false)]);
            }
            assert_eq!(
                ui.studio.doc.as_ref().unwrap().project.tracks[&name].space,
                doc.project.tracks[&name].space
            );
            let commands: Vec<_> = ui.commands.try_iter().collect();
            assert!(
                commands
                    .iter()
                    .any(|cmd| matches!(cmd, Command::Undo(false)))
            );
            assert!(!commands.iter().any(|cmd| matches!(cmd, Command::Edit(..))));
        }
    }

    #[test]
    fn richting_escape_mid_drag_restores_the_proef_voorstel() {
        let mut ui = TestUi::new();
        let (doc, name, end) = drag_richting(&mut ui);
        let mut project = doc.project.clone();
        project.tracks.get_mut(&name).unwrap().space = Some(SpacePreset::BehindShoulder.space());
        let proposed_text = project.to_text().unwrap();
        ui.studio.pending_change = Some(Box::new(PendingChange {
            dir: doc.dir.clone(),
            diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
            original_text: doc.text.clone(),
            proposed_text: proposed_text.clone(),
            generated_files: vec![],
            wrote_full_project: false,
        }));
        ui.studio.guide.proef = Some(crate::guide::GuideProef {
            text: proposed_text.clone(),
            beat: 2.,
            heard_before: true,
            listening_before: None,
            module: None,
            summary: None,
        });
        ui.studio.hear_change(true);
        ui.commands.try_iter().for_each(drop);
        ui.draw(vec![key(Key::Escape, Modifiers::NONE)]);
        ui.draw(vec![button(end, false)]);
        assert!(!ui.studio.spatial_open);
        assert!(ui.studio.spatial_drag.is_none());
        assert!(ui.studio.hear_after);
        let commands: Vec<_> = ui.commands.try_iter().collect();
        assert!(commands.iter().any(|cmd| matches!(cmd, Command::ListenChange(Some(text), 2., _, None, _) if text == &proposed_text)));
        assert!(
            !commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Restore | Command::Edit(..)))
        );
    }

    #[test]
    fn richting_drag_and_height_wheel_are_one_edit() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        let name = model::add_track(&mut project, "Fluit", None);
        ui.studio.doc = Some(Arc::new(base.with_project(project)));
        ui.studio.open_richting(&name);
        for _ in 0..3 {
            ui.draw(vec![]);
        }
        let source = ui
            .ctx
            .read_response(Id::unique(("richting_bron", &name)))
            .unwrap();
        let start = source.rect.center();
        let end = start + vec2(35., 13.);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        ui.draw(vec![Event::PointerMoved(start)]);
        ui.draw(vec![button(start, true)]);
        ui.draw(vec![Event::PointerMoved(end)]);
        let (_, before_wheel) = ui.studio.spatial_drag.clone().expect("dragging the source");
        ui.scroll(end, 48.);
        let (_, raised) = ui.studio.spatial_drag.clone().expect("same gesture");
        assert_eq!(
            (raised.angle_deg, raised.distance_m),
            (before_wheel.angle_deg, before_wheel.distance_m)
        );
        assert!(raised.height_deg > before_wheel.height_deg);
        assert!(
            ui.studio.doc.as_ref().unwrap().project.tracks[&name]
                .space
                .is_none()
        );
        assert!(
            !ui.commands
                .try_iter()
                .any(|cmd| matches!(cmd, Command::Edit(..)))
        );
        ui.draw(vec![button(end, false)]);
        assert_eq!(
            ui.studio.doc.as_ref().unwrap().project.tracks[&name].space,
            Some(raised)
        );
        assert!(ui.studio.spatial_drag.is_none());
        assert_eq!(
            ui.commands
                .try_iter()
                .filter(|cmd| matches!(cmd, Command::Edit(..)))
                .count(),
            1
        );
    }
}
