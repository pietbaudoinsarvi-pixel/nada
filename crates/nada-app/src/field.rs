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
    UiBuilder, pos2,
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
    fn link_pulse_consumes_edges_that_ended_between_ui_frames() {
        let mut pulse = LinkPulse::default();
        let mut record = nada_core::live::LinkTransferRecord {
            routed: 1,
            ..Default::default()
        };
        assert_eq!(pulse.sample(0., 1, 0, Some(&record), true), None);
        record.rise_count = 2;
        assert_eq!(pulse.sample(1., 1, 0, Some(&record), true), Some(0.));
        assert!(
            pulse
                .sample(1.16, 1, 0, Some(&record), true)
                .is_some_and(|p| p > 0.49 && p < 0.51)
        );
        assert_eq!(pulse.sample(1.33, 1, 0, Some(&record), true), Some(0.));
        record.routed = 0;
        assert_eq!(pulse.sample(1.38, 1, 0, Some(&record), true), None);
    }

    #[test]
    fn wire_sockets_and_arc_length_knots_clear_an_intervening_cup() {
        let a = pos2(20., 50.);
        let b = pos2(280., 50.);
        let obstacles = [pos2(150., 70.), pos2(185., 70.), pos2(126., 28.)];
        let wire = Wire::route(
            a,
            b,
            &obstacles,
            Rect::from_min_max(pos2(0., 0.), pos2(300., 105.)),
        );
        assert!((wire.at(0.).distance(a) - CUP_RADIUS - 1.).abs() < 0.01);
        assert!((wire.at(1.).distance(b) - CUP_RADIUS - 1.).abs() < 0.01);
        for orb in obstacles {
            assert!(wire.distance(orb) >= CUP_RADIUS + 5.9);
        }
        let length: f32 = wire.points.windows(2).map(|p| p[0].distance(p[1])).sum();
        for t in [0.2, 0.4, 0.6, 0.8] {
            let i = wire.lengths.partition_point(|&d| d < t) - 1;
            let travelled = wire.lengths[i] * length + wire.points[i].distance(wire.at(t));
            assert!((travelled - t * length).abs() < 0.001);
        }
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

/// A slow paint loop consumes counted edges even after the underlying hop fell silent.
#[derive(Default)]
struct LinkPulse {
    count: Option<u16>,
    generation: u32,
    start: Option<f64>,
    pending: u16,
}
impl LinkPulse {
    fn sample(
        &mut self,
        now: f64,
        generation: u32,
        frame: u32,
        record: Option<&nada_core::live::LinkTransferRecord>,
        enabled: bool,
    ) -> Option<f32> {
        let rec = record?;
        let previous = self.count.replace(rec.rise_count);
        let fresh = match previous {
            Some(p) if self.generation == generation => rec.rise_count.wrapping_sub(p),
            Some(p) if p <= rec.rise_count => rec.rise_count - p,
            // On first observation, a pulse may already have crossed the Schmitt threshold
            // and subsided between repaints. Do not replay old history when opening the field.
            _ => u16::from(
                rec.rise_count != 0
                    && frame.wrapping_sub(rec.last_frame_lo) < nada_core::SAMPLE_RATE,
            ),
        };
        self.generation = generation;
        if !enabled || rec.routed == 0 {
            self.pending = 0;
            self.start = None;
            return None;
        }
        self.pending = self.pending.saturating_add(fresh);
        if self.start.is_some_and(|start| now - start >= 0.32) {
            self.start = None;
        }
        if self.start.is_none() && self.pending > 0 {
            self.pending -= 1;
            self.start = Some(now);
        }
        self.start
            .map(|start| ((now - start) / 0.32).clamp(0., 1.) as f32)
    }
}
#[derive(Default)]
struct ThreadPulses {
    from: String,
    to: String,
    directions: [LinkPulse; 2],
}
#[derive(Default)]
pub struct FieldState {
    pulses: Vec<ThreadPulses>,
    watch: Option<(String, String)>,
    whisper: usize,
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

const CUP_RADIUS: f32 = 14.;

fn segment_distance(pt: Pos2, a: Pos2, b: Pos2) -> f32 {
    let v = b - a;
    let t = ((pt - a).dot(v) / v.length_sq().max(1e-8)).clamp(0., 1.);
    pt.distance(a + v * t)
}

struct Wire {
    points: Vec<Pos2>,
    lengths: Vec<f32>,
    bounds: Rect,
}
impl Wire {
    fn route(a: Pos2, b: Pos2, obstacles: &[Pos2], canvas: Rect) -> Self {
        let chord = b - a;
        let normal = vec2(-chord.y, chord.x).normalized();
        let mid = a + chord * 0.5;
        let safe = |a, b| {
            obstacles
                .iter()
                .all(|&p| segment_distance(p, a, b) >= CUP_RADIUS + 6.)
        };
        let mut path = Vec::new();
        // Prefer a single, shallow drawn curve. Use the other side of a third cup if necessary.
        for lift in [1., -1., 1.7, -1.7, 2.7, -2.7, 4., -4.] {
            let ctrl = mid + normal * (chord.length() * 0.16).clamp(12., 64.) * lift;
            path.clear();
            path.extend((0..=48).map(|i| quad_bezier(a, ctrl, b, i as f32 / 48.)));
            if path.iter().all(|&pt| canvas.contains(pt))
                && path.windows(2).all(|w| safe(w[0], w[1]))
            {
                break;
            }
        }
        if !path.windows(2).all(|w| safe(w[0], w[1])) || !path.iter().all(|&pt| canvas.contains(pt))
        {
            // Visibility graph around the cups. Circumscribed shoulders leave room for the sheath
            // and its clearance even where a multi-cup detour changes direction.
            let mut candidates = vec![a, b];
            for &orb in obstacles {
                for k in 0..8 {
                    let t = k as f32 * std::f32::consts::TAU / 8.;
                    let pos = orb + vec2(t.cos(), t.sin()) * (CUP_RADIUS + 9.);
                    if canvas.contains(pos) && safe(pos, pos) {
                        candidates.push(pos);
                    }
                }
            }
            let mut cost = vec![f32::INFINITY; candidates.len()];
            let mut previous = vec![0; candidates.len()];
            let mut done = vec![false; candidates.len()];
            cost[0] = 0.;
            while let Some(i) = (0..cost.len())
                .filter(|&i| !done[i] && cost[i].is_finite())
                .min_by(|&i, &j| cost[i].total_cmp(&cost[j]))
            {
                if i == 1 {
                    break;
                }
                done[i] = true;
                for (j, &pt) in candidates.iter().enumerate() {
                    let next = cost[i] + pt.distance(candidates[i]);
                    if !done[j] && next < cost[j] && safe(candidates[i], pt) {
                        cost[j] = next;
                        previous[j] = i;
                    }
                }
            }
            if cost[1].is_finite() {
                path.clear();
                let mut i = 1;
                path.push(b);
                while i != 0 {
                    i = previous[i];
                    path.push(candidates[i]);
                }
                path.reverse();
            }
        }
        // Terminate on the physical sockets. Distances below refer to the visible cable.
        let left = path
            .iter()
            .position(|&pt| pt.distance(a) > CUP_RADIUS)
            .unwrap_or(1);
        let right = path
            .iter()
            .rposition(|&pt| pt.distance(b) > CUP_RADIUS)
            .unwrap_or(0);
        let mut points = vec![a + (path[left] - a).normalized() * (CUP_RADIUS + 1.)];
        if left <= right {
            points.extend_from_slice(&path[left..=right]);
        }
        points.push(b + (path[right] - b).normalized() * (CUP_RADIUS + 1.));
        let mut lengths = vec![0.];
        let mut total = 0.;
        for w in points.windows(2) {
            total += w[0].distance(w[1]);
            lengths.push(total);
        }
        for d in &mut lengths {
            *d /= total.max(1e-6);
        }
        let bounds = Rect::from_points(&points);
        Self {
            points,
            lengths,
            bounds,
        }
    }

    fn at(&self, t: f32) -> Pos2 {
        let i = self
            .lengths
            .partition_point(|&d| d < t)
            .clamp(1, self.points.len() - 1);
        let ratio = (t - self.lengths[i - 1]) / (self.lengths[i] - self.lengths[i - 1]).max(1e-8);
        self.points[i - 1].lerp(self.points[i], ratio.clamp(0., 1.))
    }

    /// Expose a narrow strip of substrate only where two actual cables cross.
    /// The lower cable's full selected sheath is included in its outer width.
    fn cut_crossings(&self, p: &egui::Painter, lower: &Wire, outer_width: f32, clearance: f32) {
        if !self.bounds.intersects(lower.bounds) {
            return;
        }
        let cross = |a: egui::Vec2, b: egui::Vec2| a.x * b.y - a.y * b.x;
        for lo in lower.points.windows(2) {
            let lb = Rect::from_two_pos(lo[0], lo[1]);
            let v = lo[1] - lo[0];
            for hi in self.points.windows(2) {
                if !lb.intersects(Rect::from_two_pos(hi[0], hi[1])) {
                    continue;
                }
                let w = hi[1] - hi[0];
                let denom = cross(v, w);
                if denom.abs() < 1e-5 {
                    continue;
                }
                let d = hi[0] - lo[0];
                let t = cross(d, w) / denom;
                let u = cross(d, v) / denom;
                if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&u) {
                    let center = lo[0] + v * t;
                    // At shallow crossings the required clearance grows along the lower cable.
                    let sin = denom.abs() / (v.length() * w.length()).max(1e-6);
                    let cut = v.normalized() * (clearance / sin.max(0.20));
                    p.line_segment(
                        [center - cut, center + cut],
                        Stroke::new(outer_width + 1.5, OBSIDIAN),
                    );
                }
            }
        }
    }

    fn distance(&self, pt: Pos2) -> f32 {
        self.points
            .windows(2)
            .map(|w| segment_distance(pt, w[0], w[1]))
            .fold(f32::INFINITY, f32::min)
    }
}

fn link_fader(
    ui: &mut Ui,
    id: Id,
    saved: f64,
    width: f32,
    title: &str,
    rhythm: bool,
) -> (SliderAct, egui::Response) {
    let held = ui.data(|d| d.get_temp::<f64>(id));
    let mut value = held.unwrap_or(saved) as f32;
    let response = theme::titanium_fader(ui, id, &mut value, width, title);
    let p = ui.painter();
    let rail = response.rect.shrink2(vec2(9., 9.));
    let x = egui::lerp(rail.x_range(), value);
    let stroke = Stroke::new(0.9, BONE.gamma_multiply(0.60));
    let point = |t: f32| {
        pos2(
            egui::lerp(rail.x_range(), t),
            rail.center().y
                + if rhythm {
                    0.
                } else {
                    1.6 * (t * std::f32::consts::TAU).sin()
                },
        )
    };
    for k in 0..24 {
        let a = point(k as f32 / 24.);
        let b = point((k + 1) as f32 / 24.);
        if b.x < x - 7. || a.x > x + 7. {
            p.line_segment([a, b], stroke);
        }
    }
    if rhythm {
        for t in [0.2, 0.4, 0.6, 0.8] {
            let pt = point(t);
            if (pt.x - x).abs() > 7. {
                p.circle_filled(pt, 1.35, stroke.color);
            }
        }
    }
    if response.dragged() || response.has_focus() {
        p.text(
            response.rect.center_top() - vec2(0., 1.),
            Align2::CENTER_BOTTOM,
            format!("{:.0}%", 100. * value),
            FontId::proportional(10.),
            BONE,
        );
    }
    let val = f64::from(value);
    let act = if response.drag_stopped() {
        ui.data_mut(|d| d.remove_temp::<f64>(id));
        let release = response
            .interact_pointer_pos()
            .filter(|_| !ui.input(|i| i.modifiers.shift))
            .map_or(val, |p| {
                f64::from(((p.x - rail.left()) / rail.width()).clamp(0., 1.))
            });
        SliderAct::Commit(release)
    } else if response.dragged() {
        ui.data_mut(|d| d.insert_temp(id, val));
        if response.changed() {
            SliderAct::Preview(val)
        } else {
            SliderAct::None
        }
    } else if response.changed() {
        SliderAct::Commit(val)
    } else {
        SliderAct::None
    };
    (act, response)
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
                if self.live_agent_draft.is_some() {
                    theme::read_only_controls(ui);
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let move_node = action(ui, "Verplaats", !self.field.link_mode);
                    crate::spotlight(ui,crate::SpotlightTarget::FieldMoveMode,move_node.rect);
                    self.note_hover(&move_node, "Verplaats", "Schuif sporen naar elkaar toe om ze dichter in elkaars klankveld te brengen.", None);
                    if move_node.clicked() {
                        self.field.link_mode = false;
                        self.field.drag_link_from = None;
                    }
                    let link = action(ui, "Verbind A → B", self.field.link_mode);
                    crate::spotlight(ui,crate::SpotlightTarget::FieldLink,link.rect);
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

                });
            },
        );

        // --- Main Obsidian Cosmic Field Canvas ---
        let bg = ui.interact(canvas, Id::unique("field_bg"), Sense::click());
        let p = ui.painter_at(canvas);
        p.rect_filled(canvas, 0.0, OBSIDIAN);

        let inner = canvas.shrink2(vec2(48., (canvas.height() * 0.20).clamp(20., 46.)));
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
        let max_r = (0.5 * canvas.height() - 19.)
            .min(inner.width() * 0.48)
            .max(4.);
        let ft = self.position.field;
        let warp = doc.project.warp as f32;
        let beat = self.position.beat;
        let buckle = |theta: f32| {
            ft.chaos_pull
                * (1. - ft.pause_depth)
                * (0.045 * (ft.phase_x * (2. * theta).cos() + ft.phase_y * (2. * theta).sin())
                    + 0.025 * ft.phase_x * ft.phase_y * (3. * theta).cos())
        };
        let polar = |angle: f32| vec2(angle.cos(), angle.sin());
        let hoop = |theta| {
            center
                + polar(theta)
                    * if warp > 0. {
                        max_r * (1. - 0.10 * ft.pause_depth) * (1. + buckle(theta))
                    } else {
                        max_r
                    }
        };
        let bronze = theme::BRONZE;
        let mut hoop_distance = f32::INFINITY;
        for i in 0..160 {
            let at = |i| hoop(std::f32::consts::TAU * i as f32 / 160.);
            let segment = [at(i), at(i + 1)];
            if let Some(ptr) = ui.ctx().pointer_hover_pos() {
                hoop_distance = hoop_distance.min(segment_distance(ptr, segment[0], segment[1]));
            }
            if warp > 0. || i % 4 < 2 {
                let col = if warp > 0. {
                    theme::polarity(ft.chaos_pull).gamma_multiply(0.76)
                } else {
                    Color32::from_rgba_unmultiplied(176, 120, 66, 97)
                };
                p.line_segment(
                    segment,
                    Stroke::new(if warp > 0. { 1. + 1.4 * ft.flux } else { 1. }, col),
                );
            }
        }
        if warp > 0. {
            let bar = doc.project.beats_per_bar();
            let beats = doc.project.time_signature[0].max(1);
            let step = beat.rem_euclid(bar);
            let theta =
                |s: f64| (std::f64::consts::TAU * s / bar - std::f64::consts::FRAC_PI_2) as f32;
            for k in 0..beats {
                let notch_beat = bar * f64::from(k) / f64::from(beats);
                let a = theta(notch_beat);
                p.line_segment(
                    [hoop(a) - polar(a) * 4.5, hoop(a) + polar(a) * 2.],
                    Stroke::new(1.6, bronze.gamma_multiply(0.15 + 0.75 * ft.predictability)),
                );
                if self.running && notch_beat <= step {
                    p.circle_filled(hoop(a) - polar(a) * 6.5, 1.4, GOLD.gamma_multiply(0.75));
                }
            }
            let a = theta(step);
            if self.running {
                p.line_segment(
                    [hoop(a) - polar(a) * 9., hoop(a) + polar(a) * 2.5],
                    Stroke::new(1.6, GOLD),
                );
            }
            if ft.pause_depth > 0.005 {
                p.circle_stroke(
                    center,
                    max_r * ft.pause_depth,
                    Stroke::new(1., GOLD.gamma_multiply(0.58 * ft.pause_depth)),
                );
            }
            if hoop_distance < 8.
                && let Some(ptr) = ui.ctx().pointer_hover_pos()
            {
                let resp = ui.interact(
                    Rect::from_center_size(ptr, vec2(4., 4.)),
                    Id::unique("field_hoop_lens"),
                    Sense::hover(),
                );
                self.note_lens_family(
                    &resp,
                    "Klankveld",
                    "De buitenring volgt de maat en buigt mee met de klank.",
                    "field",
                );
                if let Some(info) = self.hover_info.as_mut().filter(|h| h.title == "Klankveld") {
                    info.tip = Some(format!(
                        "Herhaling {:.0}% · Chaos {:.0}% · Stilte {:.0}% · Beweging {:.0}%",
                        100. * ft.predictability,
                        100. * ft.chaos_pull,
                        100. * ft.pause_depth,
                        100. * ft.flux
                    ));
                }
            }
            let scores = [ft.predictability + 0.22, ft.chaos_pull, ft.pause_depth];
            let mut voice = self.field.whisper;
            for (i, &score) in scores.iter().enumerate() {
                if score > scores[voice] + 0.12 {
                    voice = i;
                }
            }
            self.field.whisper = voice;
            p.text(
                pos2(center.x, canvas.bottom() - 2.),
                Align2::CENTER_BOTTOM,
                [
                    "Het patroon keert terug",
                    "Het ritme begint te zwerven",
                    "De kamer ademt mee",
                ][voice],
                FontId::proportional(11.),
                MUTED,
            );
        }
        for frac in [0.33_f32, 0.66] {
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
            pos2(inner.left(), canvas.top() + 9.0),
            Align2::CENTER_TOP,
            "LUCHT · STEM",
            axis_font.clone(),
            MUTED.gamma_multiply(0.72),
        );
        p.text(
            pos2(inner.left(), canvas.bottom() - 8.0),
            Align2::CENTER_BOTTOM,
            "BODEM · RITME",
            axis_font,
            MUTED.gamma_multiply(0.72),
        );

        // Compute live node positions for every track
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

        // A cable's control, selection and hit-test share one arc-length geometry.
        let visual = &self.visuals.latest;
        let records = &visual.links[..(visual.link_count as usize).min(visual.links.len())];
        let now = ui.input(|i| i.time);
        let mut arrivals = vec![0f32; nodes.len()];
        let order_matches = self.position.track_names.as_ref() == doc.project.order.as_slice();
        self.field
            .pulses
            .resize_with(doc.project.links.len(), ThreadPulses::default);
        let mut link_geoms: Vec<(usize, Wire)> = Vec::new();
        for (li, link) in doc.project.links.iter().enumerate() {
            let Some(ai) = nodes.iter().position(|n| n.0 == link.from) else {
                continue;
            };
            let Some(bi) = nodes.iter().position(|n| n.0 == link.to) else {
                continue;
            };
            let a = nodes[ai].2;
            let b = nodes[bi].2;
            if a.distance(b) < 2. * CUP_RADIUS + 3. {
                continue;
            }
            let obstacles: Vec<_> = nodes
                .iter()
                .enumerate()
                .filter(|(i, n)| {
                    *i != ai
                        && *i != bi
                        && n.2.distance(a) > CUP_RADIUS + 7.
                        && n.2.distance(b) > CUP_RADIUS + 7.
                })
                .map(|(_, n)| n.2)
                .collect();
            let wire = Wire::route(a, b, &obstacles, canvas.shrink(5.));
            let selected = self.field.selected_link == Some(li);
            let hovered = ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|p| wire.distance(p) < 8.);
            let s = link.sound_warp as f32;
            let c = link.cadence_warp as f32;
            let width = |t| {
                if s <= 0. {
                    1.
                } else {
                    (1.2 + 3. * s) * if link.bidirectional { 1. } else { 1. - 0.5 * t }
                }
            };
            let from_ink = theme::track_color(&link.from);
            let to_ink = theme::track_color(&link.to);
            let ink = |t| {
                if s <= 0. {
                    MUTED.gamma_multiply(0.65)
                } else {
                    from_ink.lerp_to_gamma(to_ink, t)
                }
            };
            for (prev, lower) in &link_geoms {
                let other = &doc.project.links[*prev];
                let lower_width = if other.sound_warp == 0. {
                    1.
                } else {
                    1.2 + 3. * other.sound_warp as f32
                };
                let sheath = if self.field.selected_link == Some(*prev) {
                    4.
                } else {
                    0.
                };
                wire.cut_crossings(
                    &p,
                    lower,
                    lower_width + sheath,
                    0.5 * width(0.) + if selected { 4. } else { 2. },
                );
            }
            for layer in 1..4 {
                if !selected && (1..=2).contains(&layer) {
                    continue;
                }
                for (i, w) in wire.points.windows(2).enumerate() {
                    let t = 0.5 * (wire.lengths[i] + wire.lengths[i + 1]);
                    let (extra, col) = match layer {
                        1 => (4., BONE.gamma_multiply(0.50)),
                        2 => (2., OBSIDIAN),
                        _ => (0., ink(t)),
                    };
                    p.line_segment([w[0], w[1]], Stroke::new(width(t) + extra, col));
                }
            }
            let pulses = &mut self.field.pulses[li];
            if pulses.from != link.from || pulses.to != link.to {
                *pulses = ThreadPulses {
                    from: link.from.clone(),
                    to: link.to.clone(),
                    ..Default::default()
                };
            }
            let mut beads = [None; 2];
            for (dir, (d, h)) in [(ai, bi), (bi, ai)].into_iter().enumerate() {
                if dir == 1 && !link.bidirectional {
                    continue;
                }
                let record = records.iter().find(|r| {
                    order_matches && r.donor_slot as usize == d && r.recv_slot as usize == h
                });
                if let Some(r) = record {
                    arrivals[h] = arrivals[h]
                        .max(f32::from(r.sound_transfer.max(r.cadence_transfer)) / 65535.);
                }
                let travel = pulses.directions[dir].sample(
                    now,
                    (visual.watch_generation >> 32) as u32,
                    visual.frame as u32,
                    record,
                    c > 0.,
                );
                if let Some(phase) = travel {
                    beads[dir] = Some(if dir == 0 { phase } else { 1. - phase });
                    // A counted cadence hit can have already ended on the audio thread.
                    // Give its bead a short receiver glint as it reaches the socket.
                    arrivals[h] = arrivals[h].max(0.06 * ((phase - 0.8) * 5.).clamp(0., 1.));
                }
            }
            for t in [0.2, 0.4, 0.6, 0.8] {
                let knot = wire.at(t);
                let lit = beads.iter().flatten().any(|&v| (t - v).abs() < 0.055);
                p.circle_filled(knot, 1.65 + 1.6 * c, OBSIDIAN);
                p.circle_filled(knot, 1. + 1.6 * c, if lit { GOLD } else { bronze });
                p.circle_filled(knot - vec2(0.4, 0.6), 0.55, BONE.gamma_multiply(0.7));
            }
            for t in beads.into_iter().flatten() {
                let bead = wire.at(t);
                p.circle_filled(bead, 5.5, GOLD.gamma_multiply(0.22));
                p.circle_filled(bead, 2.5, GOLD);
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
            for t in [0., 1.] {
                let socket = wire.at(t);
                p.circle_filled(socket, 3.8, OBSIDIAN);
                p.circle_stroke(socket, 2.75, Stroke::new(1.3, ink(t)));
            }
            if hovered || selected {
                let tag = format!("Kleur {:.0}% · Ritme {:.0}%", 100. * s, 100. * c);
                let galley = p.layout_no_wrap(tag, FontId::proportional(10.5), BONE);
                let at = |t, lift| {
                    Align2::CENTER_BOTTOM.anchor_size(wire.at(t) - vec2(0., lift), galley.size())
                };
                let mut label = at(0.5, 17.);
                'place: for t in [0.5, 0.34, 0.66, 0.24, 0.76] {
                    for lift in [8., 14., 20., 28., 36.] {
                        let candidate = at(t, lift);
                        let clear = candidate.expand(5.);
                        if canvas.contains_rect(clear)
                            && nodes
                                .iter()
                                .all(|n| clear.distance_to_pos(n.2) > CUP_RADIUS)
                            && wire
                                .points
                                .windows(2)
                                .all(|w| !clear.intersects(Rect::from_two_pos(w[0], w[1])))
                        {
                            label = candidate;
                            break 'place;
                        }
                    }
                }
                p.rect_filled(label.expand2(vec2(4., 1.)), 3., OBSIDIAN);
                p.galley(label.min, galley, BONE);
            }
            link_geoms.push((li, wire));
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

        for (i, (name, _, pos, peak)) in nodes.iter().enumerate() {
            let Some(track) = doc.project.tracks.get(name) else {
                continue;
            };
            let selected = matches!(&self.track,Some(Channel::Track(n)) if n==name);
            let name_label = display_nl::human_label(name);
            let radius = CUP_RADIUS;
            let base_col = theme::track_color(name);
            if track.field_orbit > 0.01 {
                p.circle_stroke(
                    *pos,
                    radius + 5.5,
                    Stroke::new(0.9, base_col.gamma_multiply(0.42)),
                );
            }
            let level = peak.clamp(0., 1.);
            let cup =
                |angle: f32, r: f32| *pos + polar(angle) * r * (1. + 0.58 * warp * buckle(angle));
            let arc = |lo: f32, hi: f32, r: f32, stroke: Stroke| {
                let mut prev = cup(lo, r);
                for k in 1..=32 {
                    let next = cup(egui::lerp(lo..=hi, k as f32 / 32.), r);
                    p.line_segment([prev, next], stroke);
                    prev = next;
                }
            };
            p.circle_filled(
                *pos + vec2(1., 2.),
                radius + 1.,
                Color32::from_black_alpha(90),
            );
            p.circle_filled(*pos, radius, Color32::from_rgb(63, 45, 33));
            arc(
                0.,
                std::f32::consts::TAU,
                radius,
                Stroke::new(1.15, bronze.gamma_multiply(0.80)),
            );
            p.circle_filled(*pos, radius - 2., OBSIDIAN);
            for k in 0..8 {
                let f = k as f32 / 8.;
                p.circle_filled(
                    *pos + vec2(-0.30, -0.36) * radius * f,
                    (radius - 3.) * (1. - 0.80 * f),
                    OBSIDIAN.lerp_to_gamma(base_col, 0.09 + 0.27 * f),
                );
            }
            arc(
                3.43,
                4.52,
                radius - 0.8,
                Stroke::new(1.5, BONE.gamma_multiply(0.74)),
            );
            let arrival = (arrivals[i] * 12.).sqrt().min(1.);
            if arrival > 0. {
                arc(
                    0.,
                    std::f32::consts::TAU,
                    radius + 1.3,
                    Stroke::new(1. + arrival, GOLD.gamma_multiply(arrival)),
                );
            }
            if level > 0. {
                let span = level.sqrt() * 1.35;
                arc(
                    1.57 - span,
                    1.57 + span,
                    radius - 2.,
                    Stroke::new(2., GOLD.gamma_multiply(0.4 + 0.6 * level)),
                );
            }
            if selected {
                for start in [-0.60, 2.54] {
                    arc(
                        start,
                        start + 0.86,
                        radius + 2.6,
                        Stroke::new(2., NEON_BRIGHT),
                    );
                }
            }
            let light = self
                .control_lights()
                .level(|| crate::live_glow::GlowTarget::Field(name.clone()));
            theme::changed_ring(&p, *pos, radius + 2.6, light);
            let hit = Rect::from_center_size(*pos, vec2(radius * 2.4, radius * 2.4));
            let target = if self.field.link_mode
                && self.field.drag_link_from.as_deref() == Some("vloeibare_snaar")
            {
                "tegenkoor"
            } else {
                "vloeibare_snaar"
            };
            if name == target {
                crate::spotlight(ui, crate::SpotlightTarget::FieldNode, hit);
            }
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

            let label_pos = *pos + vec2(0., radius + 5.);
            let highlight = selected || r.has_focus() || r.hovered();
            let ink = if highlight { BONE } else { MUTED };
            let galley = p.layout_no_wrap(
                name_label,
                FontId::proportional(if highlight { 12. } else { 10.5 }),
                ink,
            );
            let name_rect = Align2::CENTER_TOP.anchor_size(label_pos, galley.size());
            let left = name_rect.left().clamp(
                canvas.left() + 2.,
                (canvas.right() - name_rect.width() - 2.).max(canvas.left() + 2.),
            );
            let top = name_rect.top().min(canvas.bottom() - name_rect.height());
            let name_rect = Rect::from_min_size(pos2(left, top), name_rect.size());
            p.rect_filled(name_rect.expand2(vec2(3., 1.)), 2., OBSIDIAN);
            p.galley(name_rect.min, galley, ink);
            if r.clicked() {
                node_interacted = true;
                self.field.selected_link = None;
                self.select(Channel::Track(name.clone()), None);
            }
            if r.drag_started() && self.live_agent_draft.is_none() {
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
        if !node_interacted
            && bg.clicked()
            && let Some(ptr) = bg.interact_pointer_pos()
        {
            let hit_link = link_geoms
                .iter()
                .filter_map(|(li, wire)| {
                    let d = wire.distance(ptr);
                    (d < 12.0).then_some((*li, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(li, _)| li);
            self.field.selected_link = hit_link;
        }

        let watch = self
            .field
            .selected_link
            .and_then(|i| doc.project.links.get(i))
            .map(|l| (&l.from, &l.to));
        if self.field.watch.as_ref().map(|(a, b)| (a, b)) != watch {
            let watch = watch.map(|(a, b)| (a.clone(), b.clone()));
            self.audio(AudioCommand::WatchFieldLink(watch.clone()));
            self.field.watch = watch;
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
                if self.live_agent_draft.is_some() {
                    theme::read_only_controls(ui);
                }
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
                        let width = if narrow_bot { 72. } else { 106. };
                        ui.label(RichText::new("Deel klankkleur").size(11.5).color(BONE));
                        let (sound_action, sound_response) = link_fader(
                            ui, Id::unique(("field_link_sw", li)), link.sound_warp,
                            width, "Deel klankkleur", false,
                        );
                        self.note_lens_family(
                            &sound_response, "Deel klankkleur", "Het ene spoor kleurt het andere.", "field",
                        );
                        ui.label(RichText::new("Deel ritme").size(11.5).color(BONE));
                        let (cadence_action, cadence_response) = link_fader(
                            ui, Id::unique(("field_link_cw", li)), link.cadence_warp,
                            width, "Deel ritme", true,
                        );
                        self.note_lens_family(
                            &cadence_response, "Deel ritme", "Het ene spoor tikt het andere aan.", "field",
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
                        match sound_action {
                            SliderAct::Preview(v) => self.preview(doc, || apply_link(v, true)),
                            SliderAct::Commit(v) => self.edit(doc, apply_link(v, true)),
                            SliderAct::None => {}
                        }
                        match cadence_action {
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
