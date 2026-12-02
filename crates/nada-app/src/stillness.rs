//! Stillness: every panel dissolves into obsidian and one golden Shesha breathes with the master,
//! so the eyes rest and the attention returns to the ears.
use crate::{
    Studio,
    audio::AudioCommand,
    model::Channel,
    theme::{GOLD, Keycap},
};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Key, Modifiers, Painter, Pos2, Rect, Sense, Shape,
    Stroke, Ui, Vec2, pos2, vec2,
};
use nada_core::{
    Project,
    project::{Device, Setting},
};
use std::{
    collections::VecDeque,
    f32::consts::{PI, TAU},
    time::Duration,
};

pub const OBSIDIAN: Color32 = Color32::from_rgb(0x0B, 0x09, 0x07);
const MOLTEN: Color32 = Color32::from_rgb(0xD6, 0xA6, 0x56);
const IVORY: Color32 = Color32::from_rgb(0xF5, 0xEF, 0xE6);

/// Frames of energy the wave remembers.
const RIBBON: usize = 60;
/// Seconds for the energy to rise to a sound, and to let go of it.
const RISE: f32 = 0.09;
const FALL: f32 = 0.7;
/// Sound this far under full scale, in dB, is darkness.
const FLOOR_DB: f32 = 54.;
/// Under this the picture is at rest.
const CALM: f32 = 0.001;
/// Seconds the hint bar lingers after the mouse last moved, and a toast stays.
const LINGER: f32 = 2.5;
const TOAST: f32 = 4.;
/// Seconds the morph point takes to follow the hand, and keeps its place after letting go.
const GLIDE: f32 = 0.12;
const HOLD: f32 = 0.5;
/// The strip at the bottom that belongs to the hint bar, not to the sculpting hand.
const BAR: f32 = 64.;
const RINGS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StillnessAction {
    TogglePlay,
    ToggleGround,
    ToggleBreath,
    CaptureRemainder,
    Exit,
    /// Hear the Chimera at this morph point while the hand is still moving.
    PreviewChimeraXy(f32, f32),
    /// The hand let go here: one undo step.
    CommitChimeraXy(f32, f32),
    /// A stone falls into the Kala pool at x, y with this velocity.
    DropStone(f32, f32, f32),
}

/// What the stillness is told about the studio each frame.
pub struct StillnessScene<'a> {
    pub title: &'a str,
    pub seconds: f64,
    pub playing: bool,
    pub ground: bool,
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    /// The studio's latest notice; a new one drifts past as a toast.
    pub status: &'a str,
    /// The selected track's Chimera, when it has one.
    pub chimera: Option<ChimeraPad>,
    /// The selected track's Kala pool, when it has one.
    pub kala: Option<KalaPool>,
}

pub struct KalaPool {
    pub snapshot: nada_core::devices::kala::KalaSnapshot,
    /// The law index: 0 cycle, 4 mycelium draw their own threads.
    pub law: u8,
}

pub struct ChimeraPad {
    /// A top left, B top right, C bottom left, D bottom right.
    pub corners: [String; 4],
    pub xy: [f32; 2],
}

pub struct StillnessState {
    /// How loud each side feels, 0 to 1, with inertia.
    energy: [f32; 2],
    /// How far the two sides are apart, 0 to 1.
    width: f32,
    /// The last `RIBBON` frames of energy, newest last.
    ribbon: VecDeque<[f32; 2]>,
    clock: f64,
    breath_turn: f32,
    breath_guide: bool,
    ascent: f32,
    awake: f32,
    hint: f32,
    seen: String,
    toast: f32,
    at: [f32; 2],
    hold: f32,
    /// Where and when the last stone fell, so a dragging hand leaves a smooth trail.
    stone: crate::pool::StoneTrail,
    /// Smoothed 12-neuron Field Attractor Structure↔Chaos tension and Osho pause depth (0..1).
    chaos_pull: f32,
    pause_depth: f32,
}

impl Default for StillnessState {
    fn default() -> Self {
        Self {
            energy: [0.; 2],
            width: 0.,
            ribbon: vec![[0.; 2]; RIBBON].into(),
            clock: 0.,
            breath_turn: 0.,
            breath_guide: false,
            ascent: 0.,
            awake: LINGER,
            hint: 1.,
            seen: String::new(),
            toast: 0.,
            at: [0.5; 2],
            hold: 0.,
            stone: crate::pool::StoneTrail::default(),
            chaos_pull: 0.,
            pause_depth: 0.,
        }
    }
}

impl StillnessState {
    /// Gently absorb the 12-neuron Field Attractor telemetry so the Shesha wave breathes with it.
    pub fn feed_attractor(&mut self, chaos_pull: f32, pause_depth: f32, dt: f32) {
        let dt = if dt.is_finite() {
            dt.clamp(0., 0.25)
        } else {
            0.
        };
        let c = if chaos_pull.is_finite() {
            chaos_pull.clamp(0., 1.)
        } else {
            0.
        };
        let p = if pause_depth.is_finite() {
            pause_depth.clamp(0., 1.)
        } else {
            0.
        };
        self.chaos_pull = toward(self.chaos_pull, c, dt, 0.35);
        self.pause_depth = toward(self.pause_depth, p, dt, 0.45);
    }

    /// Take in the newest master levels and move time on by `dt` seconds.
    pub fn feed(&mut self, peak: [f32; 2], rms: [f32; 2], dt: f32) {
        let dt = if dt.is_finite() {
            dt.clamp(0., 0.25)
        } else {
            0.
        };
        let clean = |level: f32| {
            if level.is_finite() {
                level.abs().min(1.)
            } else {
                0.
            }
        };
        // The body of the sound, with a little of its edge.
        let levels = [0, 1].map(|side| 0.75 * clean(rms[side]) + 0.25 * clean(peak[side]));
        for (energy, level) in self.energy.iter_mut().zip(levels) {
            let heard = ((20. * level.max(1e-6).log10() + FLOOR_DB) / FLOOR_DB).clamp(0., 1.);
            let next = toward(
                *energy,
                heard,
                dt,
                if heard > *energy { RISE } else { FALL },
            );
            *energy = if heard == 0. && next < CALM { 0. } else { next };
        }
        let apart = if self.energy == [0.; 2] {
            0.
        } else {
            (levels[0] - levels[1]).abs() / (levels[0] + levels[1]).max(f32::MIN_POSITIVE)
        };
        let width = toward(self.width, apart, dt, 0.4);
        self.width = if apart == 0. && width < CALM {
            0.
        } else {
            width
        };
        self.ribbon.pop_front();
        self.ribbon.push_back(self.energy);
        self.clock += f64::from(dt);
        self.breath_turn = (self.breath_turn + dt / (7.5 + 2.5 * self.ascent)).fract();
    }

    /// Where a cycle of `seconds` stands, 0 to 1.
    fn turn(&self, seconds: f64) -> f32 {
        (self.clock / seconds).fract() as f32
    }

    /// The energy `age` frames ago, between the two sides by `pan`.
    fn remembered(&self, age: f32, pan: f32) -> f32 {
        let at = |frames: f32| {
            let [left, right] = self.ribbon[RIBBON - 1 - (frames as usize).min(RIBBON - 1)];
            left + (right - left) * pan
        };
        let (near, far) = (at(age.floor()), at(age.ceil()));
        near + (far - near) * age.fract()
    }
}

fn toward(from: f32, to: f32, dt: f32, seconds: f32) -> f32 {
    from + (to - from) * (1. - (-dt / seconds).exp())
}

/// Where the pointer is on the morph pad, clamped to its edges.
pub fn pad_xy(pad: Rect, pointer: Pos2) -> [f32; 2] {
    let at = (pointer - pad.min) / pad.size();
    [at.x, at.y].map(|v| if v.is_finite() { v.clamp(0., 1.) } else { 0.5 })
}

fn clock(seconds: f64) -> String {
    let hundredths = (seconds.max(0.) * 100.).floor() as u64;
    format!(
        "{}:{:02}.{:02}",
        hundredths / 6000,
        hundredths / 100 % 60,
        hundredths % 100
    )
}

/// Paint the stillness over all of `ui` and say what the listener asked for.
#[cfg(test)]
fn draw_stillness(
    ui: &mut Ui,
    state: &mut StillnessState,
    scene: &StillnessScene,
) -> Vec<StillnessAction> {
    draw_stillness_with_info(ui, state, scene, &mut None, true)
}

fn plain_key_tap(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|input| {
        let mut tapped = false;
        input.events.retain(|event| match event {
            egui::Event::Key {
                key: pressed_key,
                modifiers,
                pressed: true,
                repeat,
                ..
            } if *pressed_key == key && modifiers.is_none() => {
                tapped |= !repeat;
                false
            }
            _ => true,
        });
        tapped
    })
}

fn breath_phase(wall_time: f64) -> (f32, &'static str) {
    let t = wall_time.rem_euclid(10.);
    let (progress, cue) = if t < 4. {
        (t / 4., "adem in")
    } else {
        ((10. - t) / 6., "laat los")
    };
    (0.5 - 0.5 * (PI * progress as f32).cos(), cue)
}

fn draw_stillness_with_info(
    ui: &mut Ui,
    state: &mut StillnessState,
    scene: &StillnessScene,
    info: &mut Option<crate::info_view::HoverInfo>,
    keyboard: bool,
) -> Vec<StillnessAction> {
    use StillnessAction::*;
    let mut actions = Vec::new();
    let rect = ui.max_rect();
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    state.feed(scene.peak, scene.rms, dt);
    if keyboard && !ui.ctx().text_edit_focused() {
        for (key, action) in [(Key::D, ToggleGround), (Key::B, ToggleBreath)] {
            if plain_key_tap(ui, key) {
                actions.push(action);
            }
        }
        for (key, action) in [
            (Key::Space, TogglePlay),
            (Key::R, CaptureRemainder),
            (Key::Tab, Exit),
            (Key::Escape, Exit),
        ] {
            if ui.input_mut(|input| {
                (key != Key::Tab || !input.modifiers.shift)
                    && input.consume_key(Modifiers::NONE, key)
            }) {
                actions.push(action);
            }
        }
    }
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0., OBSIDIAN);
    let breath = state.breath_guide.then(|| {
        let (extent, cue) = breath_phase(ui.input(|i| i.time));
        let span = rect.width().min(rect.height());
        painter.circle_stroke(
            rect.center(),
            span * (0.154 + 0.125 * extent),
            Stroke::new(0.9, GOLD.gamma_multiply(0.22 + 0.33 * extent)),
        );
        painter.text(
            pos2(rect.center().x, rect.bottom() - BAR - 26.),
            Align2::CENTER_CENTER,
            cue,
            FontId::proportional(14.),
            GOLD,
        );
        extent
    });
    paint_shesha(&painter, rect, state, breath);

    // Without keyboard focus, so Tab and Space stay ours. Keep the bottom hint
    // strip strictly outside the hand interaction rect so clicking buttons never
    // drops a stone or drags the Chimera pad.
    let hand_rect = rect.with_max_y((rect.bottom() - BAR).max(rect.top()));
    let hand = ui.interact(
        hand_rect,
        ui.scope_id().with("stillness"),
        Sense::DRAG | Sense::CLICK,
    );
    let area = Rect::from_center_size(
        rect.center(),
        Vec2::splat(rect.width().min(rect.height()) * 0.62),
    );
    if let Some(pool) = &scene.kala {
        // Anywhere the hand falls above the hint bar, a stone falls in the pool beneath it.
        if hand_rect.height() > 0.
            && let Some((xy, velocity)) = crate::pool::stone(&hand, area, &mut state.stone)
        {
            actions.push(DropStone(xy[0], xy[1], velocity));
        }
        crate::pool::paint(&painter, area, &pool.snapshot, pool.law, 0.85);
    }
    if let Some(pad) = &scene.chimera {
        if hand_rect.height() > 0.
            && hand.dragged()
            && let Some(pointer) = hand.interact_pointer_pos()
        {
            let to = pad_xy(area, pointer);
            state.at = [0, 1].map(|i| toward(state.at[i], to[i], dt, GLIDE));
            state.hold = HOLD;
            actions.push(PreviewChimeraXy(state.at[0], state.at[1]));
        } else if hand_rect.height() > 0. && hand.drag_stopped() {
            actions.push(CommitChimeraXy(state.at[0], state.at[1]));
        } else if state.hold > 0. {
            // The saved point is on its way back to us.
            state.hold -= dt;
        } else {
            state.at = pad.xy;
        }
        paint_pad(&painter, area, pad, state.at, hand.dragged());
    }

    let stirred = !hand.dragged() && ui.input(|i| i.pointer.is_moving());
    state.awake = if stirred {
        LINGER
    } else {
        (state.awake - dt).max(0.)
    };
    let awake = state.awake > 0.;
    state.hint = if awake {
        toward(state.hint, 1., dt, 0.15)
    } else {
        toward(state.hint, 0.07, dt, 0.8)
    };

    if scene.status != state.seen {
        state.seen = scene.status.to_owned();
        state.toast = TOAST;
    }
    if state.toast > 0. {
        let glow = (state.toast / 0.8).min((TOAST - state.toast) / 0.3).min(1.);
        // A whisper: only the notice itself, not the advice after it.
        let whisper = state.seen.split('·').next().unwrap_or_default();
        painter.text(
            pos2(rect.center().x, rect.bottom() - 66.),
            Align2::CENTER_CENTER,
            whisper.trim_end(),
            FontId::proportional(13.),
            MOLTEN.gamma_multiply(0.85 * glow),
        );
        state.toast -= dt;
    }

    let ink = |text: String, size: f32| {
        painter.layout_no_wrap(text, FontId::proportional(size), Color32::PLACEHOLDER)
    };
    let about = ink(format!("{}   {}", scene.title, clock(scene.seconds)), 13.);
    let ghosts = [
        (
            if scene.playing { "Pauze" } else { "Speel" },
            "Spatie",
            TogglePlay,
            None,
        ),
        ("Bewaar naklank", "R", CaptureRemainder, None),
        ("Grondtoon", "D", ToggleGround, Some(scene.ground)),
        ("Ademritme", "B", ToggleBreath, Some(state.breath_guide)),
        ("Terug", "Tab", Exit, None),
    ]
    .map(|(name, key, action, selected)| {
        (
            ink(name.into(), 13.),
            ink(key.into(), 11.),
            action,
            selected,
        )
    });
    let (gap, key_gap) = (30., 7.);
    let width = about.size().x
        + ghosts
            .iter()
            .map(|(name, key, _, selected)| {
                gap + name.size().x
                    + key_gap
                    + key.size().x
                    + if selected.is_some() { 13. } else { 0. }
            })
            .sum::<f32>();
    let middle = rect.bottom() - 32.;
    let mut x = rect.center().x - width / 2.;
    let write = |x: &mut f32, galley: std::sync::Arc<egui::Galley>, color: Color32| {
        let size = galley.size();
        painter.galley(
            pos2(*x, middle - size.y / 2.),
            galley,
            color.gamma_multiply(state.hint),
        );
        *x += size.x;
    };
    write(&mut x, about, IVORY.gamma_multiply(0.7));
    for (i, (name, key, action, selected)) in ghosts.into_iter().enumerate() {
        x += gap;
        let size = vec2(
            name.size().x + key_gap + key.size().x + if selected.is_some() { 13. } else { 0. },
            30.,
        );
        let mut ghost = ui.interact(
            Rect::from_min_size(pos2(x - 8., middle - 15.), size + vec2(16., 0.)),
            ui.scope_id().with(("stillness", i)),
            Sense::CLICK,
        );
        let ground_blocked = action == ToggleGround && scene.playing;
        if ground_blocked {
            ghost = ghost.on_hover_text(crate::voice_mic::GROUND_PAUSE_HINT);
        } else if awake {
            ghost = ghost.on_hover_cursor(CursorIcon::PointingHand);
        }
        let (title, body, tip) = match action {
            TogglePlay => (
                if scene.playing { "Pauze" } else { "Speel" },
                "Luister naar hoe de klank zich ontvouwt in de ruimte.",
                "Spatie",
            ),
            CaptureRemainder => (
                "Bewaar laatste 4 s geluid",
                "Zet wat je zojuist hoorde als nieuwe klank in je stuk.",
                "R",
            ),
            ToggleGround => (
                "Grondtoon",
                if ground_blocked {
                    crate::voice_mic::GROUND_PAUSE_HINT
                } else {
                    "Luister naar vier snaren die samen rond de grondtoon ademen."
                },
                "D",
            ),
            ToggleBreath => (
                "Ademritme",
                "Adem vier tellen in en laat zes tellen los met de gouden ring.",
                "B",
            ),
            _ => ("Terug", "Keer terug naar de weergave van je stuk.", "Tab"),
        };
        crate::info_view::HoverInfo::record(info, &ghost, title, body, Some(tip));
        if ghost.clicked() {
            actions.push(action);
        }
        let lit = ghost.hovered() && !ground_blocked;
        if let Some(selected) = selected {
            ghost.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, !ground_blocked, selected, title)
            });
            if awake || lit || (action == ToggleGround && selected) {
                let pill = ghost.rect.shrink2(vec2(0., 4.));
                let glow = if selected {
                    crate::theme::GOLD
                } else {
                    crate::theme::MUTED
                };
                let travel = crate::theme::paint_tactile_keycap(
                    ui,
                    pill,
                    ghost.id,
                    9.,
                    selected,
                    lit,
                    !ground_blocked && ghost.is_pointer_button_down_on(),
                    !ground_blocked && ghost.clicked(),
                    glow,
                );
                let led = pos2(x + 2., middle + travel);
                painter.circle_filled(
                    led,
                    4.4,
                    glow.gamma_multiply(if selected { 0.24 } else { 0.10 }),
                );
                painter.circle_filled(led, 2.1, glow);
            }
            x += 13.;
        }
        write(
            &mut x,
            name,
            if ground_blocked {
                IVORY.gamma_multiply(0.39)
            } else if lit {
                MOLTEN
            } else {
                IVORY.gamma_multiply(0.55)
            },
        );
        x += key_gap;
        write(
            &mut x,
            key,
            MOLTEN.gamma_multiply(if lit { 0.8 } else { 0.4 }),
        );
    }
    if actions.contains(&Exit) {
        ui.ctx().set_cursor_icon(CursorIcon::Default);
    } else if !awake
        && !ui.input(|i| {
            i.pointer
                .hover_pos()
                .is_some_and(|p| p.y > rect.bottom() - BAR)
        })
    {
        ui.ctx().set_cursor_icon(CursorIcon::None);
    }
    actions
}

/// The rings, the serpent wave and the halo. In silence only a breath of them stays.
fn paint_shesha(painter: &Painter, rect: Rect, state: &StillnessState, breath: Option<f32>) {
    let center = rect.center();
    let span = rect.width().min(rect.height());
    let energy = (state.energy[0] + state.energy[1]) / 2.;
    let breath = breath.unwrap_or_else(|| 0.5 + 0.5 * (TAU * state.breath_turn).sin());
    let chaos = state.chaos_pull;
    let stillness_breath = state.pause_depth;
    // The rings open sideways with stereo energy and widen when the music pauses.
    let spread = vec2(1. + 0.5 * state.width + 0.14 * stillness_breath, 1.);

    if energy > 0. || stillness_breath > 0.05 {
        let halo_a = (energy * (0.10 + 0.03 * breath) + stillness_breath * 0.04).min(0.18);
        painter.add(halo(
            center,
            spread * span * (0.26 + 0.1 * energy + 0.06 * stillness_breath),
            MOLTEN.gamma_multiply(halo_a),
        ));
    }
    for ring in 0..RINGS {
        let travel = (state.turn(12.) + ring as f32 / RINGS as f32).fract();
        let radius = span * (0.05 + 0.43 * travel) * (1. + 0.05 * energy);
        let glow = (PI * travel).sin() * (0.05 + 0.03 * breath + 0.45 * energy);
        painter.add(Shape::ellipse_stroke(
            center,
            spread * radius,
            Stroke::new(1. + energy, MOLTEN.gamma_multiply(glow)),
        ));
    }

    // The newest energy lives at the centre and travels outward: left ear left, right ear right.
    // When the 12-neuron Echo-State Attractor wakes chaos, a subtle 3rd harmonic ripple enters.
    let (flow, drift) = (state.turn(9.), state.turn(14.));
    let serpent = |lag: f32, scale: f32| -> Vec<Pos2> {
        const POINTS: usize = 180;
        (0..=POINTS)
            .map(|i| {
                let u = i as f32 / POINTS as f32 * 2. - 1.;
                let pan = (u / 0.3 + 0.5).clamp(0., 1.);
                let heard = state.remembered(u.abs() * (RIBBON - 1) as f32, pan);
                let swell = (1. - u * u).powf(1.5) * (0.05 + 0.95 * heard);
                let wave = 0.7 * (TAU * (1.3 * u - flow) + lag).sin()
                    + 0.3 * (TAU * (2.9 * u + drift) - lag).sin()
                    + 0.22 * chaos * (TAU * (5.1 * u - flow * 1.7) + lag * 1.4).sin();
                center + vec2(u * rect.width() * 0.42, scale * swell * wave * span * 0.11)
            })
            .collect()
    };
    let gold = serpent(0., 1.);
    for (points, width, color, glow) in [
        (gold.clone(), 5., MOLTEN, 0.04 + 0.10 * energy),
        (serpent(0.9, 0.6), 1., IVORY, 0.05 + 0.35 * energy),
        (gold, 1.6, MOLTEN, 0.16 + 0.74 * energy),
    ] {
        painter.add(Shape::line(
            points,
            Stroke::new(width, color.gamma_multiply(glow)),
        ));
    }
    painter.circle_filled(
        center,
        1.6 + 1.6 * energy,
        IVORY.gamma_multiply(0.18 + 0.6 * energy),
    );
}

/// A soft light that is `color` in the middle and nothing at `radius`.
fn halo(center: Pos2, radius: Vec2, color: Color32) -> Shape {
    const SPOKES: u32 = 48;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for spoke in 0..SPOKES {
        let angle = TAU * spoke as f32 / SPOKES as f32;
        let out = vec2(angle.cos() * radius.x, angle.sin() * radius.y);
        mesh.colored_vertex(center + out * 0.45, color.gamma_multiply(0.4));
        mesh.colored_vertex(center + out, Color32::TRANSPARENT);
        let (inner, outer) = (1 + 2 * spoke, 2 + 2 * spoke);
        let (next_inner, next_outer) = (
            1 + 2 * ((spoke + 1) % SPOKES),
            2 + 2 * ((spoke + 1) % SPOKES),
        );
        mesh.add_triangle(0, inner, next_inner);
        mesh.add_triangle(inner, outer, next_outer);
        mesh.add_triangle(inner, next_outer, next_inner);
    }
    Shape::mesh(mesh)
}

/// A faint ring with the four corner names around it and the morph point inside.
fn paint_pad(painter: &Painter, area: Rect, pad: &ChimeraPad, at: [f32; 2], held: bool) {
    let presence = if held { 1. } else { 0.6 };
    painter.circle_stroke(
        area.center(),
        area.width() / 2.,
        Stroke::new(1., MOLTEN.gamma_multiply(0.14 * presence)),
    );
    let corners = [
        (area.left_top(), Align2::LEFT_TOP),
        (area.right_top(), Align2::RIGHT_TOP),
        (area.left_bottom(), Align2::LEFT_BOTTOM),
        (area.right_bottom(), Align2::RIGHT_BOTTOM),
    ];
    for (i, (corner, align)) in corners.into_iter().enumerate() {
        let near = 1.
            - (at[0] - (i % 2) as f32)
                .abs()
                .max((at[1] - (i / 2) as f32).abs());
        painter.text(
            corner,
            align,
            &pad.corners[i],
            FontId::proportional(13.),
            IVORY.gamma_multiply(presence * (0.2 + 0.6 * near.clamp(0., 1.))),
        );
    }
    let point = area.min + vec2(at[0], at[1]) * area.size();
    for (radius, glow) in [(15., 0.05), (8., 0.11)] {
        painter.circle_filled(point, radius, MOLTEN.gamma_multiply(glow * presence));
    }
    painter.circle_filled(point, 3., IVORY.gamma_multiply(0.9 * presence));
}

/// The transport's door into the stillness: a small crescent moon.
pub(crate) fn moon_button(ui: &mut Ui, enabled: bool) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let response = ui.add(Keycap::new("").min_size(vec2(26., 25.)));
        let (center, shade) = (
            response.rect.center(),
            ui.style().interact(&response).weak_bg_fill,
        );
        ui.painter().circle_filled(center, 5.5, GOLD);
        ui.painter()
            .circle_filled(center + vec2(2.6, -1.6), 4.7, shade);
        response.on_hover_text("Stilte · Tab")
    })
    .inner
}

impl Studio {
    pub(crate) fn enter_stillness(&mut self) {
        if self.doc.is_none() || self.voice_mic.busy() {
            return;
        }
        self.cancel_gestures();
        self.stillness = true;
        self.stillness_state = StillnessState {
            seen: self.status.clone(),
            ..Default::default()
        };
    }

    /// If Stillness draws the frame, return the top of its bottom bar.
    pub(crate) fn stillness_frame(&mut self, ui: &mut Ui) -> Option<f32> {
        let ctx = ui.ctx().clone();
        let Some(doc) = self.doc.clone() else {
            if self.stillness {
                self.stillness = false;
                ctx.set_cursor_icon(CursorIcon::Default);
            }
            return None;
        };
        if !self.stillness {
            return None;
        }
        let ear_bar = egui::Panel::bottom("stillness_ear")
            .exact_size(39.)
            .show_separator_line(false)
            .frame(crate::theme::frame(OBSIDIAN, 16, 7))
            .show(ui, |ui| self.ear_strip(ui));
        let (track, device) = match &self.track {
            Some(Channel::Track(name)) => doc
                .project
                .tracks
                .get(name)
                .and_then(|track| track.instrument.as_ref())
                .map(|device| (name.clone(), device)),
            _ => None,
        }
        .unzip();
        let chimera = device
            .filter(|device| device.kind == "chimera")
            .map(chimera_pad);
        let kala = device
            .filter(|device| device.kind == "kala")
            .map(|device| KalaPool {
                snapshot: self
                    .position
                    .kala
                    .as_deref()
                    .copied()
                    .unwrap_or_else(crate::pool::resting),
                law: knob(device, "law") as u8,
            });
        let title = crate::title(&doc);
        let dt = ctx.input(|i| i.stable_dt);
        self.stillness_state.feed_attractor(
            self.position.field.chaos_pull,
            self.position.field.pause_depth,
            dt,
        );
        let ascent = doc.project.ascent.unwrap_or(0.);
        let movement = if doc.project.tide.is_empty() || doc.project.ascent.is_none() {
            ascent
        } else {
            0.76 * ascent + 0.24 * doc.project.tide_at_beat(self.position.beat)
        };
        self.stillness_state.ascent = toward(self.stillness_state.ascent, movement as f32, dt, 0.8);
        let ground = self.grondtoon_active();
        let anchor = self.grondtoon_level();
        let scene = StillnessScene {
            title: &title,
            seconds: self.position.beat * 60. / doc.project.tempo_bpm,
            playing: self.running,
            ground,
            peak: self.position.master.map(|sample| sample.max(anchor)),
            rms: self
                .position
                .rms
                .first()
                .copied()
                .unwrap_or_default()
                .map(|sample| sample.max(anchor * 0.55)),
            status: &self.status,
            chimera,
            kala,
        };
        let escaped = ctx.input(|i| i.key_pressed(Key::Escape) && !i.modifiers.any());
        let keyboard = self.workspace_keys(&ctx) && !self.voice_mic.busy();
        let actions = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(OBSIDIAN))
            .show(ui, |ui| {
                draw_stillness_with_info(
                    ui,
                    &mut self.stillness_state,
                    &scene,
                    &mut self.hover_info,
                    keyboard,
                )
            })
            .inner;
        for action in actions {
            match (action, &track) {
                (StillnessAction::TogglePlay, _) => self.play(!self.running),
                (StillnessAction::ToggleGround, _) => {
                    if self.running {
                        self.stillness_state.seen.clear();
                    }
                    self.toggle_grondtoon();
                }
                (StillnessAction::ToggleBreath, _) => {
                    self.stillness_state.breath_guide = !self.stillness_state.breath_guide;
                }
                (StillnessAction::CaptureRemainder, _) => {
                    self.audio(AudioCommand::CaptureRemainder(4.0));
                }
                (StillnessAction::Exit, _) => {
                    if escaped {
                        self.panic_silence();
                    } else {
                        self.cancel_gestures();
                    }
                    self.stillness = false;
                    ctx.set_cursor_icon(CursorIcon::Default);
                    ctx.request_repaint();
                }
                (StillnessAction::PreviewChimeraXy(x, y), Some(track)) => {
                    self.preview(&doc, || morphed(&doc.project, track, [x, y]));
                }
                (StillnessAction::CommitChimeraXy(x, y), Some(track)) => {
                    self.edit(&doc, morphed(&doc.project, track, [x, y]));
                }
                (StillnessAction::DropStone(x, y, velocity), Some(track)) => {
                    self.audio(AudioCommand::DropStone(track.clone(), x, y, velocity));
                }
                _ => {}
            }
        }
        if self.stillness {
            // The computer keyboard still plays the selected instrument.
            self.shortcuts(&ctx);
            // Keep the wave and optional breath cue moving between input events.
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        Some(ear_bar.response.rect.top())
    }
}

/// A knob of `device`, its default when unset.
fn knob(device: &Device, key: &str) -> f64 {
    nada_core::devices::spec(&device.kind)
        .and_then(|spec| spec.params.iter().find(|p| p.name == key))
        .map_or(0.5, |param| {
            device
                .params
                .get(key)
                .and_then(|setting| setting.value(param).ok())
                .unwrap_or(param.default)
        })
}

fn chimera_pad(device: &Device) -> ChimeraPad {
    use nada_core::devices::chimera::{Archetype, DEFAULT_CORNERS};
    ChimeraPad {
        corners: std::array::from_fn(|i| match device.corners.get(i) {
            Some(name) => Archetype::from_key(name).map_or_else(
                || name.clone(),
                |a| crate::display_nl::material_name(a).into(),
            ),
            None => crate::display_nl::material_name(DEFAULT_CORNERS[i]).into(),
        }),
        xy: ["morph_x", "morph_y"].map(|key| knob(device, key) as f32),
    }
}

/// The project with `track`'s Chimera morphed to `xy`.
fn morphed(project: &Project, track: &str, xy: [f32; 2]) -> Project {
    let mut project = project.clone();
    if let Some(device) = project
        .tracks
        .get_mut(track)
        .and_then(|t| t.instrument.as_mut())
    {
        for (key, value) in ["morph_x", "morph_y"].into_iter().zip(xy) {
            let value = (f64::from(value) * 1000.).round() / 1000.;
            if value != knob(device, key) {
                device.params.insert(key.into(), Setting::Number(value));
            }
        }
    }
    project
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, PointerButton, RawInput};

    fn scene(level: f32, chimera: bool) -> StillnessScene<'static> {
        StillnessScene {
            title: "song",
            seconds: 14.2,
            playing: level > 0.,
            ground: false,
            peak: [level, level * 0.6],
            rms: [level * 0.5, level * 0.3],
            status: "",
            chimera: chimera.then(|| ChimeraPad {
                corners: ["Bowed Glass", "Throat Choir", "rain", "Vapor Brass"].map(String::from),
                xy: [0.5, 0.5],
            }),
            kala: None,
        }
    }

    /// Draw headless frames, one per batch of events, and gather what was asked for.
    fn frames(
        state: &mut StillnessState,
        scene: &StillnessScene,
        events: Vec<Vec<Event>>,
    ) -> (Vec<StillnessAction>, usize) {
        let ctx = egui::Context::default();
        let (mut actions, mut shapes) = (Vec::new(), 0);
        for events in events {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                actions.extend(draw_stillness(ui, state, scene));
            });
            shapes = output.shapes.len();
            output.textures_delta.clear();
        }
        (actions, shapes)
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn energy_follows_sound_with_inertia_and_settles_to_zero_in_silence() {
        let mut state = StillnessState::default();
        state.feed([0.9, 0.2], [0.5, 0.1], 1. / 60.);
        let first = state.energy;
        assert!(first[0] > 0. && first[0] < 0.5, "a sound rises, not jumps");
        for _ in 0..120 {
            state.feed([0.9, 0.2], [0.5, 0.1], 1. / 60.);
        }
        assert!(state.energy[0] > first[0] && state.energy[0] > state.energy[1]);
        assert!(state.width > 0.3, "one side louder opens the rings");
        assert_eq!(state.ribbon.len(), RIBBON);

        for wild in [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e30, -3.] {
            state.feed([wild, 0.5], [0.5, wild], wild);
            state.feed([wild; 2], [wild; 2], 1. / 60.);
        }
        let finite = |s: &StillnessState| {
            s.width.is_finite() && s.ribbon.iter().flatten().all(|e| (0. ..=1.).contains(e))
        };
        assert!(finite(&state));

        state.feed([0.; 2], [0.; 2], 1. / 60.);
        assert!(state.energy[0] > 0.5, "silence fades, not cuts");
        for _ in 0..600 {
            state.feed([0.; 2], [0.; 2], 1. / 60.);
        }
        assert!(finite(&state));
        assert_eq!(state.energy, [0.; 2]);
        assert_eq!(state.width, 0.);
        assert!(state.ribbon.iter().all(|e| *e == [0.; 2]));
    }

    #[test]
    fn the_pad_maps_the_pointer_and_clamps_it_to_its_edges() {
        let pad = Rect::from_min_size(pos2(100., 50.), vec2(400., 200.));
        assert_eq!(pad_xy(pad, pos2(100., 50.)), [0., 0.]);
        assert_eq!(pad_xy(pad, pos2(500., 250.)), [1., 1.]);
        assert_eq!(pad_xy(pad, pos2(200., 200.)), [0.25, 0.75]);
        assert_eq!(pad_xy(pad, pos2(-900., 9000.)), [0., 1.]);
        assert_eq!(pad_xy(pad, pos2(f32::NAN, 150.)), [0.5, 0.5]);
        assert_eq!(pad_xy(Rect::ZERO, pos2(3., 4.)), [0.5, 0.5]);
    }

    #[test]
    fn the_clock_reads_minutes_seconds_and_hundredths() {
        assert_eq!(clock(14.2), "0:14.20");
        assert_eq!(clock(119.999), "1:59.99");
        assert_eq!(clock(-1.), "0:00.00");
    }

    #[test]
    fn breath_phase_has_smooth_turns_and_a_ten_second_period() {
        assert_eq!(breath_phase(0.), (0., "adem in"));
        assert_eq!(breath_phase(4.), (1., "laat los"));
        assert_eq!(breath_phase(12.), breath_phase(2.));
        for time in [2., 7.] {
            assert!((breath_phase(time).0 - 0.5).abs() < 1e-6);
        }
        for (turn, extent) in [(0., 0.), (4., 1.), (10., 0.)] {
            for step in [-0.01, 0.01] {
                assert!((breath_phase(turn + step).0 - extent).abs() < 0.00002);
            }
        }
    }

    #[test]
    fn it_draws_silent_and_sounding_with_and_without_a_chimera() {
        for level in [0., 0.8, f32::NAN] {
            for chimera in [false, true] {
                let mut state = StillnessState::default();
                let (actions, shapes) =
                    frames(&mut state, &scene(level, chimera), vec![Vec::new(); 8]);
                assert!(actions.is_empty());
                assert!(shapes > 8, "{shapes} shapes at level {level}");
            }
        }
    }

    #[test]
    fn keys_and_ghost_buttons_ask_without_leaving() {
        let mut state = StillnessState::default();
        let (actions, _) = frames(
            &mut state,
            &scene(0.5, false),
            vec![
                vec![key(Key::Space)],
                vec![key(Key::R)],
                vec![key(Key::D)],
                vec![Event::Key {
                    key: Key::D,
                    physical_key: None,
                    modifiers: Modifiers::NONE,
                    pressed: true,
                    repeat: true,
                }],
                vec![key(Key::Tab)],
                vec![key(Key::Escape)],
            ],
        );
        use StillnessAction::*;
        assert_eq!(
            actions,
            [TogglePlay, CaptureRemainder, ToggleGround, Exit, Exit]
        );

        // The last ghost button, right of the centre on the hint bar, is Return.
        let mut found = None;
        for x in (600..1100).step_by(10) {
            let at = pos2(x as f32, 768.);
            let (actions, _) = frames(
                &mut StillnessState::default(),
                &scene(0., false),
                vec![
                    vec![Event::PointerMoved(at)],
                    vec![button(at, true)],
                    vec![button(at, false)],
                    vec![],
                ],
            );
            if let Some(action) = actions.last() {
                found = Some(*action);
            }
        }
        assert_eq!(found, Some(Exit));
    }

    #[test]
    fn a_click_anywhere_drops_a_stone_into_the_kala_pool() {
        let pool = || StillnessScene {
            kala: Some(KalaPool {
                snapshot: crate::pool::resting(),
                law: 4,
            }),
            ..scene(0.2, false)
        };
        let tap = |at: Pos2| {
            frames(
                &mut StillnessState::default(),
                &pool(),
                vec![
                    vec![Event::PointerMoved(at)],
                    vec![button(at, true)],
                    vec![button(at, false)],
                    vec![],
                ],
            )
            .0
        };
        use StillnessAction::*;
        assert_eq!(tap(pos2(600., 400.)), [DropStone(0.5, 0.5, 0.9)]);
        // Outside the pool the stone lands on its nearest edge.
        assert_eq!(tap(pos2(20., 20.)), [DropStone(0., 0., 0.9)]);
        // Without a Kala a click asks for nothing.
        let at = pos2(600., 400.);
        let (none, _) = frames(
            &mut StillnessState::default(),
            &scene(0.2, false),
            vec![
                vec![Event::PointerMoved(at)],
                vec![button(at, true)],
                vec![button(at, false)],
            ],
        );
        assert!(none.is_empty());
    }

    #[test]
    fn a_drag_previews_the_chimera_and_commits_once_on_release() {
        let mut state = StillnessState::default();
        let (from, to) = (pos2(600., 400.), pos2(40., 30.));
        let mut events = vec![vec![Event::PointerMoved(from)], vec![button(from, true)]];
        events.extend(vec![vec![Event::PointerMoved(to)]; 90]);
        events.extend([vec![button(to, false)], vec![], vec![]]);
        let (actions, _) = frames(&mut state, &scene(0.3, true), events);

        use StillnessAction::*;
        let commits: Vec<_> = actions
            .iter()
            .filter(|a| matches!(a, CommitChimeraXy(..)))
            .collect();
        assert_eq!(commits.len(), 1, "one undo step");
        assert_eq!(actions.last(), commits.last().copied());
        let previews: Vec<[f32; 2]> = actions
            .iter()
            .filter_map(|a| match a {
                PreviewChimeraXy(x, y) => Some([*x, *y]),
                _ => None,
            })
            .collect();
        assert!(previews.len() > 60);
        // It glides from the saved point to the top left corner, far outside the pad.
        assert!(previews[1][0] < 0.5 && previews[1][0] > 0.2);
        assert!(previews.windows(2).all(|w| w[1][0] <= w[0][0]));
        let [x, y] = *previews.last().unwrap();
        assert!(x < 0.001 && y < 0.001 && x >= 0. && y >= 0.);
        assert_eq!(*commits[0], CommitChimeraXy(x, y));

        // Without a Chimera the same drag asks for nothing.
        let mut events = vec![vec![Event::PointerMoved(from)], vec![button(from, true)]];
        events.extend([vec![Event::PointerMoved(to)], vec![button(to, false)]]);
        let (actions, _) = frames(&mut StillnessState::default(), &scene(0.3, false), events);
        assert!(actions.is_empty());
    }

    #[test]
    fn a_morph_writes_only_what_changed() {
        let mut project = Project::default();
        let device = Device {
            kind: "chimera".into(),
            ..Device::default()
        };
        let track = crate::model::add_track(&mut project, "chimera", Some(device));
        assert_eq!(morphed(&project, &track, [0.5, 0.5]), project);
        let moved = morphed(&project, &track, [0.12345, 0.5]);
        let device = moved.tracks[&track].instrument.as_ref().unwrap();
        assert_eq!(device.params["morph_x"], Setting::Number(0.123));
        assert!(!device.params.contains_key("morph_y"));
        assert_eq!(chimera_pad(device).xy, [0.123, 0.5]);
        assert_eq!(chimera_pad(device).corners[0], "Bowed Glass");
        assert_eq!(morphed(&project, "nobody", [0., 0.]), project);
    }

    #[test]
    fn clicking_hint_bar_buttons_never_drops_stones_or_morphs_chimera() {
        let kala_scene = StillnessScene {
            kala: Some(KalaPool {
                snapshot: crate::pool::resting(),
                law: 0,
            }),
            ..scene(0.2, false)
        };
        let chimera_scene = scene(0.2, true);
        let mut saw_kala_button = false;
        let mut saw_chimera_button = false;
        for x in (400..1050).step_by(12) {
            let at = pos2(x as f32, 768.);
            let events = || {
                vec![
                    vec![Event::PointerMoved(at)],
                    vec![button(at, true)],
                    vec![button(at, false)],
                    vec![],
                ]
            };
            let (kala_actions, _) = frames(&mut StillnessState::default(), &kala_scene, events());
            assert!(
                !kala_actions
                    .iter()
                    .any(|a| matches!(a, StillnessAction::DropStone(..))),
                "hint bar click at x={x} leaked DropStone: {kala_actions:?}"
            );
            saw_kala_button |= !kala_actions.is_empty();

            let (chimera_actions, _) =
                frames(&mut StillnessState::default(), &chimera_scene, events());
            assert!(
                !chimera_actions.iter().any(|a| matches!(
                    a,
                    StillnessAction::PreviewChimeraXy(..) | StillnessAction::CommitChimeraXy(..)
                )),
                "hint bar click at x={x} leaked Chimera drag: {chimera_actions:?}"
            );
            saw_chimera_button |= !chimera_actions.is_empty();
        }
        assert!(saw_kala_button && saw_chimera_button);
    }

    #[test]
    fn exiting_stillness_restores_cursor_visibility_when_hidden() {
        let ctx = egui::Context::default();
        let mut state = StillnessState {
            awake: 0.0,
            ..Default::default()
        };
        let s = scene(0.0, false);
        let run = |events: Vec<Event>, state: &mut StillnessState| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
                events,
                ..Default::default()
            };
            let mut actions = Vec::new();
            let mut out = ctx.run_ui(input, |ui| {
                actions = draw_stillness(ui, state, &s);
            });
            out.textures_delta.clear();
            (actions, out.platform_output.cursor_icon)
        };
        let (_, hidden_icon) = run(Vec::new(), &mut state);
        assert_eq!(hidden_icon, CursorIcon::None);
        let (actions, restored_icon) = run(vec![key(Key::Tab)], &mut state);
        assert_eq!(actions, [StillnessAction::Exit]);
        assert_eq!(restored_icon, CursorIcon::Default);
    }
}
