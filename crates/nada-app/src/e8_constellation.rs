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
    Cadence,
    Mirror,
    Clock,
}

impl Gesture {
    fn destination(self, root: RootId) -> (RootId, Option<RootId>) {
        match self {
            Self::Neighbor => (neighbors(root)[usize::from(coxeter_ring(root).1)], None),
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
    from: RootId,
    to: RootId,
    partner: Option<RootId>,
    at: f64,
}

#[derive(Clone, Copy, Default)]
struct Constellation {
    input: Option<RootId>,
    selected: Option<RootId>,
    previous: Option<RootId>,
    motion: Option<Move>,
}

impl Constellation {
    fn step(&mut self, from: RootId, gesture: Gesture, at: f64) -> RootId {
        let (to, partner) = gesture.destination(from);
        self.previous = Some(from);
        self.selected = Some(to);
        self.motion = Some(Move {
            from,
            to,
            partner,
            at,
        });
        to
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
    format!("Ster {} · {shell}", u16::from(root.get()) + 1)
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
                self.tutorial_action(crate::StepGoal::E8);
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
        if state.input != root {
            state.input = root;
            if state.selected != root {
                state.previous = state.selected;
                state.selected = root;
                state.motion = None;
            }
        }
        let compact = ui.layout().is_horizontal();
        let side = ui.available_width().min(max_size);
        let (_, rect) = ui.allocate_space(vec2(side, side));
        let map = ui.interact(rect, Id::unique((id, "stars")), Sense::click());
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
        if map.clicked() {
            map.request_focus();
            if let Some(r) = hovered {
                state.previous = state.selected.filter(|previous| *previous != r);
                state.selected = Some(r);
                state.motion = None;
                choice = Some(Choice::Root(r));
            }
        }
        let now = ui.input(|i| i.time);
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
            painter.line_segment([from, to], Stroke::new(1.1, CYAN.gamma_multiply(0.52)));
            painter.circle_stroke(from, 3.9, Stroke::new(1., CYAN));
        }
        if let Some(r) = state.selected {
            let mut p = points(r);
            if let Some(motion) = state.motion {
                let t = ((now - motion.at) / 0.55).clamp(0., 1.) as f32;
                let t = t * t * (3. - 2. * t);
                p = if motion.to == antipode(motion.from) {
                    let side = 2. * t - 1.;
                    rect.center() + (points(motion.to) - rect.center()) * side
                } else {
                    points(motion.from).lerp(points(motion.to), t)
                };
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
            ui.label(
                egui::RichText::new(star_label(r, ui.input(|i| i.modifiers.shift))).color(BONE),
            );
            ui.horizontal_wrapped(|ui| {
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
                    let link = ui.small_keycap(label);
                    self.note_hover(&link, label, help, None);
                    if link.clicked() {
                        choice = Some(Choice::Root(state.step(r, gesture, now)));
                    }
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
            render(vec![key(egui::Key::ArrowUp)]),
            Some(Choice::Root(Gesture::Neighbor.destination(next).0))
        );
    }

    #[test]
    fn gestures_land_on_exact_roots() {
        for r in roots() {
            let mut state = Constellation::default();
            for gesture in [
                Gesture::Neighbor,
                Gesture::Cadence,
                Gesture::Mirror,
                Gesture::Clock,
            ] {
                let to = state.step(r, gesture, 1.);
                assert_eq!(state.selected, Some(to));
                let motion = state.motion.unwrap();
                assert_eq!(motion.from, r);
                match gesture {
                    Gesture::Neighbor => assert_eq!(dot(r, to), 1),
                    Gesture::Cadence => {
                        let partner = motion.partner.unwrap();
                        assert_eq!(dot(r, partner), -1);
                        assert_eq!(cadence_resolve(r, partner), Some(to));
                    }
                    Gesture::Mirror => assert_eq!(dot(r, to), -2),
                    Gesture::Clock => assert_eq!(to, coxeter_next(r)),
                }
            }
        }
    }
}
