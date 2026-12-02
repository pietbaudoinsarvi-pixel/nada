use crate::{Studio, theme::*};
use eframe::egui::{self, Id, Sense, Stroke, Ui, vec2};
use nada_core::e8_ontology::{
    H4Shell, RootFamily, RootId, antipode, cadence_pairs, cadence_resolve, coxeter_next,
    coxeter_ring, coxeter_xy, h4_shell, neighbors, roots,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Root(RootId),
    Rhythm(RootId),
}

#[derive(Clone, Copy)]
enum Gesture {
    Neighbor,
    LowerNeighbor,
    ClockBack,
    Cadence,
    Mirror,
    Clock,
}

impl Gesture {
    fn destination(self, root: RootId) -> (RootId, Option<RootId>) {
        match self {
            Self::Neighbor | Self::LowerNeighbor => {
                let [x, y] = coxeter_xy(root);
                let direction = if matches!(self, Self::Neighbor) {
                    1.
                } else {
                    -1.
                };
                // Prefer a nearby star in the requested vertical direction.
                let cost = |r| {
                    let [nx, ny] = coxeter_xy(r);
                    let dy = (ny - y) * direction;
                    (nx - x).abs() * 2. + dy.abs() + if dy <= 0.0001 { 4. } else { 0. }
                };
                let adjacent = neighbors(root);
                let next = adjacent
                    .iter()
                    .min_by(|&&a, &&b| cost(a).total_cmp(&cost(b)));
                (next.copied().unwrap_or(root), None)
            }
            Self::ClockBack => ((0..29).fold(root, |r, _| coxeter_next(r)), None),
            Self::Cadence => {
                // A summand of −α has inner product −1 with α.
                let opposite = antipode(root);
                let (left, _) = cadence_pairs(opposite)[usize::from(root.get()) % 28];
                let partner = left;
                (cadence_resolve(root, partner).unwrap(), Some(partner))
            }
            Self::Mirror => (antipode(root), None),
            Self::Clock => (coxeter_next(root), None),
        }
    }
}

#[derive(Clone, Copy)]
struct Move {
    start: egui::Vec2,
    to: RootId,
    partner: Option<RootId>,
    at: f64,
}

fn projection(root: RootId) -> egui::Vec2 {
    let [x, y] = coxeter_xy(root);
    vec2(x, -y)
}

impl Move {
    fn progress(self, now: f64) -> f32 {
        let t = ((now - self.at) / 0.55).clamp(0., 1.) as f32;
        t * t * (3. - 2. * t)
    }

    fn position(self, now: f64) -> egui::Vec2 {
        self.start + (projection(self.to) - self.start) * self.progress(now)
    }
}

#[derive(Clone, Copy, Default)]
struct Constellation {
    gesture_entry: Option<crate::StepSnapshot>,
    input: Option<RootId>,
    selected: Option<RootId>,
    previous: Option<RootId>,
    motion: Option<Move>,
}

impl Constellation {
    fn step(&mut self, from: RootId, gesture: Gesture, at: f64) -> RootId {
        let (to, partner) = gesture.destination(from);
        self.glide(Some(from), to, partner, at);
        to
    }

    fn glide(&mut self, from: Option<RootId>, to: RootId, partner: Option<RootId>, at: f64) {
        let start = self
            .motion
            .map(|m| m.position(at))
            .or_else(|| from.map(projection))
            .unwrap_or_default();
        self.previous = from;
        self.selected = Some(to);
        self.motion = Some(Move {
            start,
            to,
            partner,
            at,
        });
    }
}

fn taxonomy(root: RootId) -> String {
    let family = match root.family() {
        RootFamily::FaceDyad => "Instrument (Face)",
        RootFamily::AnswerDyad => "Antwoord (Answer)",
        RootFamily::Crossing => "Kruising",
        RootFamily::Spinor => "",
    };
    let shell = match h4_shell(root) {
        H4Shell::Speaking => "Directe klank",
        H4Shell::Haunting => "Nasleep",
    };
    let label = root.label();
    if family.is_empty() {
        format!("{label} · {shell}")
    } else {
        format!("{label} · {family} · {shell}")
    }
}

/// The short name is the audible gesture. Shift exposes the exact lattice identity.
pub(crate) fn star_label(root: RootId, detail: bool) -> String {
    if detail {
        return format!("E8 #{} · {}", root.get(), taxonomy(root));
    }
    let shell = match h4_shell(root) {
        H4Shell::Speaking => "directe klank",
        H4Shell::Haunting => "lange nasleep",
    };
    let family = match root.family() {
        RootFamily::FaceDyad => "Aanslag",
        RootFamily::AnswerDyad => "Weerklank",
        RootFamily::Crossing => "Kruising",
        RootFamily::Spinor => "Zweving",
    };
    format!("{family} · {shell}")
}

impl Studio {
    pub(crate) fn constellation_rhythm(
        &mut self,
        doc: &std::sync::Arc<crate::Document>,
        track: &str,
        root: RootId,
    ) {
        let mut project = doc.project.clone();
        match nada_core::rigs::apply_e8_quasicrystal_rhythm(&mut project, track, root.get(), 1) {
            Ok(_) => {
                self.edit(doc, project);
            }
            Err(error) => self.error(error),
        }
    }

    pub(crate) fn constellation(
        &mut self,
        ui: &mut Ui,
        id: Id,
        root: Option<RootId>,
        max_size: f32,
        rhythm: bool,
    ) -> Option<Choice> {
        let mut state: Constellation = ui.data_mut(|data| data.get_temp(id)).unwrap_or_default();
        let now = ui.input(|i| i.time);
        if state.input != root {
            state.input = root;
            if state.selected != root {
                if let Some(to) = root {
                    state.glide(state.selected, to, None, now);
                } else {
                    state.previous = state.selected;
                    state.selected = None;
                    state.motion = None;
                }
            }
        }
        let journey = id == Id::unique("journey_glass");
        if journey
            && ui.input(|i| {
                i.pointer.any_pressed()
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Key {
                                pressed: true,
                                repeat: false,
                                ..
                            }
                        )
                    })
            })
        {
            state.gesture_entry = self.tutorial_entry();
        }
        let compact = ui.layout().is_horizontal();
        let side = ui.available_width().min(max_size);
        let (_, rect) = ui.allocate_space(vec2(side, side));
        let map = ui.interact(rect, Id::unique((id, "stars")), Sense::click_and_drag());
        if journey {
            crate::spotlight(ui, crate::SpotlightTarget::Sterrenkaart, rect);
        }
        let mut action = crate::StepGoal::StarGlide;
        let points = |root| {
            let [x, y] = coxeter_xy(root);
            rect.center() + vec2(x, -y) * (side * if compact { 0.44 } else { 0.47 })
        };
        let hovered = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| map.contains_pointer() && rect.contains(*p))
            .and_then(|p| {
                roots()
                    .map(|r| (r, points(r).distance_sq(p)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .filter(|&(_, d)| d <= 64.)
                    .map(|(r, _)| r)
            });
        self.note_hover(
            &map,
            crate::display_nl::STERRENKAART,
            "Kies een ster. De lichtdraden verbinden klanken met verwante boventonen.",
            Some("Klik op een ster. Gebruik de pijltoetsen op de kaart om te stappen."),
        );
        let mut choice = None;
        let map = if let Some(root) = hovered {
            map.on_hover_text(star_label(root, ui.input(|i| i.modifiers.shift)))
        } else {
            map
        };
        if journey
            && map.dragged()
            && let Some(r) = hovered
            && state.selected != Some(r)
        {
            state.glide(state.selected, r, None, now);
            self.tutorial_star_move(state.gesture_entry, r, crate::StepGoal::StarGlide);
        }
        if map.clicked() || map.drag_stopped() {
            map.request_focus();
            if let Some(r) = hovered {
                state.glide(state.selected, r, None, now);
                choice = Some(Choice::Root(r));
            }
        }
        if map.has_focus() {
            ui.memory_mut(|mem| {
                mem.set_focus_lock_filter(
                    map.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
            for (key, gesture) in [
                (egui::Key::ArrowRight, Gesture::Clock),
                (egui::Key::ArrowLeft, Gesture::ClockBack),
                (egui::Key::ArrowDown, Gesture::LowerNeighbor),
                (egui::Key::ArrowUp, Gesture::Neighbor),
            ] {
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                    // The focus filter takes effect on the first pass after clicking.
                    ui.memory_mut(|mem| mem.move_focus(egui::FocusDirection::None));
                    choice = Some(Choice::Root(state.step(
                        state.selected.unwrap_or_default(),
                        gesture,
                        now,
                    )));
                }
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 5., OBSIDIAN);
        paint_neon_halo(
            ui.painter(),
            rect,
            5.,
            state.selected.is_some(),
            map.hovered(),
        );
        for ring in 0..8 {
            let r = roots().find(|&r| coxeter_ring(r) == (ring, 0)).unwrap();
            painter.circle_stroke(
                rect.center(),
                points(r).distance(rect.center()),
                Stroke::new(
                    0.65,
                    if ring % 2 == 0 { LINE } else { NEON_SOFT }.gamma_multiply(0.62),
                ),
            );
        }
        let focus = hovered.or(state.selected);
        let adjacent = focus.map(neighbors);
        if let (Some(focus), Some(adjacent)) = (focus, adjacent) {
            for &r in adjacent {
                painter.line_segment(
                    [points(focus), points(r)],
                    Stroke::new(2.2, NEON_GLOW.gamma_multiply(0.55)),
                );
                painter.line_segment(
                    [points(focus), points(r)],
                    Stroke::new(
                        0.55,
                        if Some(focus) == state.selected {
                            GOLD.gamma_multiply(0.35)
                        } else {
                            NEON.gamma_multiply(0.40)
                        },
                    ),
                );
            }
        }
        for r in roots() {
            let near = adjacent.is_some_and(|n| n.binary_search(&r).is_ok());
            let color = match (near, h4_shell(r)) {
                (true, _) => GOLD.gamma_multiply(0.78),
                (_, H4Shell::Speaking) => BONE.gamma_multiply(0.78),
                _ => MUTED.gamma_multiply(0.62),
            };
            painter.circle_filled(points(r), if near { 1.55 } else { 1.15 }, color);
        }
        if let Some(previous) = state.previous
            && let Some(selected) = state.selected
        {
            let from = points(previous);
            let to = points(selected);
            let trace = if journey { polarity(0.5) } else { CYAN };
            painter.line_segment([from, to], Stroke::new(1.1, trace.gamma_multiply(0.52)));
            painter.circle_stroke(from, 3.9, Stroke::new(1., trace));
        }
        if let Some(r) = state.selected {
            let mut p = points(r);
            if let Some(motion) = state.motion {
                let t = motion.progress(now);
                p = rect.center()
                    + motion.position(now) * (side * if compact { 0.44 } else { 0.47 });
                if let Some(partner) = motion.partner {
                    let approach = points(partner).lerp(p, t);
                    painter
                        .line_segment([approach, p], Stroke::new(0.8, GOLD.gamma_multiply(1. - t)));
                    painter.circle_filled(approach, 2., GOLD.gamma_multiply(1. - t));
                }
                if t < 1. {
                    ui.ctx().request_repaint();
                } else {
                    state.motion = None;
                }
            }
            painter.circle_filled(p, 9., NEON_GLOW);
            painter.circle_stroke(p, 5.4, Stroke::new(1.2, NEON_BRIGHT));
            painter.circle_filled(p, 3.1, GOLD);
            painter.circle_filled(p, 1.1, BONE);
        }
        if let Some(r) = hovered {
            painter.circle_filled(points(r), 7., NEON_GLOW);
            painter.circle_stroke(points(r), 4., Stroke::new(1., NEON_BRIGHT));
            painter.circle_filled(points(r), 1.7, GOLD);
        }
        if compact && !rhythm {
            ui.data_mut(|data| data.insert_temp(id, state));
            return choice;
        }
        if let Some(r) = state.selected {
            // The rack has a wide, shallow face. Keep the star disc and its
            // three playing keys within the same reach, at their full height.
            let mut keys = journey.then(|| {
                let area = egui::Rect::from_min_max(
                    rect.right_top() + vec2(16., 5.),
                    egui::pos2(ui.max_rect().right() - 5., rect.bottom()),
                );
                ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("glass_playing_keys")
                        .max_rect(area)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                )
            });
            let ui = keys.as_mut().unwrap_or(ui);
            ui.label(
                egui::RichText::new(star_label(r, ui.input(|i| i.modifiers.shift))).color(BONE),
            );
            let layout = if journey {
                ui.add_space(3.);
                crate::theme::meter(ui, self.position.master, vec2(ui.available_width(), 7.));
                ui.add_space(9.);
                ui.spacing_mut().item_spacing.y = 6.;
                egui::Layout::top_down(egui::Align::Min)
            } else {
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true)
            };
            ui.with_layout(layout, |ui| {
                for (gesture, label, help) in [
                    (
                        Gesture::Neighbor,
                        "Naar de buurster",
                        "Glijd naar een ster die verwant klinkt.",
                    ),
                    (
                        Gesture::Cadence,
                        "Bots en los op",
                        "Laat twee kleuren botsen en hoor hoe ze samen oplossen.",
                    ),
                    (
                        Gesture::Mirror,
                        "Spiegel de klank",
                        "Hoor hoe de klank omslaat naar zijn tegenpool.",
                    ),
                    (
                        Gesture::Clock,
                        "Volg de ring",
                        "Draai één positie verder op dezelfde ring van dertig.",
                    ),
                ] {
                    if journey
                        && !matches!(
                            gesture,
                            Gesture::Mirror | Gesture::Clock | Gesture::Neighbor
                        )
                    {
                        continue;
                    }
                    let link = if journey {
                        ui.add(
                            Keycap::new(label)
                                .left()
                                .min_size(vec2(ui.available_width(), 33.)),
                        )
                    } else {
                        ui.small_keycap(label)
                    };
                    if journey
                        && let Some(target) = match gesture {
                            Gesture::Mirror => Some(crate::SpotlightTarget::StarMirror),
                            Gesture::Clock => Some(crate::SpotlightTarget::StarRing),
                            _ => None,
                        }
                    {
                        crate::spotlight(ui, target, link.rect);
                    }
                    self.note_hover(&link, label, help, None);
                    if link.clicked() {
                        action = match gesture {
                            Gesture::Mirror => crate::StepGoal::StarMirror,
                            Gesture::Clock => crate::StepGoal::StarRing,
                            _ => crate::StepGoal::StarGlide,
                        };
                        choice = Some(Choice::Root(state.step(r, gesture, now)));
                    }
                }
                if journey {
                    return;
                }
                let label = "Vlecht een ritme";
                let link = ui.add_enabled(rhythm, Keycap::new(label).small());
                self.note_hover(
                    &link,
                    label,
                    "Schrijf een ritme met afwisselend korte en lange tussenruimtes op dit spoor.",
                    None,
                );
                if link.clicked() {
                    choice = Some(Choice::Rhythm(r));
                }
            });
        } else {
            ui.label(small("Kies een ster"));
        }
        if journey && let Some(Choice::Root(r)) = choice {
            self.tutorial_star_move(state.gesture_entry, r, action);
        }
        ui.data_mut(|data| data.insert_temp(id, state));
        choice
    }
}

/// Use the insert's continuous root-to-target interpolation in a short audition.
pub(crate) fn morph_audition(project: &mut nada_core::Project, track: &str, from: RootId) {
    use nada_core::project::Setting::Number;
    let Some(track) = project.tracks.get_mut(track) else {
        return;
    };
    let Some(insert) = track.fx.iter_mut().find(|device| device.kind == "e8") else {
        return;
    };
    let to = insert.params.get("root").cloned().unwrap_or(Number(0.));
    if to == Number(f64::from(from.get())) {
        return;
    }
    insert
        .params
        .insert("root".into(), Number(f64::from(from.get())));
    insert.params.insert("target_root".into(), to);
    insert.params.insert("morph".into(), Number(0.));
    if let Some(name) = &insert.name {
        track.automation.insert(
            format!("fx.{name}.morph"),
            vec![
                (0., Number(0.)),
                (0.55 * project.tempo_bpm / 60., Number(1.)),
            ],
        );
    }
}

pub(crate) fn star_root(value: u8) -> RootId {
    RootId::new(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::e8_ontology::dot;

    #[test]
    fn clicking_a_star_enables_the_clock_and_neighbor_arrow_keys() {
        let mut test = crate::test_ui::TestUi::new();
        let id = Id::unique("keyboard constellation");
        let root = RootId::default();
        let size = 300.;
        let origin = egui::pos2(40., 40.);
        let ctx = test.ctx.clone();
        let mut render = |events| {
            let mut choice = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(580., 520.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(egui::Rect::from_min_size(origin, vec2(560., 450.))),
                        |ui| choice = test.studio.constellation(ui, id, None, size, false),
                    );
                },
            );
            output.textures_delta.clear();
            choice
        };
        render(vec![]);
        let map = ctx.read_response(Id::unique((id, "stars"))).unwrap();
        let [x, y] = coxeter_xy(root);
        let star = map.rect.center() + vec2(x, -y) * (size * 0.47);
        let button = |pressed| egui::Event::PointerButton {
            pos: star,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![egui::Event::PointerMoved(star)]);
        render(vec![button(true)]);
        assert_eq!(render(vec![button(false)]), Some(Choice::Root(root)));
        let next = coxeter_next(root);
        assert_eq!(
            render(vec![key(egui::Key::ArrowRight)]),
            Some(Choice::Root(next))
        );
        assert_eq!(
            render(vec![key(egui::Key::ArrowLeft)]),
            Some(Choice::Root(root))
        );
        let upper = Gesture::Neighbor.destination(root).0;
        assert_eq!(
            render(vec![key(egui::Key::ArrowUp)]),
            Some(Choice::Root(upper))
        );
        assert_eq!(
            render(vec![key(egui::Key::ArrowDown)]),
            Some(Choice::Root(Gesture::LowerNeighbor.destination(upper).0))
        );
    }

    #[test]
    fn a_second_star_takes_over_at_the_current_light_position() {
        let from = RootId::default();
        let to = coxeter_next(from);
        let mut state = Constellation::default();
        state.glide(Some(from), to, None, 2.);
        let halfway = state.motion.unwrap().position(2.275);
        assert!((halfway - (projection(from) + projection(to)) * 0.5).length() < 1e-5);
        let back = antipode(to);
        state.glide(Some(to), back, None, 2.275);
        let motion = state.motion.unwrap();
        assert_eq!(motion.position(2.275), halfway);
        assert!((motion.position(2.826) - projection(back)).length() < 1e-5);
    }

    #[test]
    fn gestures_land_on_exact_roots() {
        for r in roots() {
            let mut state = Constellation::default();
            for gesture in [
                Gesture::Neighbor,
                Gesture::LowerNeighbor,
                Gesture::ClockBack,
                Gesture::Cadence,
                Gesture::Mirror,
                Gesture::Clock,
            ] {
                let to = state.step(r, gesture, 1.);
                assert_eq!(state.selected, Some(to));
                let motion = state.motion.unwrap();
                assert_eq!(motion.start, projection(r));
                match gesture {
                    Gesture::Neighbor | Gesture::LowerNeighbor => assert_eq!(dot(r, to), 1),
                    Gesture::Cadence => {
                        let partner = motion.partner.unwrap();
                        assert_eq!(dot(r, partner), -1);
                        assert_eq!(cadence_resolve(r, partner), Some(to));
                    }
                    Gesture::Mirror => assert_eq!(dot(r, to), -2),
                    Gesture::ClockBack => assert_eq!(coxeter_next(to), r),
                    Gesture::Clock => assert_eq!(to, coxeter_next(r)),
                }
            }
        }
    }
}
