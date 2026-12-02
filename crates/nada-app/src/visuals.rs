use crate::{
    Studio,
    audio::AudioCommand,
    glyphs::{self, ASH, BONE, EMBER, Glyph, SAFFRON},
};
use eframe::egui::{self, Color32, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};
use nada_core::{
    SAMPLE_RATE, depth_light_db,
    live::{AUDIBLE_BRIDGE, AUDIBLE_E8, VISUAL_HOP, VisualTelemetry},
};
use std::time::{Duration, Instant};

const OBSIDIAN: Color32 = Color32::from_rgb(0x16, 0x14, 0x13);
const POINTS: usize = 48;
const SECONDS: f32 = 4.0;
const FADE: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Default)]
struct Bin {
    time: f32,
    rms_sq: f32,
    count: u32,
}

struct Seal {
    release: u64,
    observed: Instant,
    sampled_to: u64,
    bins: [Bin; POINTS],
}

impl Seal {
    fn new(release: u64) -> Self {
        Self {
            release,
            observed: Instant::now(),
            sampled_to: release,
            bins: [Bin::default(); POINTS],
        }
    }

    fn collect(&mut self, snapshot: &VisualTelemetry) {
        let end = self.release + (SECONDS * SAMPLE_RATE as f32) as u64;
        for (i, rms) in snapshot.rms_history.into_iter().enumerate() {
            let frame = snapshot
                .frame
                .saturating_sub(((63 - i) * VISUAL_HOP) as u64);
            if frame <= self.sampled_to || frame > end {
                continue;
            }
            let time = (frame - self.release) as f32 / SAMPLE_RATE as f32;
            let j = (log_time(time) * (POINTS as f32 - 1.0)).round() as usize;
            let bin = &mut self.bins[j];
            bin.time += time;
            bin.rms_sq += rms * rms;
            bin.count += 1;
        }
        self.sampled_to = snapshot.frame;
    }
}

fn log_time(seconds: f32) -> f32 {
    // One smooth decade per order of magnitude above a 5 ms reference.
    (seconds * 200.0).ln_1p() / (SECONDS * 200.0).ln_1p()
}

fn knee(samples: &[(f64, f64)]) -> Option<usize> {
    if samples.len() < 8 {
        return None;
    }
    let n = samples.len() as f64;
    let (sum_x, sum_y) = samples
        .iter()
        .fold((0.0, 0.0), |(sx, sy), (x, y)| (sx + x, sy + y));
    let (mean_x, mean_y) = (sum_x / n, sum_y / n);
    let variance: f64 = samples.iter().map(|(x, _)| (x - mean_x).powi(2)).sum();
    if variance <= f64::EPSILON {
        return None;
    }
    let slope = samples
        .iter()
        .map(|(x, y)| (x - mean_x) * (y - mean_y))
        .sum::<f64>()
        / variance;
    let mut best = samples
        .iter()
        .map(|(x, y)| (y - mean_y - slope * (x - mean_x)).powi(2))
        .sum::<f64>()
        * 0.5;
    if best < 1e-8 {
        return None;
    }
    let mut index = None;
    for i in 4..=samples.len() - 4 {
        let k = samples[i].0;
        let mut arms = [[0.0; 3]; 2];
        for (j, &(x, y)) in samples.iter().enumerate() {
            let t = x - k;
            let [sx, sxx, sxy] = &mut arms[usize::from(j >= i)];
            *sx += t;
            *sxx += t * t;
            *sxy += t * y;
        }
        let [[l, ll, ly], [r, rr, ry]] = arms;
        if ll <= f64::EPSILON || rr <= f64::EPSILON {
            continue;
        }
        let center = (sum_y - l * ly / ll - r * ry / rr) / (n - l * l / ll - r * r / rr);
        let fast = (ly - center * l) / ll;
        let slow = (ry - center * r) / rr;
        if !(fast < slow && slow < 0.0) {
            continue;
        }
        let error: f64 = samples
            .iter()
            .map(|&(x, y)| {
                let t = x - k;
                let m = if t < 0.0 { fast } else { slow };
                (y - center - m * t).powi(2)
            })
            .sum();
        if error < best {
            best = error;
            index = Some(i);
        }
    }
    index
}

#[derive(Default)]
pub(crate) struct Visuals {
    pub open: bool,
    pub listening: bool,
    pub(crate) latest: VisualTelemetry,
    pub(crate) expected_probe: u64,
    pub(crate) bridges: Vec<(String, u64)>,
    probe_request: u64,
    seals: Vec<Seal>,
}

impl Visuals {
    /// Probes must be acknowledged independently of the snapshot they authenticate.
    pub(crate) fn new_probe_request(&mut self) -> u64 {
        self.probe_request = self.probe_request.wrapping_add(1);
        self.expected_probe = 0;
        self.bridges.clear();
        self.latest.bridge_tag = 0;
        self.latest.probe = Default::default();
        self.probe_request
    }

    pub(crate) fn probe_armed(&mut self, request: u64, tag: u64, bridges: Vec<(String, u64)>) {
        if request == self.probe_request {
            self.expected_probe = tag;
            self.bridges = bridges;
            self.latest.bridge_tag = 0;
            self.latest.probe = Default::default();
        }
    }

    pub(crate) fn ingest(&mut self, mut latest: VisualTelemetry) {
        if latest.probe.tag != self.expected_probe {
            latest.probe = Default::default();
        }
        if !self.listening {
            self.latest = latest;
            return;
        }
        if latest.frame < self.latest.frame
            || latest.watch_generation != self.latest.watch_generation
        {
            self.seals.clear();
        }
        let release = latest.release_frame;
        if release != u64::MAX && release <= latest.frame {
            if self.seals.last().is_none_or(|seal| seal.release != release) {
                if self.seals.len() == 6 {
                    self.seals.remove(0);
                }
                self.seals.push(Seal::new(release));
            }
            if let Some(seal) = self.seals.last_mut() {
                seal.collect(&latest);
            }
        }
        self.latest = latest;
    }

    fn paint(&mut self, p: &Painter, cells: [Rect; 3]) -> bool {
        self.seals.retain(|seal| seal.observed.elapsed() < FADE);
        seal(p, cells[0], &self.seals);
        knot(p, cells[1], &self.latest);
        horizon(p, cells[2], &self.latest);
        self.seals
            .iter()
            .any(|seal| seal.observed.elapsed().as_secs_f32() >= SECONDS)
    }
}

fn seal(p: &Painter, rect: Rect, seals: &[Seal]) {
    let point = |x: f64, db: f64| {
        pos2(
            rect.left() + rect.width() * log_time(x as f32),
            rect.bottom() - rect.height() * ((db as f32 + 60.0) / 60.0).clamp(0.0, 1.0),
        )
    };
    p.hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, ASH.gamma_multiply(0.30)),
    );
    for (i, seal) in seals.iter().enumerate() {
        let age = seal.observed.elapsed().as_secs_f32();
        let opacity = (1.0 - ((age - SECONDS) / SECONDS).clamp(0.0, 1.0))
            * if i + 1 == seals.len() { 1.0 } else { 0.48 };
        let color = if i + 1 == seals.len() { BONE } else { ASH };
        let mut points = [(0.0, 0.0); POINTS];
        let mut len = 0;
        for b in seal.bins.iter().filter(|b| b.count != 0) {
            let n = b.count as f32;
            let db = 10.0 * f64::from((b.rms_sq / n).max(1e-12)).log10();
            if db < -60.0 {
                if len > 0 {
                    break;
                }
                continue;
            }
            points[len] = (f64::from(b.time / n), db.min(0.0));
            len += 1;
        }
        let points = &points[..len];
        for w in points.windows(2) {
            let [(x, y), (next, end)] = [w[0], w[1]];
            let width = 0.5 + 2.0 * ((y + 60.0) / 60.0) as f32;
            p.line_segment(
                [point(x, y), point(next, end)],
                Stroke::new(width, color.gamma_multiply(opacity)),
            );
        }
        if i + 1 == seals.len()
            && let Some(at) = knee(points)
        {
            let (x, y) = points[at];
            p.circle_filled(point(x, y), 2.0, SAFFRON.gamma_multiply(opacity));
        }
    }
}

fn knot(p: &Painter, rect: Rect, data: &VisualTelemetry) {
    let center = rect.center();
    let radius = rect.height().min(rect.width()) * 0.43;
    let polar = |theta: f32, scale: f32| center + radius * scale * vec2(theta.sin(), -theta.cos());
    p.circle_stroke(center, radius, Stroke::new(1.0, ASH.gamma_multiply(0.18)));
    if data.flags & AUDIBLE_E8 != 0 {
        // The first eight oscillators make the same reference used by the DSP.
        let (s, c) = data.theta[..8].iter().fold((0.0, 0.0), |(s, c), &angle| {
            let (sin, cos) = angle.sin_cos();
            (s + sin / 8.0, c + cos / 8.0)
        });
        let r = s.hypot(c);
        let psi = s.atan2(c);
        let reference = if r >= 0.25 { psi } else { 0.0 };
        for (i, (&theta, &energy)) in data.theta.iter().zip(&data.slow).enumerate() {
            let relative = theta - reference;
            let (ring, ink) = if i < 8 { (0.55, BONE) } else { (1.0, ASH) };
            let size = 1.2 + 1.0 * (energy * 4.0).clamp(0.0, 1.0);
            p.circle_filled(polar(relative, ring), size, ink);
        }
        p.line_segment([center, polar(psi - reference, r)], Stroke::new(1.0, BONE));
    } else {
        let mut aggregate = [0.0, 0.0];
        let mut total = 0.0;
        for [energy, phase, coherence] in data.master {
            if energy < 1e-4 {
                continue;
            }
            let (sin, cos) = phase.sin_cos();
            aggregate[0] += energy * coherence * sin;
            aggregate[1] += energy * coherence * cos;
            total += energy;
            let ring = 1.0 - 0.45 * coherence;
            let ink = if coherence >= 0.75 { BONE } else { ASH };
            p.circle_filled(polar(phase, ring), 1.0 + (energy * 8.0).min(1.2), ink);
        }
        if total > 0.0 {
            let [s, c] = aggregate;
            p.line_segment(
                [center, polar(s.atan2(c), s.hypot(c) / total)],
                Stroke::new(1.0, BONE),
            );
        }
    }
}

fn horizon(p: &Painter, rect: Rect, data: &VisualTelemetry) {
    let [light, depth] = data.light_depth;
    let db = depth_light_db(f64::from(depth), f64::from(light));
    let y = rect.top() + rect.height() * (0.30 + (-db as f32 / 18.0).clamp(0.0, 1.0) * 0.43);
    p.hline(
        rect.x_range(),
        y,
        Stroke::new(1.0, BONE.gamma_multiply(0.55)),
    );
    let above = |i: usize, n: usize, level: f32, color| {
        let x = rect.left() + rect.width() * (i as f32 + 0.5) / n as f32;
        let x = p.round_to_pixel_center(x);
        p.vline(
            x,
            (y - (y - rect.top()) * level.clamp(0.0, 1.0))..=y,
            Stroke::new(1.0, color),
        );
    };
    if data.flags & AUDIBLE_E8 != 0 {
        for (i, v) in data.v.into_iter().enumerate() {
            above(
                i,
                32,
                8.0 * v * data.slow[i / 2],
                if v > 0.9 { EMBER } else { BONE },
            );
        }
    } else {
        for (i, [energy, _, _]) in data.master.into_iter().enumerate() {
            above(i, 16, 4.0 * energy, ASH);
        }
    }
    if data.flags & AUDIBLE_BRIDGE != 0 {
        for (i, energy) in data.body_energy.into_iter().enumerate() {
            let x = rect.center().x + (2.0 * i as f32 - 1.0) * rect.width() * 0.15;
            let x = p.round_to_pixel_center(x);
            let h = (rect.bottom() - y) * energy.sqrt().min(1.0);
            p.vline(x, y..=y + h, Stroke::new(1.0, ASH));
        }
    }
}

impl Studio {
    pub(crate) fn glyph_motion(&self, glyph: Glyph) -> f32 {
        let i = match glyph {
            Glyph::E8 => 0,
            Glyph::Bridge => 1,
            Glyph::OrganismKeys => 2,
            _ => return 0.0,
        };
        f32::from(self.position.glyph_motion[i]) / 32.0
    }

    pub(crate) fn visuals_toggle(&mut self, ui: &mut Ui) {
        let toggle = glyphs::button(ui, Glyph::Depth, "Klankbeeld", self.visuals.open, 0.0);
        self.note_hover(
            &toggle,
            "Klankbeeld",
            "Zie hoe lang een noot naklinkt, hoe klanken samengaan en hoe de mix in de ruimte ligt.",
            None,
        );
        if toggle.clicked() {
            self.visuals.open = !self.visuals.open;
        }
    }

    pub(crate) fn visuals_listen(&mut self, listening: bool) {
        if self.visuals.listening != listening {
            self.visuals.listening = listening;
            if !listening {
                self.visuals.seals.clear();
            }
            self.audio(AudioCommand::Visuals(listening));
        }
    }

    pub(crate) fn visuals_drawer(&mut self, ui: &mut Ui) {
        self.visuals_listen(self.visuals.open);
        if !self.visuals.open {
            return;
        }
        egui::Panel::top("klankbeeld")
            .exact_size(117.0)
            .frame(egui::Frame::new().fill(OBSIDIAN).inner_margin(egui::Margin::symmetric(12, 4)))
            .show(ui, |ui| {
                let mut cells = [Rect::NOTHING; 3];
                ui.columns(3, |columns| {
                    for (i, (name, takeaway, body, tip)) in [
                        ("Naklank", "Hoor hoe lang je noot blijft klinken.", "Volg je noot vier seconden na het loslaten. De punt laat zien waar de snelle afname overgaat in een lange uitklank.", "Laat een noot met Houten kam los en luister naar de staart."),
                        ("Samenhang", "Hoor hoe je klanken samen bewegen.", "De naald laat zien hoe sterk de boventonen samen bewegen. Bij andere klanken zie je hoe links en rechts zich tot elkaar verhouden.", "Kies een spoor met Sterrenkaart en speel een akkoord."),
                        ("Diepte & ruimte", "Hoor wat dichtbij en ver weg klinkt.", "Boven de lijn zie je welke klanklagen oplichten. Onder de lijn zie je de twee houtlichamen meetrillen.", "Beweeg het wiel van dag naar nacht en luister welke laag naar voren komt."),
                    ].into_iter().enumerate() {
                        let col = &mut columns[i];
                        let label = col.label(egui::RichText::new(name).size(11.0).color(ASH));
                        let takeaway = col.add(egui::Label::new(crate::theme::small(takeaway)).truncate());
                        let (rect, chart) = col.allocate_exact_size(vec2(col.available_width(), 66.0), Sense::hover());
                        cells[i] = rect.shrink2(vec2(6.0, 3.0));
                        self.note_hover(&label.union(takeaway).union(chart), name, body, Some(tip));
                    }
                });
                if self.visuals.paint(ui.painter(), cells) {
                    ui.ctx().request_repaint_after(Duration::from_millis(17));
                } else if let Some(wait) = self.visuals.seals.iter().map(|s| {
                    Duration::from_secs_f32(SECONDS).saturating_sub(s.observed.elapsed())
                }).min() {
                    ui.ctx().request_repaint_after(wait);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_deck_and_delayed_watch_ack_cannot_repopulate_the_lens() {
        use nada_core::live::{CausalProbe, ProbeOwner, probe_tag};
        let mut visuals = Visuals::default();
        let snapshot = |tag| VisualTelemetry {
            probe: CausalProbe {
                tag,
                ..Default::default()
            },
            ..Default::default()
        };
        let old = probe_tag(1, ProbeOwner::Track(0), Some(0));
        let new = probe_tag(2, ProbeOwner::Track(0), Some(0));
        let first = visuals.new_probe_request();
        visuals.probe_armed(first, old, Vec::new());
        visuals.ingest(snapshot(old));
        assert_eq!(visuals.latest.probe.tag, old);
        let second = visuals.new_probe_request();
        visuals.probe_armed(first, old, Vec::new());
        visuals.ingest(snapshot(old));
        assert_eq!(visuals.latest.probe.tag, 0);
        visuals.probe_armed(second, new, Vec::new());
        visuals.ingest(snapshot(old));
        assert_eq!(visuals.latest.probe.tag, 0);
        visuals.ingest(snapshot(new));
        assert_eq!(visuals.latest.probe.tag, new);
    }

    #[test]
    fn six_full_release_strokes_fit_the_painter_budget() {
        let mut visual = Visuals::default();
        let base = Rect::from_min_size(pos2(12., 12.), vec2(225., 70.));
        let charts = [
            base,
            base.translate(vec2(245., 0.)),
            base.translate(vec2(490., 0.)),
        ];
        visual.latest.flags = AUDIBLE_E8 | AUDIBLE_BRIDGE;
        visual.latest.slow = [0.15; 16];
        visual.latest.v = [0.5; 32];
        visual.latest.body_energy = [0.3, 0.1];
        for release in 0..6 {
            let mut seal = Seal::new(release);
            for (i, bin) in seal.bins.iter_mut().enumerate() {
                let time = 4.0 * i as f32 / (POINTS - 1) as f32;
                *bin = Bin {
                    time,
                    rms_sq: 0.07 * (-time).exp(),
                    count: 1,
                };
            }
            visual.seals.push(seal);
        }
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!visual.paint(ui.painter(), charts));
        });
        output.textures_delta.clear();
        assert!(output.shapes.len() > 6 * (POINTS - 1));
        assert!(output.shapes.len() <= 400);
        let vertices: usize = ctx
            .tessellate(output.shapes, output.pixels_per_point)
            .into_iter()
            .map(|p| match p.primitive {
                egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
                egui::epaint::Primitive::Callback(_) => panic!("the charts use 2D primitives"),
            })
            .sum();
        assert!(vertices > 0 && vertices <= 12_000, "{vertices}");
    }

    #[test]
    fn joined_decay_finds_exact_knee() {
        let samples: Vec<_> = (0..=40)
            .map(|i| {
                let t = f64::from(i) * 0.1;
                (t, -4.0 - 19.0 * t.min(1.2) - 5.0 * (t - 1.2).max(0.0))
            })
            .collect();
        assert_eq!(knee(&samples), Some(12));
    }

    #[test]
    fn single_exponential_does_not_get_a_seed() {
        let samples: Vec<_> = (0..=40)
            .map(|i| {
                let t = f64::from(i) * 0.1;
                let rms = 0.8 * (-1.2 * t).exp();
                (t, 20.0 * rms.log10())
            })
            .collect();
        assert_eq!(knee(&samples), None);
    }
}
