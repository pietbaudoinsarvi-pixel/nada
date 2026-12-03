//! Rack cards for Chimera, Kala, NeuralAmp and the experimental effects.
use super::*;
use crate::panels::SoundDrag;
use nada_core::devices::{
    chimera::{Archetype, ChimeraEngine, DEFAULT_CORNERS},
    chimera_params,
    neural_amp::{self, NeuralAmpProcessor, RigEntry},
    neural_amp_params,
};
use std::borrow::Cow;

const LETTERS: [&str; 4] = ["A", "B", "C", "D"];

/// A preview engine for the pad and spectrum, rebuilt only when the corners change.
type ChimeraPreview = Arc<([String; 4], ChimeraEngine)>;
/// A prepared amp for the transfer curve, rebuilt only when the models change.
type AmpPreview = Arc<([String; 2], NeuralAmpProcessor)>;

impl Studio {
    pub(super) fn causal_card(
        &mut self,
        ui: &mut Ui,
        channel: &Channel,
        slot: Option<usize>,
        kind: &str,
    ) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 58.), Sense::click());
        let probe = self.rack_probe(channel, slot, kind);
        info_view::glass::paint(ui.painter(), rect, kind, probe.as_ref(), true);
        self.rack_lens_hover(&response, channel, slot, kind, &pretty(kind), true);
    }

    pub(super) fn tanpura_display<'a>(
        &mut self,
        ui: &mut Ui,
        channel: &Channel,
        d: &'a Device,
    ) -> Cow<'a, Device> {
        let shown = self.device_with_drag(channel, "instrument", d);
        let probe = self
            .device_probe(channel, None, "tanpura")
            .copied()
            .unwrap_or_default();
        let [cycle, string, breath, bloom, ..] = probe.state;
        let energy = probe.trace[15][1].max(0.).sqrt().min(1.);
        let selected = (string * 3.).round() as usize;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 60.), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 6., PANEL);
        paint_brushed_surface(ui, rect, 6., 0.9, false);
        p.rect_stroke(
            rect,
            6.,
            Stroke::new(1., STEEL_SPECULAR.gamma_multiply(0.37)),
            StrokeKind::Inside,
        );
        let slot = rect.shrink(5.);
        p.rect_filled(slot, 3., OBSIDIAN);
        let left = slot.left() + 17.;
        let right = slot.right() - 17.;
        for (i, onset) in [0., 0.22, 0.44, 0.68].into_iter().enumerate() {
            let tint = if selected == i { NEON } else { MUTED };
            let y = slot.top() + 7. + i as f32 * (slot.height() - 14.) / 3.;
            let age = (cycle - onset).rem_euclid(1.);
            let pulse = if selected == i { 1. } else { 0.38 } * (-6. * age).exp() * energy;
            let wave: Vec<_> = (0..=48)
                .map(|step| {
                    let x = step as f32 / 48.;
                    let sin = |angle: f32| (angle * std::f32::consts::TAU).sin();
                    let displacement =
                        (sin(2. * x - breath) + bloom * 0.35 * sin(7. * x + cycle)) * sin(0.5 * x);
                    pos2(egui::lerp(left..=right, x), y + displacement * 5.0 * pulse)
                })
                .collect();
            p.add(egui::Shape::line(
                wave.clone(),
                Stroke::new(3.8, tint.gamma_multiply(0.16 + 0.24 * pulse)),
            ));
            p.add(egui::Shape::line(
                wave,
                Stroke::new(1., tint.gamma_multiply(0.73 + 0.27 * pulse)),
            ));
            for x in [left, right] {
                p.circle(
                    pos2(x, y),
                    2.8,
                    PANEL,
                    Stroke::new(0.8, STEEL_SPECULAR.gamma_multiply(0.55)),
                );
                p.circle_filled(pos2(x, y), 1.2, tint);
            }
        }
        let glow = pos2(right - 9., slot.center().y);
        p.circle_filled(
            glow,
            11.,
            NEON.gamma_multiply((0.08 + 0.32 * energy) * bloom),
        );
        self.rack_lens_hover(&response, channel, None, "tanpura", "Grondtoon", true);
        response.on_hover_text("Vier snaren klinken om de beurt. Brug-glans opent de boventonen wanneer de snaar uitklinkt.");

        shown
    }

    /// The XY morph pad, the corner pickers and the harmonic spectrum.
    /// Returns the device as it looks during a pad or knob drag.
    pub(super) fn chimera_display<'a>(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        d: &'a Device,
    ) -> Cow<'a, Device> {
        let mut shown = self.device_with_drag(channel, "instrument", d);
        let corners = corner_names(d);
        ui.add_space(4.);
        ui.horizontal_top(|ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(170., 150.), Sense::click_and_drag());
            let field = rect.shrink(21.);
            crate::spotlight(ui,crate::SpotlightTarget::MorphPad,field);
            let at = |pointer: Pos2| {
                let x = ((pointer.x - field.left()) / field.width()).clamp(0., 1.);
                let y = ((pointer.y - field.top()) / field.height()).clamp(0., 1.);
                [x, y].map(|v| (f64::from(v) * 1000.).round() / 1000.)
            };
            let pointer = ui.ctx().pointer_latest_pos();
            let place = |shown: &mut Cow<'_, Device>, pointer: Pos2| {
                let [x, y] = at(pointer);
                write_visual_param(shown.to_mut(), "morph_x", x);
                write_visual_param(shown.to_mut(), "morph_y", y);
            };
            let start_id=response.id.with("morph anchor");
            if response.drag_started() {
                let base=field.min+vec2(param_value(d,"morph_x") as f32 *field.width(),param_value(d,"morph_y") as f32*field.height());
                let anchor=ui.input(|i|if i.modifiers.shift {base} else{i.pointer.press_origin().unwrap_or(base)});
                ui.data_mut(|data|data.insert_temp(start_id,anchor));
            }
            if let Some((delta, edit)) = self.graph_drag(&response) {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                if let Some(start)=ui.data(|data|data.get_temp::<Pos2>(start_id)) {
                    place(&mut shown,start+delta);
                    if ui.input(|i|i.modifiers.shift) {
                        let dx=100.*(param_value(&shown,"morph_x")-param_value(d,"morph_x"));
                        let dy=100.*(param_value(&shown,"morph_y")-param_value(d,"morph_y"));
                        delta_at_cursor(ui,format!("{dx:+.1}% · {dy:+.1}%"));
                    }
                }
                self.graph_edit(doc, channel, Slot::Instrument, &shown, edit);
            } else if response.clicked()
                && let Some(p) = pointer
            {
                place(&mut shown, p);
                self.graph_edit(doc, channel, Slot::Instrument, &shown, GraphEdit::Commit);
            }
            if let Some(sound) = response.dnd_release_payload::<SoundDrag>()
                && let Some(p) = pointer
            {
                let [x, y] = at(p);
                self.set_corner(
                    doc,
                    channel,
                    usize::from(x > 0.5) + 2 * usize::from(y > 0.5),
                    &sound.0,
                );
            }
            let response = response.on_hover_text(
                "Sleep om tussen de hoeken te mengen. Sleep een klank naar een hoek om die te vullen.",
            );
            self.rack_lens_hover(&response,channel,None,"chimera","Kruisklank",true);
            let xy=self.device_probe(channel,None,"chimera").map(|p|[p.state[0],p.state[1]]);
            let (base,after)=self.curve_devices(channel,None,d,&shown);
            let reference=base.map(|d|[param_value(d,"morph_x") as f32,param_value(d,"morph_y") as f32]);
            paint_pad(
                ui,
                rect,
                after,
                field,
                (if base.is_some(){None}else{xy},reference),
                response.hovered() || response.dragged(),
            );

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                for (i, current) in corners.iter().enumerate() {
                    self.corner_picker(ui, doc, channel, i, current);
                }
                ui.add_space(2.);
                ui.label(small("Sleep een klank naar een hoek"));
            });
        });
        let (before, after) = self.curve_devices(channel, None, d, &shown);
        let spectrum = |d: &Device, reference: bool| {
            let corners = corner_names(d);
            let preview = chimera_preview(ui, doc, &corners, channel, reference);
            preview
                .1
                .preview_spectrum_at(&chimera_params(&values(d)), 0.25)
        };
        let ghost = before.map(|d| spectrum(d, true));
        let spectrum = spectrum(after, false);
        paint_spectrum(ui, &spectrum, ghost.as_ref());
        shown
    }

    fn corner_picker(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        i: usize,
        current: &str,
    ) {
        let dragging = egui::DragAndDrop::has_payload_of_type::<SoundDrag>(ui.ctx());
        let mut chosen = None;
        let row = ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(LETTERS[i])
                    .size(11.)
                    .color(NEON_BRIGHT)
                    .strong(),
            );
            ComboBox::from_id_salt(("chimera_corner", channel, i))
                .width(118.)
                .truncate()
                .selected_text(corner_label(current))
                .show_ui(ui, |ui| {
                    for a in Archetype::ALL {
                        if ui
                            .select_keycap(a.key() == current, crate::display_nl::material_name(a))
                            .clicked()
                        {
                            chosen = Some(a.key().to_owned());
                        }
                    }
                    if !doc.project.sounds.is_empty() {
                        ui.separator();
                        for name in doc.project.sounds.keys() {
                            if ui.select_keycap(name == current, name).clicked() {
                                chosen = Some(name.clone());
                            }
                        }
                    }
                })
        });
        let light = self.control_lights().level(|| GlowTarget::Knob {
            channel: channel_key(channel).into_owned(),
            path: "instrument".into(),
            param: format!("corners.{i}"),
        });
        changed_frame(ui.painter(), row.inner.response.rect, 4., light);
        let r = row.response;
        if dragging && r.contains_pointer() {
            ui.painter()
                .rect_stroke(r.rect, 3., Stroke::new(1., NEON_BRIGHT), StrokeKind::Inside);
        }
        if let Some(sound) = r.dnd_release_payload::<SoundDrag>() {
            chosen = Some(sound.0.clone());
        }
        if let Some(name) = chosen.filter(|name| name != current) {
            self.set_corner(doc, channel, i, &name);
        }
    }

    fn set_corner(&mut self, doc: &Arc<Document>, channel: &Channel, corner: usize, name: &str) {
        let mut project = doc.project.clone();
        let Some(d) = channel
            .track_mut(&mut project)
            .and_then(|t| t.instrument.as_mut())
            .filter(|d| d.kind == "chimera")
        else {
            return;
        };
        let mut corners = corner_names(d);
        corners[corner] = name.into();
        // The default corners need no line in project.toml.
        d.corners = if corners == DEFAULT_CORNERS.map(|a| a.key().to_owned()) {
            Vec::new()
        } else {
            corners.to_vec()
        };
        self.edit(doc, project);
    }

    /// The golden ripple pool: the live Kala, and a surface to drop stones on.
    pub(super) fn kala_display<'a>(
        &mut self,
        ui: &mut Ui,
        channel: &Channel,
        d: &'a Device,
    ) -> Cow<'a, Device> {
        let shown = self.device_with_drag(channel, "instrument", d);
        let law = param_value(&shown, "law") as u8;
        ui.add_space(4.);
        ui.horizontal_top(|ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(175., 150.), Sense::click_and_drag());
            let id = response.id.with("stone");
            let mut trail = ui
                .data(|m| m.get_temp::<crate::pool::StoneTrail>(id))
                .unwrap_or_default();
            if let (Some((xy, velocity)), Channel::Track(track)) =
                (crate::pool::stone(&response, rect, &mut trail), channel)
            {
                self.audio(AudioCommand::DropStone(
                    track.clone(),
                    xy[0],
                    xy[1],
                    velocity,
                ));
                ui.data_mut(|m| m.insert_temp(id, trail));
            }
            response
                .on_hover_cursor(CursorIcon::Crosshair)
                .on_hover_text("Klik of sleep om stenen in het water te laten vallen.");
            let painter = ui.painter_at(rect.expand(1.));
            painter.rect(
                rect,
                6.,
                crate::stillness::OBSIDIAN,
                Stroke::new(1., LINE),
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                rect.shrink(2.),
                5.,
                Stroke::new(1., FIELD),
                StrokeKind::Inside,
            );
            // The audio thread watches the selected track, which is the one in the rack.
            let live = self.position.kala.as_deref().copied();
            let snapshot = live.unwrap_or_else(crate::pool::resting);
            let pond = rect.shrink(4.);
            crate::pool::paint(&painter, pond, &snapshot, law, 1.);
            let at_rest = snapshot.ripples.iter().all(|r| r.age >= 1.)
                && snapshot.node_glow.iter().all(|&g| g < 0.05);
            if at_rest {
                painter.text(
                    pos2(rect.center().x, rect.bottom() - 10.),
                    Align2::CENTER_BOTTOM,
                    "Laat een steen vallen",
                    FontId::proportional(10.),
                    BONE.gamma_multiply(0.32),
                );
            }
            if live.is_some() {
                ui.ctx().request_repaint();
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                let words = [
                    (
                        "Kringloop",
                        "Een ritmische ronde waarop drie herhaalde frases samen landen",
                    ),
                    (
                        "Vlechtwerk",
                        "Twee ritmes grijpen in elkaar, drie slagen tegen twee.",
                    ),
                    (
                        "Stuiterstenen",
                        "Stenen stuiteren steeds sneller tot je een toon hoort.",
                    ),
                    (
                        "Zwerm",
                        "Zes slagen komen samen op de tel en drijven weer uiteen.",
                    ),
                    (
                        "Wortelnet",
                        "Elke slag reist wat trager langs de vertakkingen.",
                    ),
                ];
                let (name, line) = words[usize::from(law).min(4)];
                ui.label(
                    egui::RichText::new(name)
                        .size(13.)
                        .color(NEON_BRIGHT)
                        .strong(),
                );
                ui.add(egui::Label::new(small(line)).wrap());
                ui.add_space(2.);
                ui.label(small("Tik in het water en hoor een slag."));
            });
        });
        shown
    }

    /// Model pickers and the live transfer curve above the knobs.
    pub(super) fn neural_amp_display<'a>(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        channel: &Channel,
        index: usize,
        d: &'a Device,
        path: &str,
    ) -> Cow<'a, Device> {
        let shown = self.device_with_drag(channel, path, d);
        let models = amp_models(d);
        let mut updates: [Option<String>; 2] = [None, None];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            for (slot_idx, (field, current)) in
                ["model_a", "model_b"].into_iter().zip(&models).enumerate()
            {
                let mut chosen = None;
                ui.label(small(if slot_idx == 0 { "A" } else { "B" }));
                let selector = ComboBox::from_id_salt((channel, index, field))
                    .width(182.)
                    .truncate()
                    .selected_text(rig_label(current))
                    .show_ui(ui, |ui| {
                        // Scanned only while open: built-ins, then project and user captures.
                        let rigs = neural_amp::discover_rigs(Some(&doc.dir));
                        for (n, rig) in rigs.iter().enumerate() {
                            if n == neural_amp::builtin_rig_keys().len() {
                                ui.separator();
                            }
                            let key = rig.key();
                            if ui.select_keycap(&key == current, rig.name()).clicked() {
                                chosen = Some(key);
                            }
                        }
                        if rigs.len() == neural_amp::builtin_rig_keys().len() {
                            ui.separator();
                            ui.label(small("Add .nam captures to rigs/ in the project"));
                        }
                    });
                let light = self.control_lights().level(|| GlowTarget::Knob {
                    channel: channel_key(channel).into_owned(),
                    path: format!("fx.{index}"),
                    param: field.into(),
                });
                changed_frame(ui.painter(), selector.response.rect, 4., light);
                if let Some(problem) = doc.assets.rig_error(current) {
                    ui.label(egui::RichText::new("!").size(11.).color(CLIP))
                        .on_hover_text(problem);
                }
                if let Some(key) = chosen.filter(|key| key != current) {
                    updates[slot_idx] = Some(key);
                }
            }
        });
        for (slot_idx, field) in ["model_a", "model_b"].into_iter().enumerate() {
            if let Some(key) = updates[slot_idx].take() {
                let mut project = doc.project.clone();
                let fx = &mut channel.fx_mut(&mut project)[index];
                let slot = if field == "model_a" {
                    &mut fx.model_a
                } else {
                    &mut fx.model_b
                };
                *slot = (key != default_rig(field)).then_some(key);
                self.edit(doc, project);
            }
        }
        let (reference, after) = self.curve_devices(channel, Some(index), d, &shown);
        let transfer = |device: &Device, reference: bool| {
            let amp = amp_preview(ui, doc, &amp_models(device), channel, index, reference);
            amp.1
                .transfer_curve(&neural_amp_params(&values(device)), 97)
        };
        let ghost = reference.map(|d| transfer(d, true));
        let curve = transfer(after, false);
        paint_transfer(ui, &curve, ghost.as_deref(), after.bypass);
        shown
    }
}

fn corner_names(d: &Device) -> [String; 4] {
    std::array::from_fn(|i| {
        d.corners
            .get(i)
            .cloned()
            .unwrap_or_else(|| DEFAULT_CORNERS[i].key().into())
    })
}

fn corner_label(name: &str) -> String {
    Archetype::from_key(name).map_or_else(
        || name.to_owned(),
        |a| crate::display_nl::material_name(a).to_owned(),
    )
}

fn default_rig(field: &str) -> String {
    let keys = neural_amp::builtin_rig_keys();
    (if field == "model_b" { keys[1] } else { keys[0] }).into()
}

fn amp_models(d: &Device) -> [String; 2] {
    [("model_a", &d.model_a), ("model_b", &d.model_b)]
        .map(|(field, m)| m.clone().unwrap_or_else(|| default_rig(field)))
}

fn rig_label(key: &str) -> String {
    match neural_amp::find_rig(key, None) {
        Ok(rig @ RigEntry::BuiltIn(_)) => rig.name().into_owned(),
        _ => key.trim_end_matches(".nam").to_owned(),
    }
}

/// The knob block in registry order, defaults filling unset knobs.
fn values(d: &Device) -> Vec<f64> {
    spec(&d.kind)
        .map(|s| s.params.iter().map(|p| param_value(d, p.name)).collect())
        .unwrap_or_default()
}

fn chimera_preview(
    ui: &Ui,
    doc: &Document,
    corners: &[String; 4],
    channel: &Channel,
    before: bool,
) -> ChimeraPreview {
    let id = Id::unique(("chimera_preview", &doc.dir, channel, before));
    if let Some(cached) = ui.data(|d| d.get_temp::<ChimeraPreview>(id))
        && &cached.0 == corners
    {
        return cached;
    }
    let dna = std::array::from_fn(|i| {
        doc.assets
            .chimera_corner(&doc.project, &corners[i])
            .unwrap_or_else(|| DEFAULT_CORNERS[i].dna())
    });
    let preview: ChimeraPreview = Arc::new((corners.clone(), ChimeraEngine::with_corners(dna)));
    ui.data_mut(|d| d.insert_temp(id, preview.clone()));
    preview
}

fn amp_preview(
    ui: &Ui,
    doc: &Document,
    models: &[String; 2],
    channel: &Channel,
    index: usize,
    before: bool,
) -> AmpPreview {
    let id = Id::unique(("amp_preview", &doc.dir, channel, index, before));
    if let Some(cached) = ui.data(|d| d.get_temp::<AmpPreview>(id))
        && &cached.0 == models
    {
        return cached;
    }
    let load = |name: &str| {
        doc.assets
            .rig(name)
            .unwrap_or_else(|_| neural_amp::builtin_model(neural_amp::BuiltInRig::BoutiqueTube))
    };
    let amp = NeuralAmpProcessor::new(SAMPLE_RATE as f32, load(&models[0]), Some(load(&models[1])));
    let preview: AmpPreview = Arc::new((models.clone(), amp));
    ui.data_mut(|d| d.insert_temp(id, preview.clone()));
    preview
}

fn paint_pad(
    ui: &Ui,
    rect: Rect,
    d: &Device,
    field: Rect,
    positions: (Option<[f32; 2]>, Option<[f32; 2]>),
    active: bool,
) {
    let painter = ui.painter_at(rect.expand(1.));
    painter.rect(rect, 6., DARK, Stroke::new(1., LINE), StrokeKind::Inside);
    // A recessed inner edge.
    painter.rect_stroke(
        rect.shrink(2.),
        5.,
        Stroke::new(1., FIELD),
        StrokeKind::Inside,
    );
    for t in [0.25, 0.5, 0.75] {
        let stroke = Stroke::new(1., if t == 0.5 { SOFT_LINE } else { FIELD });
        painter.vline(rect.left() + rect.width() * t, rect.y_range(), stroke);
        painter.hline(rect.x_range(), rect.top() + rect.height() * t, stroke);
    }
    let x = param_value(d, "morph_x") as f32;
    let y = param_value(d, "morph_y") as f32;
    let anchor = field.min + field.size() * vec2(x, y);
    let [live_x, live_y] = positions.0.unwrap_or([x, y]);
    let orb = field.min + field.size() * vec2(live_x, live_y);
    if let Some([a, b]) = positions.1 {
        let start = field.min + field.size() * vec2(a, b);
        let ring = (0..=32)
            .map(|i| {
                let (sn, cs) = (i as f32 * std::f32::consts::TAU / 32.).sin_cos();
                start + vec2(cs, sn) * 7.
            })
            .collect::<Vec<_>>();
        paint_before(&painter, &ring);
        paint_before(&painter, &[start, orb]);
    }
    painter.vline(
        orb.x,
        rect.shrink(3.).y_range(),
        Stroke::new(1., NEON.gamma_multiply(0.18)),
    );
    painter.hline(
        rect.shrink(3.).x_range(),
        orb.y,
        Stroke::new(1., NEON.gamma_multiply(0.18)),
    );

    let depth = param_value(d, "orbit_depth") as f32;
    let shape = param_value(d, "orbit_shape") as u8;
    if depth > 0. && shape != 0 {
        let reach = vec2(rect.width(), rect.height()) * (0.5 * depth);
        for p in orbit_path(shape) {
            let at = anchor + vec2(p[0] * reach.x, p[1] * reach.y);
            if rect.shrink(2.).contains(at) {
                painter.circle_filled(at, 0.9, NEON.gamma_multiply(0.7));
            }
        }
    }

    let anchors = [
        (rect.left_top() + vec2(7., 5.), Align2::LEFT_TOP),
        (rect.right_top() + vec2(-7., 5.), Align2::RIGHT_TOP),
        (rect.left_bottom() + vec2(7., -5.), Align2::LEFT_BOTTOM),
        (rect.right_bottom() + vec2(-7., -5.), Align2::RIGHT_BOTTOM),
    ];
    for ((at, align), letter) in anchors.into_iter().zip(LETTERS) {
        painter.text(at, align, letter, FontId::proportional(12.), BONE);
    }

    for (radius, alpha) in [(20., 0.05), (13., 0.1), (8.5, 0.2)] {
        painter.circle_filled(orb, radius, NEON.gamma_multiply(alpha));
    }
    painter.circle(
        orb,
        if active { 6.5 } else { 5.5 },
        NEON,
        Stroke::new(1.2, BONE),
    );
}

/// One lap of the orbit shape around the orb, in units of the reach.
fn orbit_path(shape: u8) -> Vec<[f32; 2]> {
    let lap = |f: &dyn Fn(f32) -> [f32; 2], points: usize, turns: f32| {
        (0..points)
            .map(|i| f(i as f32 / points as f32 * turns * std::f32::consts::TAU))
            .collect()
    };
    match shape {
        1 => lap(
            &|a| [a.sin(), (1.5 * a + std::f32::consts::FRAC_PI_4).sin()],
            110,
            2.,
        ),
        2 => lap(&|a| [a.sin(), (2. * a).sin()], 70, 1.),
        // Drift wanders; draw the soft region it roams.
        3 => lap(
            &|a| {
                [
                    0.8 * a.cos() + 0.15 * (3. * a).sin(),
                    0.8 * a.sin() + 0.12 * (2. * a).cos(),
                ]
            },
            54,
            1.,
        ),
        _ => {
            // The Lorenz butterfly the chaos orbit follows.
            let mut p = [1.0f32, 1.0, 1.0];
            (0..1600)
                .filter_map(|i| {
                    let h = 0.008;
                    p = [
                        p[0] + h * 10. * (p[1] - p[0]),
                        p[1] + h * (p[0] * (28. - p[2]) - p[1]),
                        p[2] + h * (p[0] * p[1] - 8. / 3. * p[2]),
                    ];
                    (i > 200 && i % 6 == 0).then(|| {
                        [
                            (p[0] / 20.).clamp(-1., 1.),
                            ((p[2] - 25.) / 22.).clamp(-1., 1.),
                        ]
                    })
                })
                .collect()
        }
    }
}

fn paint_spectrum(ui: &mut Ui, bands: &[f32; 32], before: Option<&[f32; 32]>) {
    let area = display(ui, 34.);
    let painter = ui.painter_at(area);
    let plot = area.shrink2(vec2(6., 4.));
    let step = plot.width() / 32.;
    if let Some(before) = before {
        let ghost = before
            .iter()
            .enumerate()
            .map(|(i, level)| {
                let height =
                    ((20. * level.max(1e-4).log10() + 48.) / 48.).clamp(0., 1.) * plot.height();
                pos2(
                    plot.left() + (i as f32 + 0.5) * step,
                    plot.bottom() - height,
                )
            })
            .collect::<Vec<_>>();
        paint_before(&painter, &ghost);
    }
    for (i, level) in bands.iter().enumerate() {
        // A gentle dB scale keeps quiet upper partials visible.
        let height = ((20. * level.max(1e-4).log10() + 48.) / 48.).clamp(0., 1.) * plot.height();
        let left = plot.left() + i as f32 * step;
        let bar = Rect::from_min_max(
            pos2(left + 0.8, plot.bottom() - height),
            pos2(left + step - 0.8, plot.bottom()),
        );
        painter.rect_filled(
            bar,
            1.,
            if i < 16 { NEON_BRIGHT } else { NEON }.gamma_multiply(0.35 + 0.65 * level.sqrt()),
        );
    }
}

fn paint_transfer(ui: &mut Ui, curve: &[(f32, f32)], before: Option<&[(f32, f32)]>, bypass: bool) {
    let area = display(ui, 74.);
    let painter = ui.painter_at(area);
    let plot = Rect::from_center_size(
        area.center(),
        vec2(area.height() * 1.9, area.height() - 10.),
    );
    let to = |x: f32, y: f32| {
        pos2(
            plot.center().x + x * plot.width() * 0.5,
            plot.center().y - y * plot.height() * 0.5,
        )
    };
    painter.hline(plot.x_range(), plot.center().y, Stroke::new(1., SOFT_LINE));
    painter.vline(plot.center().x, plot.y_range(), Stroke::new(1., SOFT_LINE));
    painter.line_segment([to(-1., -1.), to(1., 1.)], Stroke::new(1., LINE));
    painter.text(
        area.left_top() + vec2(6., 4.),
        Align2::LEFT_TOP,
        "in → uit",
        FontId::proportional(9.),
        FAINT,
    );
    let plot_curve = |curve: &[(f32, f32)]| {
        curve
            .iter()
            .map(|&(x, y)| to(x, y.clamp(-1.2, 1.2)))
            .collect::<Vec<_>>()
    };
    if let Some(base) = before {
        paint_before(&painter, &plot_curve(base));
        compare_legend(&painter, area);
    }
    let points = plot_curve(curve);
    painter.add(egui::Shape::line(
        points,
        Stroke::new(1.8, if bypass { FAINT } else { NEON }),
    ));
}
