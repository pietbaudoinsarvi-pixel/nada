use crate::theme::{Keycap, NEON_BRIGHT};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use std::f32::consts::{PI, TAU};

pub(crate) const ASH: Color32 = Color32::from_rgb(0x96, 0x9E, 0xAC);
pub(crate) const BONE: Color32 = Color32::from_rgb(0xEC, 0xEF, 0xF4);
pub(crate) const SAFFRON: Color32 = Color32::from_rgb(0xD9, 0xA4, 0x41);
pub(crate) const EMBER: Color32 = Color32::from_rgb(0xE0, 0x5A, 0x3A);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Glyph {
    Play,
    Stop,
    Stilte,
    Kweek,
    Guide,
    Studio,
    E8,
    Bridge,
    Depth,
    DayNight,
    OrganismKeys,
    Ear,
    Headphones,
    Speakers,
    Mic,
    PaintingWalk,
    AgentNada,
    Info,
}

#[derive(Clone, Copy)]
pub(crate) enum GlyphState {
    Idle,
    Hover,
    Active,
}

/// A small engraved tick or a lit progress lamp, independent of font coverage.
pub(crate) fn agent_step(ui: &mut Ui, done: bool, intensity: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(13., 15.), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let gold = crate::theme::GOLD.gamma_multiply(intensity);
    if done {
        p.add(Shape::line(
            vec![c + vec2(-4., 0.), c + vec2(-1., 3.), c + vec2(5., -4.)],
            Stroke::new(1.6, gold),
        ));
    } else {
        p.circle_filled(c, 5., gold.gamma_multiply(0.16));
        p.circle_stroke(c, 4., Stroke::new(1., gold));
        p.circle_filled(c, 1.6, gold);
    }
}

fn key_accent(glyph: Glyph, active: bool) -> Color32 {
    match glyph {
        Glyph::Play | Glyph::Stop => SAFFRON,
        Glyph::Mic if active => EMBER,
        Glyph::Stilte => EMBER,
        _ => NEON_BRIGHT,
    }
}

pub(crate) fn paint_glyph(p: &Painter, rect: Rect, glyph: Glyph, state: GlyphState, live: f32) {
    paint_glyph_sized(p, rect, glyph, state, live, 16.);
}

pub(crate) fn paint_glyph_sized(
    p: &Painter,
    rect: Rect,
    glyph: Glyph,
    state: GlyphState,
    live: f32,
    size: f32,
) {
    paint_with_accent(
        p,
        rect,
        glyph,
        state,
        live,
        size,
        key_accent(glyph, matches!(state, GlyphState::Active)),
    );
}

fn paint_with_accent(
    p: &Painter,
    rect: Rect,
    glyph: Glyph,
    state: GlyphState,
    live: f32,
    size: f32,
    chosen: Color32,
) {
    let dpi = p.pixels_per_point();
    let pixels = dpi.round().max(1.0);
    let bias = if pixels as u32 % 2 == 1 { 0.5 } else { 0.0 };
    let snap = |x: f32| ((x * dpi - bias).round() + bias) / dpi;
    let center = rect.center();
    let scale = size / 16.;
    let origin = pos2(snap(center.x - size * 0.5), snap(center.y - size * 0.5));
    let raw = |x: f32, y: f32| origin + vec2(x, y) * scale;
    let grid = |x: f32, y: f32| pos2(snap(origin.x + x * scale), snap(origin.y + y * scale));
    let ink = match state {
        GlyphState::Idle => ASH.lerp_to_gamma(chosen, 0.18),
        GlyphState::Hover => BONE.lerp_to_gamma(chosen, 0.45),
        GlyphState::Active => chosen,
    };
    let accent = ink;
    let stroke = Stroke::new(pixels / dpi, ink);
    let live = if live.is_finite() {
        live.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let line = |x, y, a, b| p.line_segment([grid(x, y), grid(a, b)], stroke);
    let curve = |points: Vec<Pos2>| p.add(Shape::line(points, stroke));
    let arc = |x, y, rx, ry, a: f32, b: f32| {
        curve(
            (0..=16)
                .map(|i| {
                    let t = a + (b - a) * i as f32 / 16.0;
                    raw(x + rx * t.cos(), y + ry * t.sin())
                })
                .collect(),
        )
    };
    let square = |x, y, side, color| {
        let q = raw(x, y);
        let pixel_edge = |v: f32| (v * dpi).round() / dpi;
        let lo = pos2(pixel_edge(q.x - side * 0.5), pixel_edge(q.y - side * 0.5));
        let hi = lo + vec2(pixel_edge(side), pixel_edge(side));
        p.rect_filled(Rect::from_min_max(lo, hi), 0, color)
    };
    let seed = |x, y| square(x, y, 2.0, accent);
    let wave = |start: f32, end: f32, y: f32, height: f32| {
        curve(
            (0..=20)
                .map(|i| {
                    let t = i as f32 / 20.0;
                    raw(start + (end - start) * t, y + (TAU * t).sin() * height)
                })
                .collect(),
        )
    };
    match glyph {
        Glyph::Headphones => {
            arc(8., 8., 5.5, 6., PI, TAU);
            for x in [2., 11.] {
                p.rect_filled(Rect::from_two_pos(grid(x, 8.), grid(x + 3., 13.)), 1., ink);
            }
        }
        Glyph::Speakers => {
            for x in [1., 9.] {
                let cabinet = Rect::from_two_pos(grid(x, 2.), grid(x + 5., 14.));
                p.rect_stroke(cabinet, 1., stroke, egui::StrokeKind::Inside);
                p.circle_stroke(raw(x + 2.5, 10.1), 1.4 * scale, stroke);
                square(x + 2.5, 5., 1.4 * scale, ink);
            }
        }
        Glyph::Play => {
            p.add(Shape::convex_polygon(
                vec![grid(5., 3.), grid(14., 8.), grid(5., 13.)],
                accent,
                Stroke::NONE,
            ));
        }
        Glyph::Stop => {
            square(8., 8., 8., accent);
        }
        Glyph::Stilte => {
            curve(
                (0..=16)
                    .map(|i| {
                        let t = i as f32 / 16.0;
                        raw(2. + 9. * t, 8. - (TAU * 1.5 * t).sin() * 3.1 * (1. - t))
                    })
                    .collect(),
            );
            p.line_segment(
                [grid(12., 3.), grid(12., 13.)],
                Stroke::new(stroke.width, chosen),
            );
        }
        Glyph::Kweek => {
            p.circle_stroke(raw(6.2, 8.), 3.8, stroke);
            p.circle_stroke(raw(9.8, 8.), 3.8, stroke);
            seed(8., 8.);
        }
        Glyph::Guide => {
            line(2., 12., 6., 12.);
            line(6., 8., 10., 8.);
            line(10., 4., 14., 4.);
        }
        Glyph::Studio => {
            for y in [4., 8., 12.] {
                line(2., y, 14., y);
            }
            line(8., 2., 8., 14.);
        }
        Glyph::E8 => {
            for i in 0..8 {
                let t = -PI * 0.5 + TAU * i as f32 / 8.0 + live * TAU / 30.0;
                let (sin, cos) = t.sin_cos();
                p.line_segment(
                    [
                        grid(8. + 3. * cos, 8. + 3. * sin),
                        grid(8. + 6. * cos, 8. + 6. * sin),
                    ],
                    if i == 0 {
                        Stroke::new(stroke.width, accent)
                    } else {
                        stroke
                    },
                );
            }
        }
        Glyph::Bridge => {
            arc(8., 11., 5., 3., PI, TAU);
            curve(
                (0..=12)
                    .map(|i| {
                        let t = i as f32 / 12.0;
                        raw(2. + t * 12., 8. - (PI * t).sin() * 0.5 * live)
                    })
                    .collect(),
            );
            seed(8., 8.);
        }
        Glyph::Depth => {
            for r in [2., 4., 6.] {
                arc(8., 6., r, r, 0., PI);
            }
        }
        Glyph::DayNight => {
            let d = 3.0 * live;
            let radius = 6.0;
            if live < 1.0 {
                p.circle_stroke(
                    raw(8.0, 8.0),
                    radius,
                    Stroke::new(stroke.width, ink.gamma_multiply(1.0 - live)),
                );
            }
            if live > 0.0 {
                // The two arcs meet where circles separated by d cross.
                let outer = (-d / (2.0 * radius)).acos();
                let inner = (d / (2.0 * radius)).acos();
                let mut points = Vec::with_capacity(33);
                for (x, start, end, first) in [(8.0, -outer, outer, 0), (8.0 - d, inner, -inner, 1)]
                {
                    points.extend((first..=16).map(|i| {
                        let t = start + (end - start) * i as f32 / 16.0;
                        raw(x + radius * t.cos(), 8.0 + radius * t.sin())
                    }));
                }
                p.add(Shape::line(
                    points,
                    Stroke::new(stroke.width, ink.gamma_multiply(live)),
                ));
            }
        }
        Glyph::OrganismKeys => {
            for x in [4., 8., 12.] {
                line(x, 4., x, 12.);
            }
            wave(2., 14., 8., 1.5 + 0.7 * live);
        }
        Glyph::Ear => {
            for r in [3., 6.] {
                arc(4., 12., r, r, -PI * 0.5, 0.);
            }
            seed(11., 5.5 - live);
        }
        Glyph::Mic => {
            let lo = grid(6., 2.);
            let hi = grid(10., 9.);
            let capsule = Rect::from_min_max(
                pos2(
                    (lo.x * dpi - bias).round() / dpi,
                    (lo.y * dpi - bias).round() / dpi,
                ),
                pos2(
                    (hi.x * dpi + bias).round() / dpi,
                    (hi.y * dpi + bias).round() / dpi,
                ),
            );
            if matches!(state, GlyphState::Active) {
                p.rect_filled(
                    capsule.expand(1.),
                    3,
                    chosen.gamma_multiply(0.14 + 0.18 * live),
                );
            }
            p.rect_filled(
                capsule,
                2,
                if matches!(state, GlyphState::Active) {
                    chosen
                } else {
                    ink
                },
            );
            curve(vec![
                grid(4., 7.),
                grid(4., 9.),
                grid(5., 11.),
                grid(7., 12.),
                grid(9., 12.),
                grid(11., 11.),
                grid(12., 9.),
                grid(12., 7.),
            ]);
            line(8., 12., 8., 15.);
            line(6., 15., 10., 15.);
        }
        Glyph::PaintingWalk => {
            let point = |t: f32| {
                let u = 1.0 - t;
                raw(
                    3.0 * u.powi(3) + 42.0 * u * u * t + 6.0 * u * t * t + 13.0 * t.powi(3),
                    13.0 * u.powi(3) + 39.0 * u * u * t + 9.0 * u * t * t + 3.0 * t.powi(3),
                )
            };
            curve((0..=20).map(|i| point(i as f32 / 20.)).collect());
            let mid = point(0.5 + live * 0.06) - origin;
            seed(mid.x, mid.y);
        }
        Glyph::AgentNada => {
            let half = 2.0 + 0.5 * live;
            arc(6., 8., half, 5., PI * 0.5, PI * 1.5);
            arc(10., 8., half, 5., -PI * 0.5, PI * 0.5);
            seed(8., 8.);
        }
        Glyph::Info => {
            p.circle_stroke(raw(8., 8.), 6., stroke);
            line(8., 8., 8., 11.);
            seed(8., 5.);
        }
    }
}

/// A real egui button keeps the label, vector, and keyboard target together.
pub(crate) fn button(
    ui: &mut Ui,
    glyph: Glyph,
    text: &str,
    active: bool,
    live: f32,
) -> egui::Response {
    widget(ui, glyph, text, active, live, None)
}

pub(crate) fn icon_button(
    ui: &mut Ui,
    glyph: Glyph,
    active: bool,
    name: &str,
    live: f32,
) -> egui::Response {
    let response = widget(ui, glyph, "", active, live, None);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    response.on_hover_text(name)
}

pub(crate) fn microphone(
    ui: &mut Ui,
    text: &str,
    name: &str,
    input: Option<(f32, f32)>,
) -> egui::Response {
    let response = widget(
        ui,
        Glyph::Mic,
        if input.is_some() { "Stop" } else { text },
        input.is_some(),
        input.map_or(0., |(pulse, _)| pulse),
        Some((
            if text.is_empty() { 54. } else { 136. },
            input.map(|(_, level)| level),
        )),
    );
    if input.is_none() && text.is_empty() {
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    }
    response
}

fn widget(
    ui: &mut Ui,
    glyph: Glyph,
    text: &str,
    active: bool,
    live: f32,
    mic: Option<(f32, Option<f32>)>,
) -> egui::Response {
    let id = egui::IdSalt::new("semantic glyph");
    let atoms = egui::Atom::custom(id, vec2(16., 16.));
    let accent = key_accent(glyph, active);
    let label = egui::RichText::new(text).color(if active || glyph == Glyph::Play {
        accent
    } else {
        BONE
    });
    let layout = if text.is_empty() {
        Keycap::selectable(active, atoms).min_size(vec2(28., 25.))
    } else {
        Keycap::selectable(active || glyph == Glyph::Play, (atoms, label))
            .gap(4.)
            .min_size(vec2(0., 23.))
    };
    let layout = if let Some((width, level)) = mic {
        let layout = layout.min_size(vec2(width, 25.));
        if let Some(level) = level {
            layout.mic_level(level)
        } else {
            layout
        }
    } else {
        layout
    };
    let result = layout.small().accent(accent).atom_ui(ui);
    let response = result.response.clone();
    if let Some(rect) = result.rect(id) {
        let state = if active {
            GlyphState::Active
        } else if response.hovered() || response.has_focus() {
            GlyphState::Hover
        } else {
            GlyphState::Idle
        };
        paint_with_accent(ui.painter(), rect, glyph, state, live, 16., accent);
    }
    response
}

pub(crate) fn ear_key(ui: &mut Ui, size: egui::Vec2, phase: f32) -> egui::Response {
    let id = egui::IdSalt::new("listening ear");
    let atom = egui::Atom::custom(id, vec2(16., 16.));
    let out = Keycap::selectable(phase > 0., (atom, "Hoor het verschil"))
        .small()
        .min_size(size)
        .atom_ui(ui);
    if let Some(rect) = out.rect(id) {
        let state = if phase > 0. {
            GlyphState::Active
        } else if out.response.hovered() {
            GlyphState::Hover
        } else {
            GlyphState::Idle
        };
        paint_glyph(ui.painter(), rect, Glyph::Ear, state, phase);
    }
    out.response
        .on_hover_text("Tik om te vergelijken. Houd vast om langer te luisteren.")
}

pub(crate) fn library_star(ui: &mut Ui, selected: bool, name: &str) -> egui::Response {
    use crate::theme::GOLD;
    let id = egui::IdSalt::new("library star");
    let atom = egui::Atom::custom(id, vec2(12., 12.));
    let result = Keycap::selectable(selected, atom)
        .accent(GOLD)
        .small()
        .atom_ui(ui);
    if let Some(rect) = result.rect(id) {
        let mut mesh = egui::Mesh::default();
        let gold = if selected { GOLD } else { crate::theme::MUTED };
        let center = rect.center();
        mesh.colored_vertex(center, gold);
        for i in 0..10 {
            let angle = i as f32 * TAU / 10. - PI * 0.5;
            let radius = if i % 2 == 0 { 6.4 } else { 2.85 };
            mesh.colored_vertex(center + vec2(angle.cos(), angle.sin()) * radius, gold);
            mesh.add_triangle(0, i + 1, (i + 1) % 10 + 1);
        }
        ui.painter().add(Shape::mesh(mesh));
    }
    let response = result.response;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, name)
    });
    response.on_hover_text(name)
}

pub(crate) fn library_play(ui: &mut Ui, playing: bool, name: &str) -> egui::Response {
    let id = egui::IdSalt::new("library play");
    let atom = egui::Atom::custom(id, vec2(10., 12.));
    let result = Keycap::selectable(playing, atom)
        .led(crate::theme::NEON)
        .small()
        .atom_ui(ui);
    if let Some(rect) = result.rect(id) {
        let center = rect.center();
        let ink = if playing {
            crate::theme::NEON_BRIGHT
        } else {
            BONE
        };
        if playing {
            ui.painter()
                .rect_filled(Rect::from_center_size(center, vec2(7., 7.)), 1.1, ink);
        } else {
            ui.painter().add(Shape::convex_polygon(
                vec![
                    center + vec2(-3.5, -4.5),
                    center + vec2(4.5, 0.),
                    center + vec2(-3.5, 4.5),
                ],
                ink,
                Stroke::NONE,
            ));
        }
    }
    let label = if playing {
        format!("Stop {name}")
    } else {
        format!("Beluister {name}")
    };
    let response = result.response;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mic_capsule_is_pixel_snapped_and_pulses_in_ember() {
        for (dpi, state, ink) in [
            (1.0, GlyphState::Idle, ASH.lerp_to_gamma(NEON_BRIGHT, 0.18)),
            (
                1.5,
                GlyphState::Hover,
                BONE.lerp_to_gamma(NEON_BRIGHT, 0.45),
            ),
            (2.0, GlyphState::Active, EMBER),
        ] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(dpi);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(16., 16.), egui::Sense::hover());
                paint_glyph(ui.painter(), rect, Glyph::Mic, state, 0.75);
            });
            out.textures_delta.clear();
            let capsule = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Rect(rect) if rect.fill == ink => Some(rect.rect),
                    _ => None,
                })
                .expect("visible microphone capsule");
            for edge in [
                capsule.left(),
                capsule.right(),
                capsule.top(),
                capsule.bottom(),
            ] {
                let pixel = edge * out.pixels_per_point;
                assert!((pixel - pixel.round()).abs() < 1e-5);
            }
            assert_eq!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(rect) if rect.fill == EMBER.gamma_multiply(0.14 + 0.18 * 0.75))), matches!(state, GlyphState::Active));
            assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
        }
    }

    #[test]
    fn all_glyphs_paint_and_tessellate_in_headless_egui() {
        use Glyph::*;
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for glyph in [
                Play,
                Stop,
                Stilte,
                Kweek,
                Guide,
                Studio,
                E8,
                Bridge,
                Depth,
                DayNight,
                OrganismKeys,
                Ear,
                Mic,
                PaintingWalk,
                AgentNada,
                Info,
            ] {
                let _ = button(ui, glyph, "Luister", true, 0.43);
            }
        });
        out.textures_delta.clear();
        assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
    }
}
