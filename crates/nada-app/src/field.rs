//! The `Field` view: an extra cosmic 2D cross-warp interface alongside the traditional `Canvas`
//! timeline and `Mixer`.
//!
//! Tracks appear as living audio-reactive nodes in Structure↔Chaos × Ground↔Ether space.
//! Musicians can drag nodes to sculpt proximity gravity, draw explicit Sound-Warp (STFT timbre
//! transfer) and Cadence-Warp (groove/pause gravity) threads between any two tracks, enable
//! autonomous neural-attractor orbits, and watch the live 12-neuron Echo-State reservoir listen.

use super::*;
use eframe::egui::{
    Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, UiBuilder, pos2,
};
use nada_core::project::WarpLink;

const GRAVITY_RADIUS: f64 = 0.42;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SliderAct {
    None,
    Preview(f64),
    Commit(f64),
}

/// Live-drag slider helper that holds the in-flight drag value in egui temp storage, previews
/// audio smoothly while dragging, and guarantees a single undoable commit on mouse release
/// (or on direct click / keyboard / typed entry).
pub(crate) fn live_slider(
    ui: &mut Ui,
    id: Id,
    saved: f64,
    build: impl FnOnce(&mut f64) -> egui::Slider<'_>,
) -> SliderAct {
    let held = ui.data(|d| d.get_temp::<f64>(id));
    let mut val = held.unwrap_or(saved);
    let resp = ui.add(build(&mut val).clamping(egui::SliderClamping::Edits));
    if resp.dragged() {
        ui.data_mut(|d| d.insert_temp(id, val));
        if resp.changed() {
            SliderAct::Preview(val)
        } else {
            SliderAct::None
        }
    } else if resp.drag_stopped() {
        ui.data_mut(|d| d.remove_temp::<f64>(id));
        let final_val = if resp.changed() {
            val
        } else {
            held.unwrap_or(val)
        };
        if (final_val - saved).abs() > 1e-9 || resp.changed() {
            SliderAct::Commit(final_val)
        } else if held.is_some() {
            SliderAct::Preview(saved)
        } else {
            SliderAct::None
        }
    } else if resp.changed() {
        ui.data_mut(|d| d.remove_temp::<f64>(id));
        SliderAct::Commit(val)
    } else {
        if held.is_some() {
            ui.data_mut(|d| d.remove_temp::<f64>(id));
        }
        SliderAct::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warp_bars_frame(ctx: &egui::Context, events: Vec<egui::Event>) -> SliderAct {
        let mut act = SliderAct::None;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 200.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    ui.spacing_mut().slider_width = 100.0;
                    act = live_slider(ui, Id::unique("warp_bars"), 5.0, |v| {
                        egui::Slider::new(v, 4.0..=32.0).step_by(2.0)
                    });
                });
        });
        output.textures_delta.clear();
        act
    }

    #[test]
    fn link_pulse_needs_a_sounding_recipient_and_freezes_without_audio() {
        let mut pulse = LinkPulse::default();
        assert_eq!(pulse.sample(0., [0.2, 0.], true, false), None);
        assert_eq!(pulse.sample(0.1, [0., 0.1], true, false), None);
        assert_eq!(pulse.sample(0.2, [0.2, 0.1], true, false), Some(0.));
        let phase = pulse.sample(0.3, [0.15, 0.09], true, false);
        assert!(phase.is_some_and(|p| p > 0. && p < 1.));
        assert_eq!(pulse.sample(0.4, [0.; 2], true, false), phase);
        assert_eq!(pulse.sample(0.5, [0.; 2], false, false), phase);
        assert_eq!(pulse.sample(0.6, [0.01, 0.2], true, true), Some(1.));
    }

    #[test]
    fn live_slider_leaves_odd_warp_bars_untouched_on_passive_render() {
        assert_eq!(
            warp_bars_frame(&egui::Context::default(), vec![]),
            SliderAct::None
        );
    }

    #[test]
    fn live_slider_commits_the_release_position_after_a_fast_move() {
        let ctx = egui::Context::default();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let start = pos2(25.0, 9.0);
        let end = pos2(99.0, 9.0);
        warp_bars_frame(&ctx, vec![]);
        assert!(matches!(
            warp_bars_frame(&ctx, vec![egui::Event::PointerMoved(start), button(start, true)]),
            SliderAct::Preview(v) if v < 32.0
        ));
        assert_eq!(
            warp_bars_frame(
                &ctx,
                vec![egui::Event::PointerMoved(end), button(end, false)]
            ),
            SliderAct::Commit(32.0)
        );
    }

    #[test]
    fn releasing_gravity_at_its_start_restores_a_throttled_preview() {
        use crate::test_ui::{TestUi, text_rect};
        use egui::{Event, PointerButton, RawInput};

        let mut test = TestUi::new();
        let doc = test.open_empty_project();
        let render = |studio: &mut Studio, events| {
            let mut output = test.ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080., 620.))),
                    events,
                    ..Default::default()
                },
                |ui| studio.field_view(ui, &doc),
            );
            output.textures_delta.clear();
            output
        };
        let frame = render(&mut test.studio, vec![]);
        let start = text_rect(&frame, "Aantrekking").center();
        let moved = start + vec2(90., 0.);
        let button = |pressed| Event::PointerButton {
            pos: start,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(&mut test.studio, vec![Event::PointerMoved(start)]);
        render(&mut test.studio, vec![button(true)]);
        render(&mut test.studio, vec![Event::PointerMoved(moved)]);
        assert!(matches!(
            test.commands.try_recv().unwrap(),
            Command::Preview(_, project) if project.field_gravity == 0.5
        ));
        test.studio.preview_at = Some(Instant::now() + Duration::from_secs(5));
        render(&mut test.studio, vec![Event::PointerMoved(start)]);
        render(&mut test.studio, vec![button(false)]);
        assert!(matches!(
            test.commands.try_recv().unwrap(),
            Command::Restore
        ));
    }
}

/// Onsets come from the donor's unsmoothed RMS meter. Travel follows audible
/// transport beats while the receiving track is sounding, including during loops.
#[derive(Default)]
struct LinkPulse {
    from: String,
    to: String,
    last_beat: Option<f64>,
    levels: [f32; 2],
    phase: Option<f32>,
    reverse: bool,
}

impl LinkPulse {
    fn sample(&mut self, beat: f64, levels: [f32; 2], running: bool, both: bool) -> Option<f32> {
        if !running {
            self.last_beat = None;
            self.levels = [0.; 2];
            return self.phase.map(|p| if self.reverse { 1. - p } else { p });
        }
        let delta = self.last_beat.replace(beat).map_or(0., |prev| beat - prev);
        if !(0. ..=1.).contains(&delta) {
            self.phase = None;
            self.levels = [0.; 2];
        }
        let rises = [levels[0] - self.levels[0], levels[1] - self.levels[1]];
        self.levels = levels;
        let donor = usize::from(both && rises[1] > rises[0]);
        if levels[1 - donor] > 0.0003 && rises[donor] > 0.0015_f32.max(levels[donor] * 0.28) {
            self.reverse = donor == 1;
            self.phase = Some(0.);
        } else if let Some(phase) = self.phase
            && levels[usize::from(!self.reverse)] > 0.0003
        {
            let next = phase + 2. * delta.clamp(0., 1.) as f32;
            self.phase = (next <= 1.).then_some(next);
        }
        self.phase.map(|p| if self.reverse { 1. - p } else { p })
    }
}

#[derive(Default)]
pub struct FieldState {
    pulses: Vec<LinkPulse>,
    sounding_orbit: Option<(f64, f64, f64)>,
    pub link_mode: bool,
    pub selected_link: Option<usize>,
    pub drag_node: Option<String>,
    pub drag_link_from: Option<String>,
    pub mutate_salt: u64,
}

fn quad_bezier(a: Pos2, c: Pos2, b: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    pos2(
        u * u * a.x + 2.0 * u * t * c.x + t * t * b.x,
        u * u * a.y + 2.0 * u * t * c.y + t * t * b.y,
    )
}

fn control_point(a: Pos2, b: Pos2) -> Pos2 {
    let mid = pos2(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let lift = (len * 0.16).clamp(18.0, 72.0);
    pos2(mid.x - dy / len * lift, mid.y + dx / len * lift)
}

fn dist_to_bezier(pt: Pos2, a: Pos2, c: Pos2, b: Pos2) -> f32 {
    let mut best = f32::INFINITY;
    for s in 0..=16 {
        let q = quad_bezier(a, c, b, s as f32 / 16.0);
        best = best.min(pt.distance(q));
    }
    best
}

impl Studio {
    pub(crate) fn field_view(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        // Repaint at ~60 FPS only while audio is running or a node/warp thread is being dragged (zero idle CPU burn).
        if self.running || self.field.drag_link_from.is_some() || self.field.drag_node.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        let full = ui.available_rect_before_wrap();
        if full.width() < 260.0 || full.height() < 180.0 {
            return;
        }
        let top_h = 38.0;
        let bot_h = 46.0;
        let top_bar = Rect::from_min_max(full.min, pos2(full.right(), full.top() + top_h));
        let bot_bar = Rect::from_min_max(pos2(full.left(), full.bottom() - bot_h), full.max);
        let canvas = Rect::from_min_max(
            pos2(full.left(), top_bar.bottom()),
            pos2(full.right(), bot_bar.top()),
        );

        // --- Top HUD: Mode, Gravity, Orbit, and Live Neural Attractor telemetry ---
        ui.painter().rect_filled(top_bar, 0.0, PANEL);
        ui.painter()
            .hline(top_bar.x_range(), top_bar.bottom(), Stroke::new(1.0, LINE));
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("field_top_bar")
                .max_rect(top_bar.shrink2(vec2(14.0, 5.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let move_node = action(ui, "Verplaats", !self.field.link_mode);
                    self.note_hover(&move_node, "Verplaats", "Schuif sporen naar elkaar toe om ze dichter in elkaars klankveld te brengen.", None);
                    if move_node.clicked() {
                        self.field.link_mode = false;
                        self.field.drag_link_from = None;
                    }
                    let link = action(ui, "Verbind A → B", self.field.link_mode);
                    self.note_hover(&link, "Verbind sporen", "Laat één spoor de klankkleur of timing van een ander spoor beïnvloeden.", Some("Sleep van A naar B. Sleep met Shift om vanuit elke stand te verbinden."));
                    if link.clicked() {
                        self.field.link_mode = true;
                        self.field.drag_node = None;
                    }

                    ui.separator();

                    // Gravity drag-pill (project.field_gravity)
                    let gid = Id::unique("field_gravity_pill");
                    let held = ui.data(|d| d.get_temp::<(f64, f32, f64)>(gid));
                    let grav = held.map_or(doc.project.field_gravity, |(_, _, now)| now);
                    let gpct = (grav * 100.0).round() as u32;
                    let (gtext, gcol) = if gpct > 0 {
                        (format!("Aantrekking {gpct}%"), NEON_BRIGHT)
                    } else {
                        ("Aantrekking".into(), FAINT)
                    };
                    let gr = ui
                        .add(
                            Keycap::new(strong(gtext, 12.0).color(gcol))
                                .sense(Sense::click_and_drag()).selected(gpct > 0),
                        )
                        .on_hover_cursor(CursorIcon::ResizeHorizontal)
                        .on_hover_text(
                            "Laat nabije sporen elkaars klank en ritme beïnvloeden. Sleep voor de sterkte en dubbelklik om uit te schakelen.",
                        );
                    self.note_hover(&gr, "Aantrekking", "Bepaal hoe sterk nabije sporen elkaars klankkleur en beweging overnemen.", Some("Sleep voor sterkte. Dubbelklik om uit te zetten."));
                    let set_grav = |g: f64| {
                        let mut p = doc.project.clone();
                        if g != p.field_gravity {
                            p.field_gravity = (g.clamp(0.0, 1.0) * 100.0).round() / 100.0;
                        }
                        p
                    };
                    let gravity_at = |from: f64, origin: f32, x: f32| {
                        (from + f64::from(x - origin) / 180.0).clamp(0.0, 1.0)
                    };
                    if gr.double_clicked() && doc.project.field_gravity != 0.0 {
                        ui.data_mut(|d| d.remove::<(f64, f32, f64)>(gid));
                        self.edit(doc, set_grav(0.0));
                    } else if gr.clicked() && doc.project.field_gravity == 0.0 {
                        self.edit(doc, set_grav(0.65));
                    } else if gr.dragged()
                        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                        && let Some(ptr) = gr.interact_pointer_pos()
                    {
                        let from = held.map_or(doc.project.field_gravity, |(from, _, _)| from);
                        let now = gravity_at(from, origin.x, ptr.x);
                        ui.data_mut(|d| d.insert_temp(gid, (from, origin.x, now)));
                        if (now * 100.0).round() as u32 != gpct {
                            self.preview(doc, || set_grav(now));
                        }
                    } else if gr.drag_stopped() {
                        ui.data_mut(|d| d.remove::<(f64, f32, f64)>(gid));
                        let value = match (held, gr.interact_pointer_pos()) {
                            (Some((from, origin, _)), Some(ptr)) => gravity_at(from, origin, ptr.x),
                            _ => grav,
                        };
                        self.edit(doc, set_grav(value));
                    }

                    // Autonomous Orbit toggle across tracks
                    let any_orbit = doc.project.tracks.values().any(|t| t.field_orbit > 0.01);
                    if action(ui, if any_orbit { "Omloop aan" } else { "Omloop" }, any_orbit)
                        .on_hover_text("Laat sporen om elkaar bewegen. Dicht bij elkaar delen ze meer klank.")
                        .clicked()
                    {
                        let mut p = doc.project.clone();
                        let next_orb = if any_orbit { 0.0 } else { 0.55 };
                        for t in p.tracks.values_mut() {
                            t.field_orbit = next_orb;
                        }
                        if next_orb > 0.0 && p.field_gravity == 0.0 {
                            p.field_gravity = 0.60;
                        }
                        self.edit(doc, p);
                    }

                    // One-click Auto-Weave for instant musical cross-warp when no links exist yet
                    if doc.project.order.len() >= 2
                        && doc.project.links.is_empty()
                        && ui
                            .keycap(strong("Verweef", 11.5).color(BONE))
                            .on_hover_text(
                                "Verbind twee sporen en hoor hoe ze elkaars klank en ritme beïnvloeden terwijl ze om elkaar bewegen.",
                            )
                            .clicked()
                    {
                        let mut p = doc.project.clone();
                        let a = p.order[0].clone();
                        let b = p.order[1].clone();
                        p.links.push(WarpLink {
                            from: a.clone(),
                            to: b.clone(),
                            sound_warp: 0.62,
                            cadence_warp: 0.45,
                            bidirectional: true,
                        });
                        p.field_gravity = 0.55;
                        for t in p.tracks.values_mut() {
                            t.field_orbit = 0.42;
                        }
                        if p.warp == 0.0 {
                            p.warp = 0.60;
                        }
                        self.field.selected_link = Some(0);
                        self.edit(doc, p);
                        self.notice(format!(
                            "{} en {} bewegen om elkaar heen en delen klankkleur en ritme",
                            crate::display_nl::human_label(&a),
                            crate::display_nl::human_label(&b),
                        ));
                    }

                    // One-click reversible Parallel Universe mutation (preserves notes & tracks)
                    if !doc.project.order.is_empty()
                        && ui
                            .keycap(strong("Verander", 11.5).color(NEON_BRIGHT))
                            .on_hover_text(
                                "Maak een variant van je stuk. Klankkleur, slagwerk en verbindingen veranderen. Je kunt in één stap terug.",
                            )
                            .clicked()
                    {
                        self.field.mutate_salt = self
                            .field
                            .mutate_salt
                            .wrapping_add(0x9E37_79B9_7F4A_7C15)
                            ^ crate::vibes::fresh_salt();
                        let mut p = doc.project.clone();
                        let note = nada_core::songkits::mutate_project_parallel_universe(
                            &mut p,
                            self.field.mutate_salt,
                        );
                        self.edit(doc, p);
                        self.notice(note);
                    }

                    // Right side: Live 12-neuron Echo-State Attractor telemetry
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ft = self.position.field;
                        let mini_bar = |ui: &mut Ui, title: &str, val: f32, col: Color32| {
                            let v = val.clamp(0.0, 1.0);
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(46.0, 10.0), Sense::hover());
                            let p = ui.painter();
                            p.rect_filled(rect, 3.0, FIELD);
                            p.rect_filled(
                                Rect::from_min_size(rect.min, vec2(rect.width() * v, rect.height())),
                                3.0,
                                col,
                            );
                            p.rect_stroke(rect, 3.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
                            ui.label(RichText::new(format!("{title} {:.0}%", 100. * v)).size(10.5).color(MUTED));
                        };
                        mini_bar(ui, "Chaos", ft.chaos_pull, NEON_BRIGHT);
                        mini_bar(ui, "Herhaling", ft.predictability, NEON);
                        mini_bar(ui, "Beweging", ft.flux, NEON_BRIGHT);
                        if ft.pause_depth > 0.35 {
                            ui.label(
                                RichText::new("STILTE")
                                    .size(10.5)
                                    .strong()
                                    .color(BONE),
                            );
                        }
                        ui.label(
                            RichText::new("KLANKGEDRAG")
                                .size(10.0)
                                .color(FAINT),
                        )
                        .on_hover_text(
                            "Luistert naar veranderingen in de klank, herhaling en diepe stiltes.",
                        );
                    });
                });
            },
        );

        // --- Main Obsidian Cosmic Field Canvas ---
        let p = ui.painter_at(canvas);
        p.rect_filled(canvas, 0.0, OBSIDIAN);

        let pad = 42.0;
        let inner = canvas.shrink(pad);
        let to_screen = |x: f64, y: f64| -> Pos2 {
            pos2(
                inner.left() + x.clamp(0.0, 1.0) as f32 * inner.width(),
                inner.bottom() - y.clamp(0.0, 1.0) as f32 * inner.height(),
            )
        };
        let from_screen = |pt: Pos2| -> (f64, f64) {
            let x = f64::from(((pt.x - inner.left()) / inner.width().max(1.0)).clamp(0.04, 0.96));
            let y =
                f64::from(((inner.bottom() - pt.y) / inner.height().max(1.0)).clamp(0.04, 0.96));
            ((x * 1000.0).round() / 1000.0, (y * 1000.0).round() / 1000.0)
        };

        // Concentric subtle cosmos rings & crosshairs
        let center = inner.center();
        let max_r = inner.width().min(inner.height()) * 0.48;
        for frac in [0.33_f32, 0.66, 1.0] {
            p.circle_stroke(
                center,
                max_r * frac,
                Stroke::new(1.0, LINE.gamma_multiply(0.52)),
            );
        }
        p.hline(
            inner.x_range(),
            center.y,
            Stroke::new(1.0, LINE.gamma_multiply(0.64)),
        );
        p.vline(
            center.x,
            inner.y_range(),
            Stroke::new(1.0, LINE.gamma_multiply(0.64)),
        );
        // Quadrant axis labels
        let axis_font = FontId::proportional(10.5);
        p.text(
            pos2(canvas.left() + 14.0, center.y),
            Align2::LEFT_CENTER,
            "STRUCTUUR",
            axis_font.clone(),
            MUTED,
        );
        p.text(
            pos2(canvas.right() - 14.0, center.y),
            Align2::RIGHT_CENTER,
            "CHAOS",
            axis_font.clone(),
            NEON_BRIGHT,
        );
        p.text(
            pos2(center.x, canvas.top() + 14.0),
            Align2::CENTER_TOP,
            "LUCHT · STEM",
            axis_font.clone(),
            MUTED.gamma_multiply(0.72),
        );
        p.text(
            pos2(center.x, canvas.bottom() - 14.0),
            Align2::CENTER_BOTTOM,
            "BODEM · RITME",
            axis_font,
            MUTED.gamma_multiply(0.72),
        );

        // Compute live node positions for every track
        let ft = self.position.field;
        let beat = self.position.beat;
        if self.running
            && self
                .position
                .rms
                .first()
                .is_some_and(|r| r[0].max(r[1]) > 0.0003)
        {
            self.field.sounding_orbit = Some((beat, f64::from(ft.phase_x), f64::from(ft.phase_y)));
        }
        let (orbit_beat, orbit_x, orbit_y) =
            self.field.sounding_orbit.unwrap_or((self.cue, 0., 0.));
        let drag_ptr = ui.ctx().pointer_latest_pos();
        let nodes: Vec<(String, (f64, f64), Pos2, f32)> = doc
            .project
            .order
            .iter()
            .enumerate()
            .filter_map(|(i, name)| {
                let track = doc.project.tracks.get(name)?;
                let norm = if self.field.drag_node.as_deref() == Some(name.as_str())
                    && let Some(ptr) = drag_ptr
                {
                    from_screen(ptr)
                } else {
                    doc.project
                        .track_field_pos(i, track, orbit_beat, orbit_x, orbit_y)
                };
                let pos = to_screen(norm.0, norm.1);
                let peak = self
                    .position
                    .track_names
                    .iter()
                    .position(|n| n == name)
                    .and_then(|pi| self.position.tracks.get(pi))
                    .map_or(0.0_f32, |f| f[0].abs().max(f[1].abs()));
                Some((name.clone(), norm, pos, peak))
            })
            .collect();

        // Draw proximity gravity shimmer arcs when field_gravity > 0
        if doc.project.field_gravity > 0.0 {
            let g = doc.project.field_gravity;
            for i in 0..nodes.len() {
                for j in (i + 1)..nodes.len() {
                    let (ax, ay) = nodes[i].1;
                    let (bx, by) = nodes[j].1;
                    let dist = ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt();
                    if dist < GRAVITY_RADIUS {
                        let t = (1.0 - dist / GRAVITY_RADIUS).clamp(0.0, 1.0);
                        let strength = (0.5 - 0.5 * (std::f64::consts::PI * t).cos()) * g;
                        let alpha = (strength * 145.0).round() as u8;
                        let col = NEON_BRIGHT.gamma_multiply_u8(alpha);
                        p.line_segment(
                            [nodes[i].2, nodes[j].2],
                            Stroke::new(1.0 + (strength * 2.5) as f32, col),
                        );
                    }
                }
            }
        }

        // Draw explicit [[links]] as glowing curved Bezier warp threads with directional flow pulses
        self.field
            .pulses
            .resize_with(doc.project.links.len(), LinkPulse::default);
        let master_audible = self.position.master_audible(&doc.project);
        let mut link_geoms: Vec<(usize, Pos2, Pos2, Pos2)> = Vec::new();
        for (li, link) in doc.project.links.iter().enumerate() {
            let Some((_, _, a, _)) = nodes.iter().find(|n| n.0 == link.from) else {
                continue;
            };
            let Some((_, _, b, _)) = nodes.iter().find(|n| n.0 == link.to) else {
                continue;
            };
            let ctrl = control_point(*a, *b);
            link_geoms.push((li, *a, ctrl, *b));
            let s = link.sound_warp as f32;
            let c = link.cadence_warp as f32;
            let total = (s + c).max(0.01);
            let tint = NEON_BRIGHT.lerp_to_gamma(NEON, c / total);
            let selected = self.field.selected_link == Some(li);
            let width = if selected {
                3.4
            } else {
                1.5 + (s.max(c)) * 2.4
            };
            let stroke_col = if selected {
                NEON_BRIGHT
            } else {
                tint.gamma_multiply(0.84)
            };
            let mut prev = *a;
            for step in 1..=20 {
                let pt = quad_bezier(*a, ctrl, *b, step as f32 / 20.0);
                p.line_segment([prev, pt], Stroke::new(width, stroke_col));
                prev = pt;
            }
            let pulse = &mut self.field.pulses[li];
            if pulse.from != link.from || pulse.to != link.to {
                *pulse = LinkPulse {
                    from: link.from.clone(),
                    to: link.to.clone(),
                    ..Default::default()
                };
            }
            if !master_audible {
                pulse.sample(beat, [0.; 2], false, link.bidirectional);
            }
            if s.max(c) > 0.
                && master_audible
                && let Some(phase) = pulse.sample(
                    beat,
                    [
                        self.position.track_rms(&link.from),
                        self.position.track_rms(&link.to),
                    ],
                    self.running,
                    link.bidirectional,
                )
            {
                let bead = quad_bezier(*a, ctrl, *b, phase);
                p.circle_filled(bead, 6., GOLD.gamma_multiply(0.19));
                p.circle_filled(bead, 2.9, GOLD);
            }
            // The selected connection already has its two values in the inspector.
            if !selected {
                let apex = quad_bezier(*a, ctrl, *b, 0.5);
                let tag = format!(
                    "{}Kleur {}% · Ritme {}%",
                    if link.bidirectional { "↔ " } else { "" },
                    (s * 100.).round() as u32,
                    (c * 100.).round() as u32
                );
                let layout = p.layout_no_wrap(tag, FontId::proportional(10.), MUTED);
                let label = Align2::CENTER_BOTTOM.anchor_size(apex - vec2(0., 8.), layout.size());
                if nodes.iter().all(|n| label.distance_to_pos(n.2) > 36.) {
                    p.galley(label.min, layout, MUTED);
                }
            }
        }

        // Draw active drag-link preview line if drawing a thread
        let pointer_pos = ui.ctx().pointer_latest_pos();
        if let Some(from_name) = &self.field.drag_link_from
            && let Some((_, _, a, _)) = nodes.iter().find(|n| &n.0 == from_name)
            && let Some(ptr) = pointer_pos
        {
            let ctrl = control_point(*a, ptr);
            let mut prev = *a;
            for step in 1..=16 {
                let pt = quad_bezier(*a, ctrl, ptr, step as f32 / 16.0);
                p.line_segment([prev, pt], Stroke::new(2.2, NEON_BRIGHT));
                prev = pt;
            }
        }

        // Draw living track nodes & handle interactions
        let shift_down = ui.input(|i| i.modifiers.shift);
        let linking_active = self.field.link_mode || shift_down;
        let mut node_interacted = false;
        let mut pending_link: Option<(String, String, f64, f64)> = None;
        let mut pending_orbit: Option<(String, f64)> = None;
        let mut pending_reset: Option<String> = None;

        for (name, norm, pos, peak) in &nodes {
            let Some(track) = doc.project.tracks.get(name) else {
                continue;
            };
            let selected = self.track.as_ref() == Some(&Channel::Track(name.clone()));
            let name_label = display_nl::human_label(name);
            let name_width = p
                .layout_no_wrap(name_label.clone(), FontId::proportional(9.5), BONE)
                .size()
                .x;
            let radius = (name_width * 0.5 + 7.).clamp(28., 40.) + peak.clamp(0., 1.) * 6.;
            let base_col = NEON_BRIGHT.lerp_to_gamma(NEON, norm.0 as f32);

            // Orbit halo ring when autonomous orbit is enabled
            if track.field_orbit > 0.01 {
                p.circle_stroke(
                    *pos,
                    radius + 9.0,
                    Stroke::new(1.2, base_col.gamma_multiply(0.46)),
                );
            }
            let level = peak.clamp(0., 1.);
            p.circle_filled(
                *pos,
                radius + 5. + 14. * level,
                base_col.gamma_multiply(0.06 + 0.21 * level),
            );
            p.circle_filled(*pos + vec2(0., 3.), radius + 1., OBSIDIAN);
            p.circle_filled(*pos, radius, LINE);
            let metal = PANEL.lerp_to_gamma(base_col, 0.17);
            for layer in 0..10 {
                let t = layer as f32 / 10.;
                let offset = vec2(-0.15, -0.3) * radius * t;
                p.circle_filled(
                    *pos + offset,
                    (radius - 2.) * (1. - t * 0.80),
                    metal.lerp_to_gamma(RAISED.lerp_to_gamma(base_col, 0.36), t),
                );
            }
            p.circle_stroke(
                *pos,
                radius,
                Stroke::new(if selected { 1.8 } else { 1.1 }, base_col),
            );
            for (label, y, size, color) in [
                (name_label.as_str(), -5.0_f32, 9.5, BONE),
                (display_nl::instrument_badge(track), 8.0, 9.0, MUTED),
            ] {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    label.into(),
                    FontId::proportional(size),
                    color,
                );
                let inset_radius = radius - 3.5;
                let edge_y = y.abs() + size * 0.6;
                job.wrap.max_width = 2.0 * (inset_radius.powi(2) - edge_y.powi(2)).sqrt();
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let galley = p.layout_job(job);
                let center = pos2(pos.x, pos.y + y);
                p.galley(center - galley.size() * 0.5, galley, color);
            }

            let hit = Rect::from_center_size(*pos, vec2(radius * 2.4, radius * 2.4));
            let r = ui
                .interact(hit, Id::unique(("field_node", name)), Sense::click_and_drag())
                .on_hover_cursor(if linking_active {
                    CursorIcon::Crosshair
                } else {
                    CursorIcon::Grab
                })
                .on_hover_text(format!(
                    "{name} ({}) · Sleep om te verplaatsen · Shift+sleep om te verbinden · rechtsklik voor verbindingen en omloop",
                    display_nl::instrument_badge(track)
                ));

            if r.clicked() {
                node_interacted = true;
                self.field.selected_link = None;
                self.select(Channel::Track(name.clone()), None);
            }
            if r.drag_started() {
                node_interacted = true;
                self.select(Channel::Track(name.clone()), None);
                if linking_active {
                    self.field.drag_link_from = Some(name.clone());
                } else {
                    self.field.drag_node = Some(name.clone());
                }
            }
            if r.dragged() {
                node_interacted = true;
                if self.field.drag_node.as_deref() == Some(name.as_str())
                    && let Some(ptr) = r.interact_pointer_pos()
                {
                    let (nx, ny) = from_screen(ptr);
                    let mut p = doc.project.clone();
                    if let Some(t) = p.tracks.get_mut(name) {
                        t.field_x = Some(nx);
                        t.field_y = Some(ny);
                        // Moving horizontally in Field also guides the track's Structure ↔ Chaos base!
                        t.chaos = Some(nx);
                        if t.tide_follow.is_none() {
                            t.tide_follow = Some(0.45);
                        }
                    }
                    self.preview(doc, || p);
                }
            }
            if r.drag_stopped() {
                node_interacted = true;
                if self.field.drag_node.as_deref() == Some(name.as_str()) {
                    self.field.drag_node = None;
                    if let Some(ptr) = r.interact_pointer_pos() {
                        let (nx, ny) = from_screen(ptr);
                        let mut p = doc.project.clone();
                        if let Some(t) = p.tracks.get_mut(name) {
                            t.field_x = Some(nx);
                            t.field_y = Some(ny);
                            t.chaos = Some(nx);
                            if t.tide_follow.is_none() {
                                t.tide_follow = Some(0.45);
                            }
                        }
                        self.edit(doc, p);
                    }
                } else if let Some(from) = self.field.drag_link_from.take()
                    && let Some(ptr) = r.interact_pointer_pos()
                    && let Some((target, _, _, _)) = nodes
                        .iter()
                        .find(|n| n.0 != from && n.2.distance(ptr) <= 44.0)
                {
                    pending_link = Some((from, target.clone(), 0.60, 0.35));
                }
            }

            r.context_menu(|ui| {
                ui.label(label(format!("VERBIND {name}")));
                for (other, _, _, _) in &nodes {
                    if other == name {
                        continue;
                    }
                    if ui.keycap(format!("Vervorm klank met {other}")).clicked() {
                        pending_link = Some((name.clone(), other.clone(), 0.72, 0.15));
                        ui.close();
                    }
                    if ui
                        .keycap(format!("Volg ritme en stiltes van {other}"))
                        .clicked()
                    {
                        pending_link = Some((name.clone(), other.clone(), 0.20, 0.78));
                        ui.close();
                    }
                }
                ui.separator();
                ui.label(label("OMLOOP"));
                for (lbl, orb) in [
                    ("Omloop uit", 0.0),
                    ("Kleine omloop (35%)", 0.35),
                    ("Grote omloop (75%)", 0.75),
                ] {
                    if ui.keycap(lbl).clicked() {
                        pending_orbit = Some((name.clone(), orb));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.keycap("Zet terug op beginplek").clicked() {
                    pending_reset = Some(name.clone());
                    ui.close();
                }
            });
        }

        // Apply deferred context-menu / drag-link edits
        if let Some((from, to, sw, cw)) = pending_link {
            let mut p = doc.project.clone();
            if let Some(idx) = p.links.iter().position(|l| l.from == from && l.to == to) {
                p.links[idx].sound_warp = sw;
                p.links[idx].cadence_warp = cw;
                self.field.selected_link = Some(idx);
            } else {
                p.links.push(WarpLink {
                    from: from.clone(),
                    to: to.clone(),
                    sound_warp: sw,
                    cadence_warp: cw,
                    bidirectional: false,
                });
                self.field.selected_link = Some(p.links.len() - 1);
            }
            self.edit(doc, p);
            self.notice(format!("{from} kleurt het geluid en ritme van {to}"));
            return;
        }
        if let Some((name, orb)) = pending_orbit {
            let mut p = doc.project.clone();
            if let Some(t) = p.tracks.get_mut(&name) {
                t.field_orbit = orb;
            }
            self.edit(doc, p);
            return;
        }
        if let Some(name) = pending_reset {
            let mut p = doc.project.clone();
            if let Some(t) = p.tracks.get_mut(&name) {
                t.field_x = None;
                t.field_y = None;
                t.field_orbit = 0.0;
            }
            self.edit(doc, p);
            return;
        }

        // Click on background to select a warp thread (or clear selection)
        let bg = ui.interact(canvas, Id::unique("field_bg"), Sense::click());
        if !node_interacted
            && bg.clicked()
            && let Some(ptr) = bg.interact_pointer_pos()
        {
            let hit_link = link_geoms
                .iter()
                .filter_map(|&(li, a, c, b)| {
                    let d = dist_to_bezier(ptr, a, c, b);
                    (d < 16.0).then_some((li, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(li, _)| li);
            self.field.selected_link = hit_link;
        }

        // --- Bottom Contextual Inspector Strip ---
        ui.painter().rect_filled(bot_bar, 0.0, PANEL);
        ui.painter()
            .hline(bot_bar.x_range(), bot_bar.top(), Stroke::new(1.0, LINE));
        let narrow_bot = bot_bar.width() < 860.0;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("field_bot_bar")
                .max_rect(bot_bar.shrink2(vec2(14.0, 6.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = if narrow_bot { 7.0 } else { 12.0 };
                    if let Some(li) = self.field.selected_link
                        && let Some(link) = doc.project.links.get(li).cloned()
                    {
                        ui.label(
                            strong(
                                format!(
                                    "{} {} {}",
                                    crate::display_nl::human_label(&link.from),
                                    if link.bidirectional { "↔" } else { "→" },
                                    crate::display_nl::human_label(&link.to)
                                ),
                                12.5,
                            )
                            .color(BONE),
                        );
                        ui.label(
                            RichText::new("Deel klankkleur")
                                .size(11.5)
                                .color(BONE),
                        );
                        ui.spacing_mut().slider_width = if narrow_bot { 72.0 } else { 110.0 };
                        let sw_act = live_slider(
                            ui,
                            Id::unique(("field_link_sw", li)),
                            link.sound_warp,
                            |v| {
                                egui::Slider::new(v, 0.0..=1.0).custom_formatter(|x, _| {
                                    format!("{}%", (x * 100.0).round() as u32)
                                })
                            },
                        );
                        ui.label(
                            RichText::new("Deel ritme")
                                .size(11.5)
                                .color(NEON_BRIGHT),
                        );
                        let cw_act = live_slider(
                            ui,
                            Id::unique(("field_link_cw", li)),
                            link.cadence_warp,
                            |v| {
                                egui::Slider::new(v, 0.0..=1.0).custom_formatter(|x, _| {
                                    format!("{}%", (x * 100.0).round() as u32)
                                })
                            },
                        );
                        let apply_link = |val: f64, is_sw: bool| {
                            let mut p = doc.project.clone();
                            if let Some(l) = p.links.get_mut(li) {
                                let r = (val * 100.0).round() / 100.0;
                                if is_sw {
                                    l.sound_warp = r;
                                } else {
                                    l.cadence_warp = r;
                                }
                            }
                            p
                        };
                        match sw_act {
                            SliderAct::Preview(v) => self.preview(doc, || apply_link(v, true)),
                            SliderAct::Commit(v) => self.edit(doc, apply_link(v, true)),
                            SliderAct::None => {}
                        }
                        match cw_act {
                            SliderAct::Preview(v) => self.preview(doc, || apply_link(v, false)),
                            SliderAct::Commit(v) => self.edit(doc, apply_link(v, false)),
                            SliderAct::None => {}
                        }
                        if action(
                            ui,
                            "Beide richtingen",
                            link.bidirectional,
                        )
                        .on_hover_text("Laat beide sporen elkaars klankkleur en ritme beïnvloeden.")
                        .clicked()
                        {
                            let mut p = doc.project.clone();
                            if let Some(l) = p.links.get_mut(li) {
                                l.bidirectional = !l.bidirectional;
                            }
                            self.edit(doc, p);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .keycap(if narrow_bot { "Wis" } else { "Verwijder verbinding" })
                                .clicked()
                            {
                                let mut p = doc.project.clone();
                                if li < p.links.len() {
                                    p.links.remove(li);
                                    self.field.selected_link = None;
                                    self.edit(doc, p);
                                }
                            }
                        });
                    } else if let Some(Channel::Track(name)) = &self.track
                        && let Some(track) = doc.project.tracks.get(name)
                    {
                        let name = name.clone();
                        ui.label(strong(&name, 12.5).color(BONE));
                        ui.label(RichText::new("Omloop").size(11.5).color(NEON_BRIGHT));
                        ui.spacing_mut().slider_width = if narrow_bot { 76.0 } else { 100.0 };
                        let orb_act = live_slider(
                            ui,
                            Id::unique(("field_track_orbit", &name)),
                            track.field_orbit,
                            |v| {
                                egui::Slider::new(v, 0.0..=1.0).custom_formatter(|x, _| {
                                    format!("{}%", (x * 100.0).round() as u32)
                                })
                            },
                        );
                        let apply_orb = |val: f64| {
                            let mut p = doc.project.clone();
                            if let Some(t) = p.tracks.get_mut(&name) {
                                t.field_orbit = (val * 100.0).round() / 100.0;
                            }
                            p
                        };
                        match orb_act {
                            SliderAct::Preview(v) => self.preview(doc, || apply_orb(v)),
                            SliderAct::Commit(v) => self.edit(doc, apply_orb(v)),
                            SliderAct::None => {}
                        }
                        ui.keycap_menu("+ Verbind sporen →", |ui| {
                            for other in &doc.project.order {
                                if other == &name {
                                    continue;
                                }
                                if ui.keycap(format!("{name} → {other}")).clicked() {
                                    let mut p = doc.project.clone();
                                    if let Some(idx) = p
                                        .links
                                        .iter()
                                        .position(|l| l.from == name && l.to == *other)
                                    {
                                        p.links[idx].sound_warp = 0.60;
                                        p.links[idx].cadence_warp = 0.35;
                                        self.field.selected_link = Some(idx);
                                    } else {
                                        p.links.push(WarpLink {
                                            from: name.clone(),
                                            to: other.clone(),
                                            sound_warp: 0.60,
                                            cadence_warp: 0.35,
                                            bidirectional: false,
                                        });
                                        self.field.selected_link = Some(p.links.len() - 1);
                                    }
                                    self.edit(doc, p);
                                    ui.close();
                                }
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.keycap("Open in tijdlijn").clicked() {
                                self.view = View::Arrangement;
                            }
                        });
                    } else {
                        ui.label(small(
                            "Sleep sporen dichter naar elkaar toe. Kies Verbind A → B of sleep met Shift om hun klank of ritme aan elkaar te koppelen.",
                        ));
                    }
                });
            },
        );
    }
}
