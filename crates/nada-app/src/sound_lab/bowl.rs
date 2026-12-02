use super::*;
use egui::{Color32, Mesh, Pos2, Shape, Vec2};
use nada_core::{
    bowl_latent::{Provenance, SPECIMENS, SacredTuning},
    devices::{Param, Spec, sacred::SacredKind},
    e8_ontology::antipode,
    live::{BowlContact, BowlEvent},
};
use std::f32::consts::TAU;

struct Contact {
    point: Pos2,
    moved: f64,
    at: f64,
    angle: f32,
    drive: f32,
}

type Recording = Arc<[nada_core::Frame]>;

#[derive(Default)]
pub(super) struct BowlPanel {
    pub(super) detail: bool,
    kind: Option<SacredKind>,
    values: Vec<f64>,
    touch: Option<Contact>,
    keys: [bool; 6],
    glide: Option<f64>,
    recording_profile: Option<usize>,
    recording_job: Option<std::sync::mpsc::Receiver<Option<Recording>>>,
    recording: Option<Recording>,
    original_profile: Option<usize>,
}

impl BowlPanel {
    pub(super) fn is_live(&self) -> bool {
        self.kind.is_some()
    }

    pub(super) fn owns_lane(&self) -> bool {
        self.is_live() || self.original_profile.is_some()
    }

    pub(super) fn gliding(&self) -> bool {
        self.glide.is_some()
    }

    pub(super) fn end_live(&mut self) {
        self.kind = None;
        self.touch = None;
        self.keys = [false; 6];
        self.original_profile = None;
    }

    fn load_recording(&mut self, ctx: &Context, profile: usize) {
        if self.recording_profile != Some(profile) {
            self.recording_profile = Some(profile);
            self.recording = None;
            let (send, receive) = std::sync::mpsc::channel();
            let context = ctx.clone();
            std::thread::spawn(move || {
                let frames = SPECIMENS[profile]
                    .recording_frames()
                    .ok()
                    .flatten()
                    .map(Arc::from);
                let _ = send.send(frames);
                context.request_repaint();
            });
            self.recording_job = Some(receive);
        }
        if let Some(job) = &self.recording_job {
            match job.try_recv() {
                Ok(frames) => {
                    self.recording = frames;
                    self.recording_job = None;
                }
                Err(TryRecvError::Disconnected) => self.recording_job = None,
                Err(TryRecvError::Empty) => (),
            }
        }
    }
}

#[derive(Default)]
pub(super) struct BowlActions {
    gestures: Vec<BowlEvent>,
    original: Option<Recording>,
}

fn param_value(spec: &SoundCraftSpec, p: &Param) -> f64 {
    spec.sacred_params
        .get(p.name)
        .and_then(|v| v.value(p).ok())
        .filter(|&v| p.accepts(v))
        .unwrap_or(p.default)
}

fn get(spec: &SoundCraftSpec, registry: &Spec, name: &str) -> f64 {
    registry
        .params
        .iter()
        .find(|p| p.name == name)
        .map_or(0., |p| param_value(spec, p))
}

fn set(spec: &mut SoundCraftSpec, registry: &Spec, name: &str, value: f64) {
    if let Some(param) = registry.params.iter().find(|p| p.name == name) {
        spec.sacred_params
            .insert(name.into(), crate::rack::setting(param, value));
    }
}

fn gesture(actions: &mut BowlActions, registry: &Spec, name: &str, value: f64) {
    if let Some(slot) = registry.params.iter().position(|p| p.name == name) {
        actions.gestures.push(BowlEvent::Parameter { slot, value });
    }
}

/// A turned bronze shell. Its rings share a real 3-D profile, so the interior
/// narrows into a floor and the outer wall rolls underneath the lip.
struct Vessel {
    center: Pos2,
    radius: Vec2,
}

impl Vessel {
    fn new(rect: Rect) -> Self {
        let rx = (rect.width() * 0.39).min(rect.height() * 0.92);
        Self {
            center: rect.center() - vec2(0., rx * 0.07),
            radius: vec2(rx, rx * 0.37),
        }
    }

    fn point(&self, a: f32, radius: f32, drop: f32) -> Pos2 {
        self.center
            + vec2(
                self.radius.x * radius * a.cos(),
                self.radius.y * radius * a.sin() + self.radius.x * drop,
            )
    }

    fn polar(&self, pos: Pos2) -> Vec2 {
        let d = pos - self.center;
        vec2(d.x / self.radius.x, d.y / self.radius.y)
    }

    fn arc(&self, p: &egui::Painter, radius: f32, drop: f32, angles: [f32; 2], stroke: Stroke) {
        let pts = (0..=72)
            .map(|i| {
                self.point(
                    angles[0] + (angles[1] - angles[0]) * i as f32 / 72.,
                    radius,
                    drop,
                )
            })
            .collect();
        p.add(Shape::line(pts, stroke));
    }

    fn metal(&self, p: &egui::Painter, inside: bool) {
        let (slices, courses) = (100usize, if inside { 24usize } else { 22usize });
        let mut mesh = Mesh::default();
        for row in 0..=courses {
            let t = row as f32 / courses as f32;
            let (r, drop) = if inside {
                (0.983 * t, 0.20 * (1. - t * t))
            } else {
                ((1. - (t * 0.98).powi(2)).sqrt().max(0.23), t * 0.47)
            };
            for col in 0..=slices {
                let a = TAU * col as f32 / slices as f32;
                // The lit outside cheek faces the window. Across the lip its reflection
                // swings to the opposite inside wall, falling away into the oxidized well.
                let incidence =
                    ((a - if inside { 4.12 } else { 2.42 }).cos() * 0.5 + 0.5).clamp(0., 1.);
                let light = incidence.powi(3);
                let vein = (col as f32 * 0.37 + row as f32 * 7.3).sin();
                let dimples = (((col as f32 * 0.53 + 0.5 * (row % 2) as f32 + 0.1 * vein).fract()
                    - 0.5)
                    * 2.)
                    .abs();
                let facet = (1. - dimples * dimples) * (0.5 + 0.5 * (t * 115. + 0.5 * vein).sin());
                let warmth = if inside {
                    0.07 + 0.30 * t + 0.34 * light * t + 0.10 * facet * (0.2 + t)
                } else {
                    0.08 + 0.16 * (1. - t) + 0.53 * light + 0.13 * facet
                };
                let base = Color32::from_rgb(35, 25, 24)
                    .lerp_to_gamma(Color32::from_rgb(201, 147, 87), warmth.clamp(0., 1.));
                let glint = incidence.powi(30)
                    * (0.14 + 0.70 * facet)
                    * if inside { t * t } else { 1. - 0.45 * t };
                let albedo = base.lerp_to_gamma(Color32::from_rgb(246, 219, 168), glint);
                mesh.colored_vertex(self.point(a, r, drop), albedo);
            }
        }
        // Cull the hidden underside of the curved outer wall. Its foot sits behind the near cheek.
        for row in 0..courses {
            for col in 0..slices {
                let i = (row * (slices + 1) + col) as u32;
                let down = i + slices as u32 + 1;
                let a = mesh.vertices[i as usize].pos;
                let b = mesh.vertices[(i + 1) as usize].pos;
                let c = mesh.vertices[down as usize].pos;
                if !inside && (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x) >= 0. {
                    continue;
                }
                mesh.add_triangle(i, i + 1, down);
                mesh.add_triangle(i + 1, down + 1, down);
            }
        }
        p.add(Shape::mesh(mesh));
    }

    fn paint(&self, ui: &Ui, rect: Rect, state: &[f32; 16], contact: Option<&Contact>) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 7., WARM_TEMPLE_OBSIDIAN);
        let shade = self.center + vec2(6., self.radius.x * 0.46 + 12.);
        for i in (0..7).rev() {
            let extent = self.radius.x * (0.58 + 0.045 * i as f32);
            p.add(Shape::ellipse_filled(
                shade,
                vec2(extent, extent * 0.14),
                Color32::from_black_alpha(35),
            ));
        }
        self.metal(&p, false);
        for t in [0.07, 0.12, 0.61, 0.64] {
            self.arc(
                &p,
                (1. - (t * 0.98f32).powi(2)).sqrt(),
                t * 0.47,
                [0.09, 3.04],
                Stroke::new(0.65, Color32::from_black_alpha(47)),
            );
        }
        self.metal(&p, true);
        for t in [0.39, 0.62, 0.78, 0.93] {
            self.arc(
                &p,
                t,
                0.20 * (1. - t * t),
                [0., TAU],
                Stroke::new(0.65, Color32::from_black_alpha(45)),
            );
        }
        self.arc(
            &p,
            1.,
            0.,
            [0., TAU],
            Stroke::new(4.6, Color32::from_rgb(122, 83, 49)),
        );
        self.arc(
            &p,
            0.987,
            0.,
            [0., TAU],
            Stroke::new(1.0, GOLD.gamma_multiply(0.78)),
        );
        self.arc(&p, 1., 0., [2.84, 5.25], Stroke::new(2.2, BONE));
        self.arc(
            &p,
            1.005,
            0.008,
            [0.08, 1.47],
            Stroke::new(1.6, STEEL_SPECULAR),
        );
        let level = (state[0].abs() * 5.).sqrt().clamp(0., 1.);
        if level > 0.002 {
            for i in 0..5 {
                let t = (0.20 + i as f32 * 0.16 + 0.075 * state[1]).clamp(0.04, 0.98);
                let color = polarity((0.5 + 0.48 * state[1]).clamp(0., 1.));
                self.arc(
                    &p,
                    t,
                    0.09,
                    [0.18, 5.75],
                    Stroke::new(
                        0.95,
                        color.gamma_multiply(level * (0.52 - i as f32 * 0.055)),
                    ),
                );
                self.arc(
                    &p,
                    t + 0.009,
                    0.09,
                    [2.8, 4.7],
                    Stroke::new(2.4, color.gamma_multiply(level * 0.12)),
                );
            }
        }
        if let Some(contact) = contact {
            p.circle_stroke(contact.point, 8., Stroke::new(1.4, GOLD));
            p.circle_filled(contact.point, 2., BONE);
        }
    }
}

impl Studio {
    pub(crate) fn journey_vessel(&mut self, ui: &mut Ui) {
        let (rect, hit) =
            ui.allocate_exact_size(vec2(ui.available_width(), 122.), Sense::click_and_drag());
        let shell = Vessel::new(rect);
        let mut state = [0.; 16];
        state[0] = self.position.master[0].max(self.position.master[1]);
        shell.paint(ui, rect, &state, None);
        self.journey_vessel_input(ui, &hit);
    }
}

fn play_surface(
    ui: &mut Ui,
    lab: &mut SoundLab,
    registry: &Spec,
    state: &[f32; 16],
    actions: &mut BowlActions,
) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 232.), Sense::click_and_drag());
    let shell = Vessel::new(rect);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let (now, pos, pressed, down, focused) = ui.input(|i| {
        (
            i.time,
            i.pointer.interact_pos(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.focused,
        )
    });
    if pressed
        && ui.is_enabled()
        && response.contains_pointer()
        && let Some(pos) = pos
    {
        let v = shell.polar(pos);
        // Include the visible lower belly as well as the elliptical mouth.
        if v.length() <= 1.04 || (v.x * v.x + (v.y - 0.62).powi(2) <= 0.83) {
            let on_rim = (1. - (v.length() - 1.).abs() * 2.8).clamp(0., 1.);
            gesture(actions, registry, "strike_position", f64::from(on_rim));
            gesture(actions, registry, "side", if v.x < 0. { -1. } else { 1. });
            gesture(actions, registry, "rub_drive", 0.);
            gesture(actions, registry, "damp", 0.);
            actions.gestures.push(BowlEvent::Strike {
                contact: BowlContact::Surface,
                pitch: 48,
                cents: 0.,
                velocity: 0.85,
            });
            lab.bowl.touch = Some(Contact {
                point: pos,
                moved: now,
                at: now,
                angle: v.angle(),
                drive: 0.,
            });
            response.request_focus();
        }
    }
    if let Some(touch) = &mut lab.bowl.touch {
        if down
            && focused
            && let Some(pos) = pos
        {
            let v = shell.polar(pos);
            let dt = (now - touch.at).clamp(0.001, 0.12) as f32;
            let turn = (v.angle() - touch.angle + TAU * 0.5).rem_euclid(TAU) - TAU * 0.5;
            let speed = if (0.65..=1.22).contains(&v.length()) {
                (turn.abs() / (dt * 5.)).min(1.)
            } else {
                0.
            };
            touch.drive += (speed - touch.drive) * (1. - (-dt / 0.085).exp());
            if pos.distance(touch.point) > 0.6 {
                touch.moved = now;
                touch.point = pos;
            }
            touch.at = now;
            touch.angle = v.angle();
            gesture(actions, registry, "rub_drive", f64::from(touch.drive));
            gesture(
                actions,
                registry,
                "damp",
                ((now - touch.moved - 0.25) / 0.28).clamp(0., 1.),
            );
            ui.ctx().request_repaint();
        } else {
            actions.gestures.push(BowlEvent::Lift(BowlContact::Surface));
            gesture(actions, registry, "rub_drive", 0.);
            gesture(actions, registry, "damp", 0.);
            lab.bowl.touch = None;
        }
    }
    shell.paint(ui, rect, state, lab.bowl.touch.as_ref());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Bespeel de schaal"));
}

/// A held pitch leaves its own ridge at each group of partials. The display
/// uses the same measured mode amplitudes published for the instrument lens.
fn modal_scope(ui: &mut Ui, probe: &[f32; 16]) {
    ui.add_space(13.);
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width().min(330.), 93.), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 5., WARM_TEMPLE_OBSIDIAN);
    p.rect_stroke(rect, 5., Stroke::new(1., LINE), StrokeKind::Inside);
    let floor = rect.bottom() - 13.;
    let rail = rect.shrink2(vec2(12., 8.));
    for n in 0..=4 {
        let y = egui::lerp(rail.top()..=floor, n as f32 / 4.);
        p.line_segment(
            [pos2(rail.left(), y), pos2(rail.right(), y)],
            Stroke::new(0.6, LINE.gamma_multiply(0.6)),
        );
    }
    let peak = probe[4..12].iter().copied().fold(0.001, f32::max);
    let gain = (probe[0].abs() * 12.).sqrt().clamp(0., 1.);
    let mut trace = Vec::with_capacity(150);
    for n in 0..150 {
        let x = n as f32 / 149.;
        let mut height = 0.;
        for (i, &w) in probe[4..12].iter().enumerate() {
            let at = (i as f32 + 0.6) / 8.3;
            let delta = (x - at) * 65.;
            height += (w / peak).sqrt() / (1. + delta * delta);
        }
        trace.push(pos2(
            rail.left() + x * rail.width(),
            floor - height.clamp(0., 1.) * rail.height() * gain,
        ));
    }
    p.add(Shape::line(trace.clone(), Stroke::new(4., NEON_GLOW)));
    p.add(Shape::line(trace, Stroke::new(1.25, GOLD)));
}

fn controls(ui: &mut Ui, lab: &mut SoundLab, registry: &Spec) {
    ui.columns(4, |cols| {
        for (ui, p) in cols.iter_mut().zip(registry.params) {
            let label = crate::display_nl::knob_label_nl(registry.name, p.name);
            let before = param_value(&lab.spec, p);
            let mut value = before;
            Dial {
                name: &label,
                value: &mut value,
                home: p.default,
                range: (p.min, p.max),
                unit: match p.unit {
                    "fraction" => "%",
                    "degrees" => "°",
                    "ratio" => "×",
                    other => other,
                },
            }
            .ui(ui);
            if value != before {
                set(&mut lab.spec, registry, p.name, value);
            }
        }
    });
}

fn pads(ui: &mut Ui, lab: &mut SoundLab, registry: &Spec, actions: &mut BowlActions) {
    let keys = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
    ];
    let tuning = SacredTuning::ALL[get(&lab.spec, registry, "tuning") as usize];
    let reference = SPECIMENS[get(&lab.spec, registry, "profile") as usize].ref_hz;
    let notes = match tuning {
        // Six consonant stops across an octave of the 22-key Shruti mapping.
        SacredTuning::NadaYoga => [48, 52, 55, 61, 64, 70],
        SacredTuning::KosmischOctaaf => [48, 49, 50, 51, 52, 53],
        SacredTuning::EigenToon => [48, 50, 52, 55, 57, 60],
        SacredTuning::KlankschaalCB => crafted_tone_pads(&lab.key).map(|p| p.saturating_sub(12)),
    };
    let kb = ui.is_enabled()
        && !ui.ctx().text_edit_focused()
        && !ui.ctx().any_popup_open()
        && ui.input(|i| i.focused && !i.modifiers.any());
    let width = ((ui.available_width() - 5. * ui.spacing().item_spacing.x) / 6.).max(20.);
    ui.horizontal(|ui| {
        for (i, key) in keys.into_iter().enumerate() {
            let pitch = notes[i];
            let contact = BowlContact::Pad(i as u8);
            let down = kb && ui.input(|s| s.key_down(key));
            let hit = kb
                && ui.input(|s| {
                    s.events.iter().any(|e|
                matches!(e,egui::Event::Key{key:k,pressed:true,repeat:false,..} if *k == key))
                });
            let hz = tuning.frequency(pitch, reference);
            let tone = if tuning == SacredTuning::KlankschaalCB {
                let name = [
                    "C", "Cis", "D", "Dis", "E", "F", "Fis", "G", "Gis", "A", "Bes", "B",
                ][usize::from(pitch % 12)];
                format!("{name}{}", pitch / 12 - 1)
            } else {
                format!("{hz:.1} Hz").replace('.', ",")
            };
            let response = ui.add(
                Keycap::selectable(lab.bowl.keys[i], tone)
                    .led(GOLD)
                    .corner_hint((i + 1).to_string())
                    .min_size(vec2(width, 28.)),
            );
            let pressed = response.is_pointer_button_down_on() || down;
            let pointer_hit =
                response.is_pointer_button_down_on() && ui.input(|s| s.pointer.primary_pressed());
            if ui.is_enabled() && !lab.bowl.keys[i] && (pointer_hit || hit || response.clicked()) {
                actions.gestures.push(BowlEvent::Strike {
                    contact,
                    pitch,
                    cents: 0.,
                    velocity: 0.8,
                });
                lab.bowl.keys[i] = true;
            }
            if !pressed && std::mem::take(&mut lab.bowl.keys[i]) {
                actions.gestures.push(BowlEvent::Lift(contact));
            }
        }
    });
}

fn selector(
    ui: &mut Ui,
    spec: &mut SoundCraftSpec,
    registry: &Spec,
    name: &str,
    label: &str,
    labels: &[&str],
    width: f32,
) {
    let mut index = get(spec, registry, name) as usize;
    if combo(
        ui,
        label,
        &mut index,
        labels.iter().enumerate().map(|(i, &s)| (i, s, "")),
        "",
        width,
    ) {
        set(spec, registry, name, index as f64);
    }
}

fn detail(
    ui: &mut Ui,
    lab: &mut SoundLab,
    registry: &Spec,
    actions: &mut BowlActions,
    playable: bool,
) {
    ui.horizontal_wrapped(|ui| {
        selector(
            ui,
            &mut lab.spec,
            registry,
            "tuning",
            "Stemming",
            &SacredTuning::ALL.map(|t| t.label()),
            164.,
        );
        match registry.name {
            "kielwater" => selector(
                ui,
                &mut lab.spec,
                registry,
                "profile",
                "Klankschaal-profiel",
                &SPECIMENS.each_ref().map(|s| s.label),
                171.,
            ),
            "mondzijde" => selector(
                ui,
                &mut lab.spec,
                registry,
                "articulation",
                "Letterklank",
                &crate::display_nl::LETTERKLANKEN.map(|(_, label)| label),
                110.,
            ),
            _ => (),
        }
        for (name, label) in [("root", "E8-ster"), ("target_root", "Doelster")] {
            let before = get(&lab.spec, registry, name) as u8;
            let mut value = before;
            numeric_choice(ui, label, &mut value, 0..=239);
            if value != before {
                lab.bowl.glide = None;
                set(&mut lab.spec, registry, name, f64::from(value));
            }
        }
        ui.vertical(|ui| {
            let title = ui.label(small("Morf"));
            let mut value = get(&lab.spec, registry, "morph");
            if ui
                .add(egui::Slider::new(&mut value, 0.0..=1.0).show_value(false))
                .labelled_by(title.id)
                .changed()
            {
                lab.bowl.glide = None;
                set(&mut lab.spec, registry, "morph", value);
            }
        });
    });
    let tuning = SacredTuning::ALL[get(&lab.spec, registry, "tuning") as usize];
    ui.label(small(tuning.description()));
    if registry.name == "kielwater" {
        let profile = get(&lab.spec, registry, "profile") as usize;
        let specimen = &SPECIMENS[profile];
        ui.horizontal_wrapped(|ui| {
            let line = match specimen.provenance {
                Provenance::Synthetic => "Kristal · synthetische resonantie",
                Provenance::MeasuredCc0 => {
                    "Gemeten brons · Joseph Sardin · BigSoundBank / La Sonothèque · CC0"
                }
            };
            ui.label(small(line));
            lab.bowl.load_recording(ui.ctx(), profile);
            if let Some(recording) = &lab.bowl.recording {
                let mut original = lab.bowl.original_profile == Some(profile);
                for (value, label) in [(true, "Opname"), (false, "Bewerking")] {
                    if ui
                        .add_enabled(
                            playable,
                            Keycap::selectable(original == value, label).small(),
                        )
                        .clicked()
                    {
                        original = value;
                        if original {
                            actions.original = Some(recording.clone());
                        } else {
                            actions.gestures.extend([
                                BowlEvent::Strike {
                                    contact: BowlContact::Comparison,
                                    pitch: 48,
                                    cents: 0.,
                                    velocity: 0.85,
                                },
                                BowlEvent::Lift(BowlContact::Comparison),
                            ]);
                        }
                    }
                }
            } else if lab.bowl.recording_job.is_none()
                && specimen.provenance == Provenance::MeasuredCc0
            {
                ui.label(small(
                    "Gemeten CC0-profielen van klankschalen zijn ingebouwd.",
                ));
            }
        });
    }
}

impl Studio {
    fn bowl_chart(&mut self, ui: &mut Ui, lab: &mut SoundLab, registry: &Spec) {
        let from = RootId::new(get(&lab.spec, registry, "root") as u8).unwrap_or_default();
        let to = RootId::new(get(&lab.spec, registry, "target_root") as u8).unwrap_or_default();
        let selected = if get(&lab.spec, registry, "morph") >= 0.5 || lab.bowl.glide.is_some() {
            to
        } else {
            from
        };
        let clicked = ui
            .horizontal(|ui| {
                self.constellation(
                    ui,
                    ui.scope_id().with("bowl_stars"),
                    Some(selected),
                    153.,
                    false,
                )
            })
            .inner;
        ui.label(small(crate::e8_constellation::star_label(
            selected,
            ui.input(|s| s.modifiers.shift),
        )));
        let mirror = ui
            .small_keycap("Spiegel")
            .on_hover_text("Glijd door de stilte naar de tegenoverliggende klank.")
            .clicked();
        let target = if mirror {
            Some(antipode(selected))
        } else if let Some(Choice::Root(r)) = clicked {
            Some(r)
        } else {
            None
        };
        let now = ui.input(|s| s.time);
        if let Some(target) = target {
            set(&mut lab.spec, registry, "root", selected.get().into());
            set(&mut lab.spec, registry, "target_root", target.get().into());
            set(&mut lab.spec, registry, "mirror", f64::from(mirror));
            lab.bowl.glide = Some(now);
        }
        if let Some(start) = lab.bowl.glide {
            let t = ((now - start) / 0.55).clamp(0., 1.);
            set(&mut lab.spec, registry, "morph", t * t * (3. - 2. * t));
            if t < 1. {
                ui.ctx().request_repaint();
            } else {
                lab.bowl.glide = None;
            }
        }
    }

    pub(super) fn bowl_panel(
        &mut self,
        ui: &mut Ui,
        lab: &mut SoundLab,
        registry: &Spec,
    ) -> BowlActions {
        let mut actions = BowlActions::default();
        let playable = !self.is_recording_any();
        let probe = if lab.bowl.is_live() {
            self.visuals.latest.bowl_preview
        } else {
            [0.; 16]
        };
        let wide = ui.available_width() >= 675.;
        frame(ui, 232., false, |ui| {
            let width = ui.available_width();
            let stage = |ui: &mut Ui, lab: &mut SoundLab, actions: &mut BowlActions| {
                ui.add_enabled_ui(playable, |ui| {
                    play_surface(ui, lab, registry, &probe, actions)
                });
            };
            let panel = |this: &mut Studio, ui: &mut Ui, lab: &mut SoundLab| {
                ui.label(strong(lab.spec.engine.label_nl(), 24.).color(GOLD));
                let hint = match registry.name {
                    "kielwater" => {
                        "Tik op de buik. Strijk langs de rand of leg je hand stil op het brons."
                    }
                    "kantelglas" => "Houd een akkoord vast en draai het glas door de klank.",
                    "mondzijde" => "Houd een toon vast. Open je mond en laat los op een zachte m.",
                    _ => {
                        "Houd een toon vast. Licht je hand en luister naar wat boven blijft zingen."
                    }
                };
                ui.label(small(hint));
                if registry.name == "kantelglas" || lab.bowl.detail {
                    this.bowl_chart(ui, lab, registry);
                } else {
                    modal_scope(ui, &probe);
                    ui.label(small("Meeklinkende boventonen"));
                }
            };
            if wide {
                ui.horizontal_top(|ui| {
                    let chart = registry.name == "kantelglas" || lab.bowl.detail;
                    let bowl_width = if chart {
                        (width * 0.67).min(width - 238.)
                    } else {
                        width * 0.68
                    };
                    ui.allocate_ui_with_layout(
                        vec2(bowl_width, 232.),
                        Layout::top_down(Align::Min),
                        |ui| stage(ui, lab, &mut actions),
                    );
                    ui.add_space(7.);
                    ui.vertical(|ui| panel(self, ui, lab));
                });
            } else {
                stage(ui, lab, &mut actions);
                panel(self, ui, lab);
            }
        });
        frame(ui, 69., false, |ui| controls(ui, lab, registry));
        ui.add_enabled_ui(playable, |ui| pads(ui, lab, registry, &mut actions));
        if ui
            .add(Keycap::selectable(lab.bowl.detail, "Detail").small())
            .clicked()
        {
            lab.bowl.detail = !lab.bowl.detail;
            if lab.bowl.detail && lab.bowl.recording.is_none() && lab.bowl.recording_job.is_none() {
                lab.bowl.recording_profile = None;
            }
        }
        if lab.bowl.detail {
            frame(ui, 52., false, |ui| {
                detail(ui, lab, registry, &mut actions, playable)
            });
        }
        actions
    }

    pub(super) fn perform_bowl_actions(&mut self, actions: BowlActions, registry: &Spec) {
        if self.is_recording_any() {
            return;
        }
        if let Some(frames) = actions.original {
            if self.running {
                self.running = false;
                self.audio(AudioCommand::Play(false));
            }
            self.sound_lab.pending = None;
            self.sound_lab.obsolete = true;
            self.sound_lab.bowl.end_live();
            self.audition_oneshot(AuditionOwner::SoundLab, frames);
            self.sound_lab.bowl.original_profile = self.sound_lab.bowl.recording_profile;
            return;
        }
        let Some(kind) = SacredKind::from_id(registry.name) else {
            return;
        };
        let switched = self.sound_lab.bowl.kind.is_some_and(|k| k != kind);
        let stale_recording = self.sound_lab.bowl.original_profile.is_some_and(|profile| {
            kind != SacredKind::Kielwater
                || profile != get(&self.sound_lab.spec, registry, "profile") as usize
        });
        if switched || stale_recording {
            self.release_audition(&AuditionOwner::SoundLab);
        }
        let strike = actions
            .gestures
            .iter()
            .any(|e| matches!(e, BowlEvent::Strike { .. }));
        if self.sound_lab.bowl.kind.is_none() && !strike {
            return;
        }
        let values: Vec<_> = registry
            .params
            .iter()
            .map(|p| param_value(&self.sound_lab.spec, p))
            .collect();
        if self.sound_lab.bowl.kind != Some(kind) {
            if self.running {
                self.running = false;
                self.audio(AudioCommand::Play(false));
            }
            self.claim_audition(AuditionOwner::SoundLab);
            self.audition.begin(None);
            self.sound_lab.pending = None;
            self.sound_lab.obsolete = true;
            self.sound_lab.playing = None;
            self.audio(AudioCommand::AuditionBowl(kind, values.clone()));
            self.sound_lab.bowl.kind = Some(kind);
            self.sound_lab.bowl.original_profile = None;
        } else {
            for (slot, (&value, previous)) in
                values.iter().zip(&self.sound_lab.bowl.values).enumerate()
            {
                if value != *previous {
                    self.audio(AudioCommand::Bowl(BowlEvent::Parameter { slot, value }));
                }
            }
        }
        self.sound_lab.bowl.values = values;
        for event in actions.gestures {
            self.audio(AudioCommand::Bowl(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::TestUi;

    #[test]
    fn bowl_comparison_dispatch_cannot_interrupt_a_take() {
        let mut ui = TestUi::new();
        let registry = nada_core::devices::spec("kielwater").unwrap();
        ui.studio.audio_capture = Some(false);
        ui.studio.running = true;
        ui.studio.sound_lab.bowl.recording_profile = Some(0);

        ui.studio.perform_bowl_actions(
            BowlActions {
                original: Some(Arc::from([[0.25; 2]; 16])),
                ..BowlActions::default()
            },
            registry,
        );
        assert!(ui.studio.running, "Opname stopped the transport");
        assert!(ui.studio.sound_lab.bowl.original_profile.is_none());
        assert!(ui.audio.try_recv().is_err());

        ui.studio.perform_bowl_actions(
            BowlActions {
                gestures: vec![
                    BowlEvent::Strike {
                        contact: BowlContact::Comparison,
                        pitch: 48,
                        cents: 0.,
                        velocity: 0.85,
                    },
                    BowlEvent::Lift(BowlContact::Comparison),
                ],
                ..BowlActions::default()
            },
            registry,
        );
        assert!(ui.studio.running, "Bewerking stopped the transport");
        assert!(!ui.studio.sound_lab.bowl.owns_lane());
        assert_eq!(ui.studio.audio_capture, Some(false));
        assert!(ui.audio.try_recv().is_err());
    }
}
