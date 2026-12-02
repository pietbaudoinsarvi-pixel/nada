use crate::{
    Studio,
    dialogs::{self, FileDialogJob, LoadedImage},
    model,
    theme::*,
};
use eframe::egui::{self, Id, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use nada_core::{
    Project,
    e8_ontology::{H4Shell, coxeter_xy, h4_shell, roots},
    project::{Clip, NoteClip, Setting, TidePoint},
    rigs::apply_e8_world,
};
use std::{collections::VecDeque, fmt::Write as _, path::Path};

const POINTS: usize = 96;
const START: [f32; 2] = [0.04, 0.58];
const END: [f32; 2] = [0.96, 0.42];

fn thread(pin: [f32; 2]) -> [[f32; 2]; POINTS + 1] {
    std::array::from_fn(|i| {
        let t = i as f32 / POINTS as f32;
        let u = 1. - t;
        std::array::from_fn(|j| {
            let handle = 2. * pin[j] - 0.5 * (START[j] + END[j]);
            u * u * START[j] + 2. * t * u * handle + t * t * END[j]
        })
    })
}

fn pixel(image: &LoadedImage, [x, y]: [f32; 2]) -> [f32; 3] {
    let x = (x.clamp(0., 1.) * (image.width - 1) as f32).round() as usize;
    let y = (y.clamp(0., 1.) * (image.height - 1) as f32).round() as usize;
    rgb(&image.rgba[(y * image.width + x) * 4..][..4])
}

fn rgb(rgba: &[u8]) -> [f32; 3] {
    let weight = f32::from(rgba[3]) / (255. * 255.);
    [0, 1, 2].map(|channel| f32::from(rgba[channel]) * weight)
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

/// The dominant connected region among the brightest warm pixels in the decoded image.
fn ember(image: &LoadedImage) -> Option<[f32; 2]> {
    let w = image.width;
    let h = image.height;
    let uv = |i: usize| {
        [
            (i % w) as f32 / (w - 1).max(1) as f32,
            (i / w) as f32 / (h - 1).max(1) as f32,
        ]
    };
    let mut warm: Vec<_> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, rgba)| {
            let [r, g, b] = rgb(rgba);
            (r > 0.34 && r - b > 0.16 && g >= b).then_some((i, luminance([r, g, b])))
        })
        .collect();
    let limit = (w * h).div_ceil(50);
    if warm.len() > limit {
        warm.select_nth_unstable_by(limit, |a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        warm.truncate(limit);
    }
    let mut mask = vec![0.; w * h];
    for (i, light) in warm {
        mask[i] = light;
    }
    let mut best = (0., [0.; 2]);
    let mut queue = VecDeque::new();
    for i in 0..mask.len() {
        if mask[i] == 0. {
            continue;
        }
        let mut total = 0.;
        let mut center = [0.; 2];
        queue.push_back((i, std::mem::take(&mut mask[i])));
        while let Some((at, weight)) = queue.pop_front() {
            total += weight;
            for (sum, loc) in center.iter_mut().zip(uv(at)) {
                *sum += weight * loc;
            }
            let x = at % w;
            for next in [
                (x > 0).then(|| at - 1),
                (x + 1 < w).then_some(at + 1),
                at.checked_sub(w),
                (at + w < mask.len()).then_some(at + w),
            ]
            .into_iter()
            .flatten()
            {
                if mask[next] > 0. {
                    queue.push_back((next, std::mem::take(&mut mask[next])));
                }
            }
        }
        if total > best.0 {
            best = (total, center.map(|x| x / total));
        }
    }
    (best.0 > 0.).then_some(best.1)
}

#[derive(Debug, PartialEq)]
pub(crate) struct WalkSample {
    points: [[f32; 2]; POINTS + 1],
    light: [f32; POINTS + 1],
    gradient: [f32; POINTS + 1],
    ember: Option<[f32; 2]>,
}

pub(crate) fn sample_painting_walk(image: &LoadedImage, pin: [f32; 2]) -> WalkSample {
    let points = thread(pin);
    let light = points.map(|p| luminance(pixel(image, p)));
    let gradient = std::array::from_fn(|i| {
        let [x, y] = points[i];
        let dx = 1.5 / image.width as f32;
        let dy = 1.5 / image.height as f32;
        let l = |uv| luminance(pixel(image, uv));
        let local = (l([x + dx, y]) - l([x - dx, y])).hypot(l([x, y + dy]) - l([x, y - dy]));
        (local * 0.5 + (light[i] - light[i.saturating_sub(1)]).abs()).min(1.)
    });
    WalkSample {
        points,
        light,
        gradient,
        ember: ember(image),
    }
}

fn nearest(points: &[[f32; 2]], p: [f32; 2]) -> usize {
    let distance = |q: [f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    points
        .iter()
        .enumerate()
        .min_by(|a, b| distance(*a.1).total_cmp(&distance(*b.1)))
        .unwrap()
        .0
}

fn painting_draft(
    source: &Project,
    walk: &WalkSample,
    markers: &[[f32; 2]],
) -> Result<Project, String> {
    let mut project = source.clone();
    let length = crate::creative_preview::sketch_beats(source);
    let beat = |i: usize| i as f64 / POINTS as f64 * length;
    let mean = |values: &[f32]| f64::from(values.iter().sum::<f32>()) / values.len() as f64;
    let daylight = mean(&walk.light);
    let edges = (mean(&walk.gradient) * 3.5).min(1.);
    let [x, y] = walk.ember.unwrap_or(walk.points[POINTS / 2]);
    let root_point = [x * 2. - 1., 1. - 2. * y];
    let root = roots()
        .filter(|&root| h4_shell(root) == H4Shell::Speaking)
        .min_by(|&a, &b| {
            let distance = |r| {
                let [a, b] = coxeter_xy(r);
                (root_point[0] - a).hypot(root_point[1] - b)
            };
            distance(a).total_cmp(&distance(b))
        })
        .unwrap();
    let (tonic, scale) =
        model::pitch_scale(source.key_at(0.)).unwrap_or((0, &[0, 2, 3, 5, 7, 8, 10]));
    let degree = |i: usize| scale[((walk.light[i] * 6.).round() as usize).min(scale.len() - 1)];
    let mut add = |name: &str, instrument: &str, gain_db, depth, notes| {
        let name = model::add_track(
            &mut project,
            name,
            Some(model::device(instrument, &source.sounds)),
        );
        let t = project.tracks.get_mut(&name).unwrap();
        t.gain_db = gain_db;
        t.depth = Some(depth);
        t.clips.push(Clip::Notes(NoteClip {
            length_beats: length,
            notes,
            ..NoteClip::default()
        }));
        name
    };
    let mut anchor_notes = String::new();
    let [pin_x, pin_y] = walk.points[POINTS / 2];
    for i in (0..POINTS).step_by(24) {
        let pitch = 36 + tonic + degree(i);
        let slope = if i % 48 == 0 { 1. } else { -1. };
        let cents = f64::from(pin_y - 0.5) * 48. + slope * f64::from(pin_x - 0.5) * 84.;
        let velocity = 0.40 + 0.45 * f64::from(walk.light[i]);
        let _ = writeln!(
            anchor_notes,
            "{} {pitch}{cents:+.3}c {} {velocity}",
            beat(i),
            beat(23)
        );
    }
    let anchor = add(
        "Anchor",
        "chimera",
        -12.,
        1. - daylight * 0.82,
        anchor_notes,
    );

    let mut rhythm = String::new();
    let mut last = 0;
    for i in 0..POINTS {
        let interval = (24. - 15. * edges - 7. * f64::from(walk.gradient[i])).round() as usize;
        if i == 0 || i - last >= interval {
            let velocity = 0.44 + 0.52 * f64::from(walk.gradient[i]);
            let _ = writeln!(
                rhythm,
                "{} {} {} {velocity}",
                beat(i),
                48 + tonic,
                beat((POINTS - i).min(4))
            );
            last = i;
        }
    }
    let kala = add("Kala", "kala", -16., 0.42, rhythm);

    let mut glints = String::new();
    let at = nearest(&walk.points, [x, y]).clamp(9, POINTS - 17);
    for (i, step) in [(at, 0), (at + 6, 2), (at + 12, 4)] {
        let pitch = 84 + tonic + scale[step % scale.len()];
        let _ = writeln!(glints, "{} {pitch} {} 0.76", beat(i), beat(3));
    }
    let ember = add("Ember", "synth", -15., 0.66, glints);
    if !markers.is_empty() {
        let mut refrain = String::new();
        let mut cues: Vec<_> = markers
            .iter()
            .map(|&p| nearest(&walk.points, p).min(POINTS - 9))
            .collect();
        cues.sort_unstable();
        cues.dedup();
        for cue in cues {
            for (offset, step) in [(0, 0), (3, 4), (6, 2)] {
                let _ = writeln!(
                    refrain,
                    "{} {} {} 0.72",
                    beat(cue + offset),
                    60 + tonic + scale[step % scale.len()],
                    beat(2)
                );
            }
        }
        add("Refrain", "bansuri", -15., 0.58, refrain);
    }
    let instrument = project
        .tracks
        .get_mut(&kala)
        .unwrap()
        .instrument
        .as_mut()
        .unwrap();
    instrument
        .params
        .insert("density".into(), Setting::Number(0.12 + 0.8 * edges));
    instrument
        .params
        .insert("matter".into(), Setting::Choice("obsidian".into()));
    project.light = (0.17 + daylight * 0.83).clamp(0., 1.);
    let mut tide = vec![TidePoint {
        beat: 0.,
        value: 0.25 + 0.45 * daylight,
        snap: false,
    }];
    for chunk in (1..POINTS).step_by(8) {
        let i = (chunk..(chunk + 8).min(POINTS))
            .max_by(|&a, &b| walk.gradient[a].total_cmp(&walk.gradient[b]))
            .unwrap();
        if walk.gradient[i] > 0.20 {
            tide.push(TidePoint {
                beat: beat(i),
                value: 0.22 + 0.74 * f64::from(walk.gradient[i]),
                snap: true,
            });
        }
    }
    tide.push(TidePoint {
        beat: length,
        value: source.tide_at_beat(length),
        snap: false,
    });
    project.tide.retain(|point| {
        point.beat > length + source.tempo_bpm / (60. * f64::from(nada_core::SAMPLE_RATE))
    });
    project.tide.splice(..0, tide);
    apply_e8_world(&mut project, &anchor, root.get(), 0.35, 0.42)?;
    apply_e8_world(&mut project, &ember, root.get(), 0.2, 0.6)?;
    project.validate()?;
    Ok(project)
}

pub(crate) struct PaintingWalk {
    image: LoadedImage,
    texture: egui::TextureHandle,
    pin: [f32; 2],
    markers: Vec<[f32; 2]>,
    drag: Option<([f32; 2], Pos2)>,
}

impl PaintingWalk {
    pub(crate) fn load(ctx: &egui::Context, path: &Path) -> Result<Self, String> {
        let image = dialogs::load_image_rgba(path)?;
        let texture = ctx.load_texture(
            "painting_walk",
            egui::ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.rgba),
            egui::TextureOptions::LINEAR,
        );
        Ok(Self {
            image,
            texture,
            pin: [0.50, 0.60],
            markers: Vec::new(),
            drag: None,
        })
    }

    pub(crate) fn draft(&self, source: &Project) -> Result<Project, String> {
        painting_draft(
            source,
            &sample_painting_walk(&self.image, self.pin),
            &self.markers,
        )
    }

    fn show(&mut self, ui: &mut Ui) -> (egui::Response, egui::Response, bool, bool) {
        let aspect = self.image.width as f32 / self.image.height as f32;
        let width = ui.available_width().min(700.).min(365. * aspect);
        let (_, rect) = ui.allocate_space(vec2(width, width / aspect));
        let to_pos = |[x, y]: [f32; 2]| rect.min + vec2(x * rect.width(), y * rect.height());
        let image = ui.interact(rect, Id::unique("painting_walk_image"), Sense::click());
        let pin = ui
            .interact(
                Rect::from_center_size(to_pos(self.pin), vec2(24., 24.)).intersect(rect),
                Id::unique("painting_walk_pin"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Grab);
        if pin.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = Some((self.pin, origin));
        }
        let mut redraft = false;
        if let Some((start, origin)) = self.drag {
            if let Some(pointer) = pin.interact_pointer_pos() {
                let delta = (pointer - origin) / rect.size();
                self.pin = [
                    (start[0] + delta.x).clamp(0.20, 0.80),
                    (start[1] + delta.y).clamp(0.04, 0.96),
                ];
            }
            if pin.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                self.drag = None;
                redraft = self.pin != start;
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        let marker_changed = image
            .interact_pointer_pos()
            .filter(|_| image.clicked() && !pin.clicked());
        if let Some(pointer) = marker_changed {
            if let Some(i) = self
                .markers
                .iter()
                .position(|&marker| to_pos(marker).distance(pointer) <= 12.)
            {
                self.markers.remove(i);
            } else {
                let offset = (pointer - rect.min) / rect.size();
                self.markers.push([offset.x, offset.y]);
            }
        }
        let painter = ui.painter_at(rect);
        painter.image(
            self.texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        painter.add(egui::Shape::line(
            thread(self.pin).map(to_pos).to_vec(),
            Stroke::new(1.5, GOLD),
        ));
        for &marker in &self.markers {
            painter.circle_filled(to_pos(marker), 3.4, OBSIDIAN);
            painter.circle_stroke(to_pos(marker), 3.4, Stroke::new(1., BONE));
        }
        painter.circle_filled(to_pos(self.pin), 5., GOLD);
        painter.circle_stroke(to_pos(self.pin), 5., Stroke::new(1., OBSIDIAN));
        (image, pin, redraft, marker_changed.is_some())
    }
}

impl Studio {
    pub(crate) fn painting_walk(&mut self, ui: &mut Ui) {
        let mut redraft = false;
        ui.horizontal_wrapped(|ui| {
            let choose = ui
                .add_enabled_ui(self.kweek.image_chooser.is_none(), |ui| {
                    crate::glyphs::button(
                        ui,
                        crate::glyphs::Glyph::PaintingWalk,
                        "Kies beeld",
                        self.kweek.painting.is_some(),
                        self.kweek.painting.as_ref().map_or(0.0, |walk| walk.pin[0]),
                    )
                })
                .inner;
            self.note_hover(
                &choose,
                "Wandel door het beeld",
                "Kies een PNG of JPEG en luister naar een wandeling door het beeld.",
                Some("Je kunt het beeld ook hier neerzetten."),
            );
            if choose.clicked() {
                let folder = self.doc.as_ref().map(|doc| doc.dir.as_path());
                match dialogs::pick_image_file(ui.ctx(), "Kies beeld", folder) {
                    Ok(job) => self.kweek.image_chooser = Some(job),
                    Err(error) => self.error(error),
                }
            }
            let generate = ui.add_enabled(
                self.kweek.painting.is_some(),
                egui::Link::new("Genereer schets"),
            );
            self.note_hover(
                &generate,
                "Genereer schets",
                "Licht bepaalt de grondklank, randen sturen het ritme en warme plekken laten de boventonen oplichten.",
                None,
            );
            redraft = generate.clicked();
        });
        if let Some(walk) = self.kweek.painting.as_mut() {
            ui.add_space(8.);
            let (image, pin, released, marker_changed) = walk.show(ui);
            self.note_hover(&image, "Refrain", "Klik in het beeld om een kort refrein langs de draad te planten. Klik dicht bij een markering om die weg te halen.", None);
            self.note_hover(&pin, "Middenpin", "Verplaats de pin om een andere lijn door licht en randen te trekken. Bij loslaten hoor je de nieuwe schets.", None);
            redraft |= released || marker_changed && self.kweek.has_painting_draft();
        }
        if redraft {
            self.stage_painting(ui.ctx());
        }
    }

    pub(crate) fn image_chooser_result(&mut self) -> Option<std::path::PathBuf> {
        let result = self
            .kweek
            .image_chooser
            .as_ref()
            .and_then(FileDialogJob::poll)?;
        self.kweek.image_chooser = None;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::Engine;

    fn sample_image() -> LoadedImage {
        let mut image = LoadedImage {
            name: "Walk".into(),
            width: 32,
            height: 32,
            rgba: Vec::new(),
        };
        for y in 0..32 {
            for x in 0..32 {
                image.rgba.extend(if y < 14 {
                    [25, 24, 15, 255]
                } else if x > 20 {
                    [240, 155, 34, 255]
                } else {
                    [120, 130, 142, 255]
                });
            }
        }
        image
    }

    #[test]
    fn a_pointer_drag_uses_its_press_origin_and_redrafts_on_release() {
        use egui::{Event, Modifiers, PointerButton, RawInput};

        let ctx = egui::Context::default();
        let image = sample_image();
        let texture = ctx.load_texture(
            "walk test",
            egui::ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.rgba),
            egui::TextureOptions::NEAREST,
        );
        let mut walk = PaintingWalk {
            image,
            texture,
            pin: [0.5, 0.6],
            markers: Vec::new(),
            drag: None,
        };
        let mut render = |events| {
            let mut state = None;
            ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(740., 500.))),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    let (image, pin, released, _) = walk.show(ui);
                    state = Some((image.rect, pin.rect.center(), released, walk.pin));
                },
            )
            .textures_delta
            .clear();
            state.unwrap()
        };
        let (rect, center, _, _) = render(vec![]);
        let start = center + vec2(3., 2.);
        let delta = vec2(-38., 33.);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(start)]);
        render(vec![button(start, true)]);
        assert!(!render(vec![Event::PointerMoved(start + delta * 0.6)]).2);
        assert!(!render(vec![Event::PointerMoved(start + delta)]).2);
        let (_, _, released, pin) = render(vec![button(start + delta, false)]);
        assert!(released);
        let relative = delta / rect.size();
        assert!((pin[0] - (0.5 + relative.x)).abs() < 1e-6);
        assert!((pin[1] - (0.6 + relative.y)).abs() < 1e-6);
        assert!(!render(vec![]).2);
    }

    #[test]
    fn moving_only_the_pin_changes_the_score_and_its_finite_render() {
        let image = sample_image();
        let pins = [[0.50, 0.18], [0.50, 0.82]];
        let samples = pins.map(|pin| sample_painting_walk(&image, pin));
        assert!((samples[0].points[POINTS / 2][1] - pins[0][1]).abs() < 1e-6);
        assert_ne!(samples[0].light, samples[1].light);
        let projects = samples
            .map(|sample| painting_draft(&Project::default(), &sample, &[[0.4, 0.4]]).unwrap());
        assert_ne!(projects[0], projects[1]);
        let frames = projects.map(|project| {
            project.validate().unwrap();
            assert_eq!(
                Project::parse(&project.to_text().unwrap()).unwrap(),
                project
            );
            let mut engine = Engine::prepare(&project, Path::new("."), None).unwrap();
            let mut frames = vec![[0.; 2]; 24_000];
            engine.render(&mut frames);
            assert!(frames.iter().flatten().all(|v| v.is_finite()));
            assert!(frames.iter().flatten().any(|v| v.abs() > 1e-4));
            frames
        });
        assert_ne!(frames[0], frames[1]);
    }
}
