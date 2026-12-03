use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Sense, Stroke, TextStyle, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

pub const OBSIDIAN: Color32 = Color32::from_rgb(14, 16, 20);
pub const DARK: Color32 = Color32::from_rgb(20, 22, 27);
pub const BRONZE: Color32 = Color32::from_rgb(176, 120, 66);
pub const COOL_STUDIO_STEEL: Color32 = Color32::from_rgb(25, 28, 34);
pub const WARM_TEMPLE_OBSIDIAN: Color32 = Color32::from_rgb(11, 9, 7);
pub const INK: Color32 = COOL_STUDIO_STEEL;

/// Signed field polarity in display sRGB bytes, with a warm neutral midpoint.
pub fn polarity(t: f32) -> Color32 {
    let bronze = [BRONZE.r(), BRONZE.g(), BRONZE.b()].map(f32::from);
    let ivory = [244., 224., 190.];
    let violet = [NEON.r(), NEON.g(), NEON.b()].map(f32::from);
    let t = if t.is_finite() { t.clamp(0., 1.) } else { 0.5 };
    let (a, b, u) = if t <= 0.5 {
        (bronze, ivory, t * 2.)
    } else {
        (ivory, violet, t * 2. - 1.)
    };
    let [r, g, b] = std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * u).round() as u8);
    Color32::from_rgb(r, g, b)
}
#[cfg(test)]
#[test]
fn polarity_passes_through_warm_ivory_in_display_bytes() {
    for (t, rgb) in [
        (0., [176, 120, 66]),
        (0.25, [210, 172, 128]),
        (0.5, [244, 224, 190]),
        (0.75, [206, 155, 219]),
        (1., [168, 85, 247]),
    ] {
        assert_eq!(polarity(t).to_array(), [rgb[0], rgb[1], rgb[2], 255]);
    }
}

#[derive(Clone, Copy)]
struct Material {
    catch: Color32,
    shade: Color32,
    base: Color32,
}
impl Material {
    fn for_ui(ui: &Ui) -> Self {
        if ui.visuals().panel_fill == WARM_TEMPLE_OBSIDIAN {
            Self {
                base: WARM_TEMPLE_OBSIDIAN,
                catch: Color32::from_rgba_unmultiplied(246, 222, 186, 50),
                shade: Color32::from_black_alpha(208),
            }
        } else {
            Self::steel()
        }
    }
    fn steel() -> Self {
        Self {
            base: COOL_STUDIO_STEEL,
            catch: Color32::from_rgba_unmultiplied(224, 229, 236, 58),
            shade: Color32::from_rgba_unmultiplied(3, 4, 6, 184),
        }
    }
}

/// Straight machined edges stop at the corner radii. The lamp is fixed at 10:30.
fn bevel_edges(
    rect: egui::Rect,
    radius: f32,
    top_left: Stroke,
    bottom_right: Stroke,
) -> [egui::Shape; 4] {
    let r = radius.min(rect.height() * 0.45).min(rect.width() * 0.45);
    let at = rect.shrink(1.);
    [
        egui::Shape::line_segment(
            [at.left_top() + vec2(r, 0.), at.right_top() - vec2(r, 0.)],
            top_left,
        ),
        egui::Shape::line_segment(
            [at.left_top() + vec2(0., r), at.left_bottom() - vec2(0., r)],
            top_left,
        ),
        egui::Shape::line_segment(
            [
                at.left_bottom() + vec2(r, 0.),
                at.right_bottom() - vec2(r, 0.),
            ],
            bottom_right,
        ),
        egui::Shape::line_segment(
            [
                at.right_top() + vec2(0., r),
                at.right_bottom() - vec2(0., r),
            ],
            bottom_right,
        ),
    ]
}

pub(crate) fn recessed_bevel(p: &egui::Painter, rect: egui::Rect, radius: f32) {
    let steel = Material::steel();
    p.extend(bevel_edges(
        rect,
        radius,
        Stroke::new(2., steel.shade),
        Stroke::new(1., steel.catch),
    ));
}

pub const FIELD: Color32 = Color32::from_rgb(17, 19, 24);
pub const PANEL: Color32 = Color32::from_rgb(33, 37, 44);
pub const RAISED: Color32 = Color32::from_rgb(46, 51, 61);
pub const SOFT_LINE: Color32 = Color32::from_rgb(58, 64, 76);
pub const LINE: Color32 = Color32::from_rgb(78, 86, 100);
pub const BONE: Color32 = Color32::from_rgb(236, 239, 244);
pub const MUTED: Color32 = Color32::from_rgb(156, 164, 178);
pub const FAINT: Color32 = Color32::from_rgb(112, 120, 134);
pub const SAFFRON: Color32 = Color32::from_rgb(217, 164, 65);
pub const GOLD: Color32 = Color32::from_rgb(238, 194, 110);
pub const CLIP: Color32 = Color32::from_rgb(232, 102, 114);
pub const NEON: Color32 = Color32::from_rgb(168, 85, 247);
pub const NEON_BRIGHT: Color32 = Color32::from_rgb(212, 172, 255);
pub const NEON_DEEP: Color32 = Color32::from_rgb(46, 44, 62);
pub const NEON_GLOW: Color32 = Color32::from_rgba_unmultiplied_const(168, 85, 247, 52);
pub const NEON_SOFT: Color32 = Color32::from_rgba_unmultiplied_const(168, 85, 247, 115);
pub const CYAN: Color32 = Color32::from_rgb(90, 212, 232);
pub(crate) const STEEL_SPECULAR: Color32 = Color32::from_rgb(205, 214, 228);
const PRESSED: Color32 = Color32::from_rgb(35, 38, 46);

pub const COLORS: [Color32; 6] = [
    Color32::from_rgb(190, 153, 100),
    Color32::from_rgb(153, 167, 141),
    Color32::from_rgb(184, 133, 111),
    Color32::from_rgb(136, 155, 164),
    Color32::from_rgb(169, 147, 168),
    Color32::from_rgb(176, 168, 128),
];

/// A track keeps its colour by name, wherever it moves in the order.
pub fn track_color(name: &str) -> Color32 {
    let hash = name.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    COLORS[hash as usize % COLORS.len()]
}

fn bold_family() -> FontFamily {
    FontFamily::Name("Lato Bold".into())
}

pub(crate) fn animation_time(reduced: bool) -> f32 {
    if reduced { 0. } else { 0.14 }
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert(
        "Lato".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/Lato-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Lato Bold".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/Lato-Bold.ttf"
        ))),
    );
    fonts
        .families
        .insert(FontFamily::Proportional, vec!["Lato".into()]);
    fonts
        .families
        .insert(FontFamily::Monospace, vec!["Lato".into()]);
    fonts
        .families
        .insert(bold_family(), vec!["Lato Bold".into(), "Lato".into()]);
    ctx.set_fonts(fonts);
    // Let Nada's own Ctrl+wheel / Ctrl+= / Ctrl+- / Ctrl+0 control timeline & piano roll zoom
    // instead of egui scaling the whole window UI.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    let mut style = (*ctx.global_style()).clone();
    // Crisp, interruptible 140 ms micro-transitions (hover, toggles, focus rings).
    style.animation_time = animation_time(false);
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.)),
        (TextStyle::Body, FontId::proportional(14.)),
        (TextStyle::Button, FontId::proportional(13.)),
        (TextStyle::Monospace, FontId::proportional(13.)),
        (TextStyle::Heading, FontId::new(20., bold_family())),
    ]
    .into();
    style.spacing.item_spacing = vec2(8., 7.);
    style.spacing.button_padding = vec2(9., 5.);
    style.spacing.interact_size = vec2(30., 26.);
    style.spacing.window_margin = Margin::same(16);
    style.spacing.scroll.bar_width = 7.;
    style.spacing.scroll.floating = false;
    style.spacing.scroll.foreground_color = false;
    style.spacing.scroll.bar_inner_margin = 2.;
    style.spacing.scroll.bar_outer_margin = 2.;
    style.visuals = egui::Visuals::dark();
    let v = &mut style.visuals;
    v.panel_fill = INK;
    v.window_fill = PANEL;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = RAISED;
    v.code_bg_color = DARK;
    v.window_stroke = Stroke::new(1.1, LINE);
    // Crisp neutral elevation shadows for floating modals & popups; machined steel borders.
    v.window_shadow = egui::epaint::Shadow {
        offset: [6, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(185),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [3, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(160),
    };
    // Concentric radii: 12px outer windows/cards -> 7px menus -> 5px inner controls.
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(7);
    v.override_text_color = Some(BONE);
    v.selection.bg_fill = NEON.gamma_multiply(0.32);
    v.selection.stroke = Stroke::new(1.1, NEON_BRIGHT);
    v.hyperlink_color = NEON_BRIGHT;
    v.warn_fg_color = GOLD;
    v.error_fg_color = CLIP;
    for (widget, background, edge, border, foreground) in [
        (&mut v.widgets.noninteractive, INK, SOFT_LINE, 1.0, MUTED),
        (&mut v.widgets.inactive, RAISED, LINE, 1.0, BONE),
        (&mut v.widgets.hovered, NEON_DEEP, NEON, 1.15, BONE),
        (&mut v.widgets.active, PRESSED, NEON_BRIGHT, 1.25, BONE),
        (&mut v.widgets.open, NEON_DEEP, NEON, 1.15, BONE),
    ] {
        widget.weak_bg_fill = background;
        widget.bg_fill = background;
        widget.bg_stroke = Stroke::new(border, edge);
        widget.fg_stroke = Stroke::new(1.0, foreground);
        widget.corner_radius = CornerRadius::same(6);
        widget.expansion = 0.;
    }
    ctx.set_global_style(style);
}

pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, bold_family()))
}
pub fn label(text: impl Into<String>) -> RichText {
    strong(text, 10.5).color(MUTED)
}
pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.).color(MUTED)
}
pub fn frame(color: Color32, x: i8, y: i8) -> Frame {
    Frame::new()
        .fill(color)
        .inner_margin(Margin::symmetric(x, y))
}
pub fn cockpit_frame(active: bool) -> Frame {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.05, if active { NEON_SOFT } else { LINE }))
        .corner_radius(8)
        .inner_margin(10)
}

fn brushed_metal_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::unique("nada_brushed_metal_tex_v1");
    if let Some(handle) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return handle;
    }
    const SIZE: usize = 256;
    let mut pixels = Vec::with_capacity(SIZE * SIZE);
    let hash = |mut v: u32| -> u32 {
        v ^= v >> 16;
        v = v.wrapping_mul(0x7feb_352d);
        v ^= v >> 15;
        v = v.wrapping_mul(0x846c_a68b);
        v ^ (v >> 16)
    };
    for y in 0..SIZE {
        let row_seed = hash((y as u32).wrapping_mul(374_761_393) ^ 0x9e37_79b9);
        let row_bias = ((row_seed & 0xff) as f32 / 255.0 - 0.5) * 2.0;
        let fine_band = (((y as f32) * std::f32::consts::TAU / 256.0).sin()) * 0.25;
        let streak_len = 24 + (row_seed >> 8) as usize % 56;
        let streak_phase = (row_seed >> 16) as usize % SIZE;
        for x in 0..SIZE {
            // Seamless horizontal anisotropic brushed-aluminum streaks.
            let seg = ((x + streak_phase) % SIZE) / streak_len.max(1);
            let s_hash = hash(((y as u32) << 10) ^ (seg as u32).wrapping_mul(668_265_263));
            let s_val = ((s_hash & 0xff) as f32 / 255.0 - 0.5) * 1.4;
            let micro =
                ((hash((y as u32) * 131 + (x as u32 / 4)) & 0xff) as f32 / 255.0 - 0.5) * 0.55;
            let grain = (row_bias * 0.55 + s_val * 0.45 + micro * 0.35 + fine_band).clamp(-1., 1.);
            let pixel = if grain >= 0.0 {
                let a = (grain * 34.0).round().clamp(0., 40.) as u8;
                Color32::from_rgba_unmultiplied(222, 230, 244, a)
            } else {
                let a = ((-grain) * 38.0).round().clamp(0., 46.) as u8;
                Color32::from_rgba_unmultiplied(4, 6, 10, a)
            };
            pixels.push(pixel);
        }
    }
    let image = egui::ColorImage {
        size: [SIZE, SIZE],
        source_size: vec2(SIZE as f32, SIZE as f32),
        pixels,
    };
    let handle = ctx.load_texture(
        "nada_brushed_metal",
        image,
        egui::TextureOptions {
            magnification: egui::TextureFilter::Linear,
            minification: egui::TextureFilter::Linear,
            wrap_mode: egui::TextureWrapMode::Repeat,
            mipmap_mode: None,
        },
    );
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}

/// Overlay fine procedural anisotropic brushed-metal grain onto any panel or hardware face.
pub fn paint_brushed_surface(ui: &Ui, rect: egui::Rect, radius: f32, strength: f32, raised: bool) {
    if rect.width() >= 2. && rect.height() >= 2. {
        ui.painter_at(rect.expand(2.))
            .add(brushed_surface(ui, rect, radius, strength, raised));
    }
}

// The lettering lives in the central band. Keep one quarter of the grain
// beneath it and let the full cut of the metal emerge at the plate margins.
fn brushed_grain(ui: &Ui, rect: egui::Rect, radius: f32, strength: f32) -> egui::Shape {
    let texture = brushed_metal_texture(ui.ctx());
    let uv_at = |p: egui::Pos2| pos2(p.x / 256., p.y / 256.);
    let tint =
        |a: f32| Color32::from_white_alpha((strength.clamp(0., 1.) * a * 255.).round() as u8);
    let base = egui::epaint::RectShape::filled(rect, radius, tint(0.25)).with_texture(
        texture.id(),
        egui::Rect::from_min_max(uv_at(rect.min), uv_at(rect.max)),
    );
    let mut mesh = egui::Mesh::with_texture(texture.id());
    let inset = radius.min(rect.width() * 0.4);
    let feather = 5_f32.min(rect.height() * 0.25);
    for (i, (y, weight)) in [
        (rect.top(), 0.75),
        (rect.top() + feather, 0.),
        (rect.bottom() - feather, 0.),
        (rect.bottom(), 0.75),
    ]
    .into_iter()
    .enumerate()
    {
        for x in [rect.left() + inset, rect.right() - inset] {
            let pos = pos2(x, y);
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: uv_at(pos),
                color: tint(weight),
            });
        }
        if i == 1 || i == 3 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n + 1, n);
        }
    }
    egui::Shape::Vec(vec![base.into(), egui::Shape::mesh(mesh)])
}

fn brushed_surface(
    ui: &Ui,
    rect: egui::Rect,
    radius: f32,
    strength: f32,
    raised: bool,
) -> egui::Shape {
    let mut shapes = Vec::with_capacity(if raised { 7 } else { 5 });
    if raised {
        let contact = rect.translate(vec2(1., 2.));
        let shade = Stroke::new(1.7, Color32::from_black_alpha(89));
        let [_, _, bottom, right] = bevel_edges(contact, radius, Stroke::NONE, shade);
        shapes.extend([bottom, right]);
    }
    shapes.push(brushed_grain(ui, rect, radius, strength));
    let material = Material::for_ui(ui);
    shapes.extend(bevel_edges(
        rect,
        radius,
        Stroke::new(1., material.catch),
        Stroke::new(1., material.shade),
    ));
    egui::Shape::Vec(shapes)
}

pub(crate) fn brushed_frame<R>(
    ui: &mut Ui,
    frame: Frame,
    strength: f32,
    accent: bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let radius = f32::from(frame.corner_radius.nw);
    let result = frame.show(ui, |ui| {
        let metal = ui.painter().add(egui::Shape::Noop);
        (metal, contents(ui))
    });
    let (metal, inner) = result.inner;
    let rect = result.response.rect;
    ui.painter()
        .set(metal, brushed_surface(ui, rect, radius, strength, accent));
    egui::InnerResponse::new(inner, result.response)
}

/// A frame's view of the changes. Idle controls never construct an owned target.
#[derive(Clone, Copy, Default)]
pub(crate) struct ControlLights<'a> {
    glow: Option<&'a crate::live_glow::LiveGlow>,
    reduced_motion: bool,
}

impl<'a> ControlLights<'a> {
    pub(crate) fn new(glow: &'a crate::live_glow::LiveGlow, reduced_motion: bool) -> Self {
        Self {
            glow: (!glow.is_empty()).then_some(glow),
            reduced_motion,
        }
    }

    pub(crate) fn level(self, target: impl FnOnce() -> crate::live_glow::GlowTarget) -> f32 {
        self.glow
            .map_or(0., |glow| glow.strength(&target(), self.reduced_motion))
    }

    pub(crate) fn mixer(
        self,
        channel: &crate::model::Channel,
        control: crate::live_glow::MixerControl,
    ) -> f32 {
        self.level(|| crate::live_glow::GlowTarget::Mixer {
            track: crate::live_glow::channel_key(channel).into_owned(),
            control,
        })
    }
}

impl crate::Studio {
    pub(crate) fn control_lights(&self) -> ControlLights<'_> {
        ControlLights::new(&self.live_glow, self.prefs.reduced_motion)
    }
}

/// Keep the markings readable while a changing preview owns the values.
pub(crate) fn read_only_controls(ui: &mut Ui) {
    let opacity = ui.opacity();
    ui.disable();
    ui.set_opacity(opacity);
}

/// A gold bevel with a wider bronze reflection underneath. Paint inside the
/// control so adjacent clips and densely spaced controls retain their edges.
pub(crate) fn changed_frame(p: &egui::Painter, rect: egui::Rect, radius: f32, light: f32) {
    if light > 0. {
        let rect = rect.shrink(0.7);
        p.rect_stroke(
            rect,
            radius,
            Stroke::new(4.0, BRONZE.gamma_multiply(0.43 * light)),
            egui::StrokeKind::Inside,
        );
        p.rect_stroke(
            rect,
            radius,
            Stroke::new(1.45, GOLD.gamma_multiply(light)),
            egui::StrokeKind::Inside,
        );
    }
}

/// The circular version leaves the dial's pointer and value arc unobstructed.
pub(crate) fn changed_ring(p: &egui::Painter, at: egui::Pos2, radius: f32, light: f32) {
    if light > 0. {
        let r = radius + 1.8 + 1.3 * light;
        p.circle_stroke(
            at,
            r + 0.9,
            Stroke::new(4.2, BRONZE.gamma_multiply(0.46 * light)),
        );
        p.circle_stroke(at, r, Stroke::new(1.5, GOLD.gamma_multiply(light)));
        let points = (0..=12)
            .map(|i| {
                let a = 3.48 + i as f32 * 0.092;
                at + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        p.add(egui::Shape::line(
            points,
            Stroke::new(1.8, BONE.gamma_multiply(0.85 * light)),
        ));
    }
}

pub fn paint_neon_halo(
    painter: &egui::Painter,
    rect: egui::Rect,
    radius: f32,
    active: bool,
    hovered: bool,
) {
    use egui::StrokeKind::Outside;

    if active || hovered {
        painter.rect_stroke(
            rect.expand(2.2),
            radius + 2.2,
            Stroke::new(1.8, NEON_GLOW),
            Outside,
        );
        let edge = if hovered { NEON_BRIGHT } else { NEON };
        painter.rect_stroke(rect, radius, Stroke::new(1.1, edge), Outside);
    } else {
        painter.rect_stroke(rect, radius, Stroke::new(1.0, LINE), Outside);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Shared hardware paint API takes the four input states explicitly"
)]
pub fn paint_tactile_keycap(
    ui: &Ui,
    rect: egui::Rect,
    id: egui::Id,
    radius: f32,
    active: bool,
    hovered: bool,
    pressed: bool,
    clicked: bool,
    accent: Color32,
) -> f32 {
    use egui::StrokeKind::{Inside, Outside};

    let ctx = ui.ctx();
    let hover = ctx.animate_bool_with_time(id.with("h"), hovered, 0.12);
    let press = ctx.animate_bool_with_time(id.with("p"), pressed, 0.055);
    let active = ctx.animate_bool_with_time(id.with("a"), active, 0.16);
    let now = ui.input(|i| i.time);
    let pulse = ctx.data_mut(|data| {
        let key = id.with("click");
        if clicked {
            data.insert_temp(key, now);
        }
        let Some(at) = data.get_temp::<f64>(key) else {
            return 0.;
        };
        let remaining = (1.0 - (now - at) / 0.24).clamp(0., 1.) as f32;
        if remaining == 0. {
            data.remove::<f64>(key);
        }
        remaining
    });
    if pulse > 0. {
        ctx.request_repaint();
    }

    let p = ui.painter();
    let face = rect.translate(vec2(0., press * 2.));
    let material = Material::for_ui(ui);
    let lift = 2. - 1.5 * press;
    p.rect_filled(
        face.translate(vec2(1. - 0.75 * press, lift)),
        radius,
        Color32::from_black_alpha(89),
    );
    let glow = hover.max(active).max(pulse);
    if glow > 0.01 {
        for (extent, opacity) in [(3., 0.035), (2., 0.07), (1., 0.12)] {
            p.rect_stroke(
                face.expand(extent),
                radius + extent,
                Stroke::new(1., accent.gamma_multiply(glow * opacity)),
                Outside,
            );
        }
    }
    let raised = material.base.lerp_to_gamma(STEEL_SPECULAR, 0.11);
    let fill = raised
        .lerp_to_gamma(accent, (0.12 * hover + 0.16 * active).min(0.21))
        .lerp_to_gamma(material.base, press * 0.45);
    p.rect_filled(face, radius, fill);
    p.add(brushed_grain(ui, face, radius, 0.80));
    p.rect_stroke(face, radius, Stroke::new(1., SOFT_LINE), Inside);
    p.extend(bevel_edges(
        face.shrink(0.5),
        radius,
        Stroke::new(1., material.catch),
        Stroke::new(1., material.shade),
    ));
    if glow > 0.01 {
        p.rect_stroke(
            face,
            radius,
            Stroke::new(1., accent.gamma_multiply(0.55 * glow)),
            Inside,
        );
    }
    if ui.memory(|m| m.has_focus(id)) {
        for (at, direction) in [
            (face.left_top() + vec2(1., 1.), 1.),
            (face.right_bottom() - vec2(1., 1.), -1.),
        ] {
            p.line_segment(
                [at + vec2(0., 5. * direction), at + vec2(5. * direction, 0.)],
                Stroke::new(1.5, BONE),
            );
        }
    }
    if pulse > 0. {
        p.rect_filled(
            face.shrink(1.6),
            radius,
            accent.gamma_multiply(pulse * 0.16),
        );
        let spread = 1. + 5. * (1. - pulse);
        p.rect_stroke(
            face.expand(spread),
            radius + spread,
            Stroke::new(1.1, accent.gamma_multiply(pulse * 0.62)),
            Outside,
        );
    }
    press * 2.
}

pub(crate) fn keycap_legend(ui: &mut Ui, key: &str) {
    let legend =
        ui.painter()
            .layout_no_wrap(key.to_owned(), FontId::new(11.5, bold_family()), BONE);
    let (id, rect) = ui.allocate_space(vec2((legend.size().x + 16.).max(31.), 21.));
    paint_tactile_keycap(ui, rect, id, 4., false, false, false, false, STEEL_SPECULAR);
    ui.painter()
        .galley(rect.center() - legend.size() * 0.5, legend, BONE);
}

/// An egui atom layout keeps tab focus, accessibility and stable hit targets as the face moves.
pub(crate) struct Keycap<'a> {
    layout: egui::WidgetAtom<'a>,
    selected: Option<bool>,
    primary: bool,
    led: bool,
    mic_level: Option<f32>,
    accent: Color32,
    radius: f32,
    compact: bool,
    keyboard: Option<(bool, bool)>,
    corner_hint: Option<String>,
    corner_light: Option<Color32>,
    disclosure: bool,
    align: egui::Align2,
    min_size: Vec2,
}

impl<'a> Keycap<'a> {
    pub(crate) fn new(text: impl egui::IntoAtoms<'a>) -> Self {
        Self {
            layout: egui::WidgetAtom::new(text)
                .sense(Sense::click())
                .fallback_font(TextStyle::Button),
            selected: None,
            primary: false,
            led: false,
            mic_level: None,
            accent: NEON_BRIGHT,
            radius: 6.,
            compact: false,
            keyboard: None,
            corner_hint: None,
            corner_light: None,
            disclosure: false,
            align: egui::Align2::CENTER_CENTER,
            min_size: Vec2::ZERO,
        }
    }

    pub(crate) fn selectable(selected: bool, text: impl egui::IntoAtoms<'a>) -> Self {
        Self::new(text).selected(selected)
    }

    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub(crate) fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    pub(crate) fn led(mut self, accent: Color32) -> Self {
        self.led = true;
        self.accent(accent)
    }

    pub(crate) fn mic_level(mut self, level: f32) -> Self {
        self.mic_level = Some(level);
        self
    }

    pub(crate) fn accent(mut self, accent: Color32) -> Self {
        self.accent = accent;
        self
    }

    pub(crate) fn keyboard(mut self, held: bool, tapped: bool) -> Self {
        self.keyboard = Some((held, tapped));
        self
    }

    pub(crate) fn corner_hint(mut self, text: String) -> Self {
        self.corner_hint = Some(text);
        self
    }

    pub(crate) fn corner_light(mut self, light: Option<Color32>) -> Self {
        self.corner_light = light;
        self
    }

    pub(crate) fn disclosure(mut self) -> Self {
        self.disclosure = true;
        self
    }

    pub(crate) fn small(mut self) -> Self {
        self.compact = true;
        self
    }

    pub(crate) fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }

    pub(crate) fn corner_radius(mut self, radius: u8) -> Self {
        self.radius = f32::from(radius);
        self
    }

    pub(crate) fn gap(mut self, gap: f32) -> Self {
        self.layout = self.layout.gap(gap);
        self
    }

    pub(crate) fn truncate(mut self) -> Self {
        self.layout = self.layout.wrap_mode(egui::TextWrapMode::Truncate);
        self
    }

    pub(crate) fn sense(mut self, sense: Sense) -> Self {
        self.layout = self.layout.sense(sense);
        self
    }

    pub(crate) fn left(mut self) -> Self {
        self.align = egui::Align2::LEFT_CENTER;
        self
    }

    pub(crate) fn atom_ui(self, ui: &mut Ui) -> egui::WidgetAtomResponse {
        let text = self.layout.text().map(std::borrow::Cow::into_owned);
        let spacing = ui.spacing();
        let y_pad = if self.compact {
            1
        } else {
            spacing.button_padding.y as i8
        };
        let x_pad = spacing.button_padding.x as i8;
        let pad_led = self.keyboard.is_some();
        let min_height = if self.compact {
            16.
        } else {
            spacing.interact_size.y
        };
        let mut prepared = self
            .layout
            .frame(Frame::new().inner_margin(Margin {
                left: if self.led && !pad_led {
                    (x_pad + 8).max(17)
                } else {
                    x_pad
                },
                right: if self.disclosure { x_pad + 12 } else { x_pad },
                top: y_pad,
                bottom: y_pad,
            }))
            .align2(self.align)
            .min_size(vec2(self.min_size.x, self.min_size.y.max(min_height)))
            .fallback_text_color(BONE)
            .allocate(ui);
        let mut response = prepared.response.clone();
        response.widget_info(|| match (self.selected, &text) {
            (Some(selected), Some(text)) => {
                egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, text)
            }
            (_, Some(text)) => egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text),
            _ => egui::WidgetInfo::new(egui::Role::Button),
        });
        if let Some(label) = text.as_deref() {
            crate::tutorial::keycap_spot(ui, label, response.rect);
        }
        if !ui.is_rect_visible(response.rect) {
            return egui::WidgetAtomResponse::empty(response);
        }
        let active = self.primary || self.selected.unwrap_or(false);
        let hovered = ui.is_enabled() && (response.hovered() || response.has_focus());
        let (key_down, key_hit) = self.keyboard.unwrap_or_default();
        let pressed = ui.is_enabled() && (response.is_pointer_button_down_on() || key_down);
        let clicked = response.clicked() || key_hit;
        let offset = paint_tactile_keycap(
            ui,
            response.rect,
            response.id,
            self.radius,
            active,
            hovered,
            pressed,
            clicked,
            self.accent,
        );
        if response.hovered() {
            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let face = response.rect.translate(vec2(0., offset));
        if self.led {
            let p = ui.painter();
            let lens = if pad_led {
                face.min + vec2(13., 12.)
            } else {
                let padding = f32::from((x_pad + 8).max(17));
                pos2(face.left() + padding - 8.5, face.center().y)
            };
            let light =
                ui.ctx()
                    .animate_bool_with_time(response.id.with("led"), active || pressed, 0.13);
            p.circle_filled(lens, 3.5, OBSIDIAN);
            if light > 0. {
                p.circle_filled(lens, 5., self.accent.gamma_multiply(light * 0.24));
            }
            p.circle_filled(lens, 2.5, SOFT_LINE.lerp_to_gamma(self.accent, light));
        }
        if self.disclosure {
            let at = face.right_center() - vec2(f32::from(x_pad) + 4., 0.);
            let down = if self.selected == Some(true) { -1. } else { 1. };
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    at + vec2(-3.2, -1.7 * down),
                    at + vec2(3.2, -1.7 * down),
                    at + vec2(0., 2.3 * down),
                ],
                if active || hovered { BONE } else { MUTED },
                Stroke::NONE,
            ));
        }
        if let Some(hint) = self.corner_hint {
            ui.painter().text(
                face.right_bottom() - vec2(10., 4.),
                egui::Align2::RIGHT_BOTTOM,
                hint,
                egui::FontId::monospace(10.),
                MUTED,
            );
        }
        if let Some(light) = self.corner_light {
            let lens = face.right_top() + vec2(-4.7, 5.);
            let p = ui.painter();
            p.circle_filled(lens, 2.45, OBSIDIAN);
            p.circle_filled(lens, 2.9, light.gamma_multiply(0.18));
            p.circle_filled(lens, 1.45, light);
        }
        if let Some(level) = self.mic_level {
            let lower = face.left_bottom() + vec2(4., -4.);
            let end = pos2(face.right() - 4., lower.y);
            ui.painter()
                .line_segment([lower, end], Stroke::new(2.7, OBSIDIAN));
            let hot = lower.lerp(end, level.clamp(0., 1.));
            ui.painter()
                .line_segment([lower, hot], Stroke::new(2.2, crate::glyphs::EMBER));
        }
        prepared.response = response;
        let stable_rect = prepared.response.rect;
        prepared.response.rect = face;
        let mut result = prepared.paint(ui);
        result.response.rect = stable_rect;
        result
    }
}

impl egui::Widget for Keycap<'_> {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        self.atom_ui(ui).response
    }
}

pub fn cockpit_button(ui: &mut Ui, text: impl Into<RichText>, active: bool) -> egui::Response {
    ui.add(Keycap::selectable(active, text.into()))
}

pub fn cockpit_led_button(
    ui: &mut Ui,
    text: impl Into<RichText>,
    active: bool,
    accent: Color32,
) -> egui::Response {
    ui.add(Keycap::selectable(active, text.into()).led(accent))
}

pub fn action(ui: &mut Ui, text: &str, active: bool) -> egui::Response {
    ui.add(
        Keycap::selectable(
            active,
            strong(text, 12.).color(if active { GOLD } else { BONE }),
        )
        .accent(if active { GOLD } else { NEON_BRIGHT }),
    )
}

pub fn tab(ui: &mut Ui, text: &str, selected: bool) -> egui::Response {
    ui.add(
        Keycap::selectable(
            selected,
            strong(text, 13.).color(if selected { NEON_BRIGHT } else { BONE }),
        )
        .min_size(vec2(76., 30.)),
    )
}

pub(crate) trait CockpitUi {
    fn keycap_menu<'a, R>(
        &mut self,
        text: impl egui::IntoAtoms<'a>,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> egui::InnerResponse<Option<R>>;
    fn keycap<'a>(&mut self, text: impl egui::IntoAtoms<'a>) -> egui::Response;
    fn small_keycap<'a>(&mut self, text: impl egui::IntoAtoms<'a>) -> egui::Response;
    fn select_keycap<'a>(
        &mut self,
        selected: bool,
        text: impl egui::IntoAtoms<'a>,
    ) -> egui::Response;
    fn select_keycap_value<'a, T: PartialEq>(
        &mut self,
        value: &mut T,
        choice: T,
        text: impl egui::IntoAtoms<'a>,
    ) -> egui::Response;
    fn keycap_toggle<'a>(
        &mut self,
        active: &mut bool,
        text: impl egui::IntoAtoms<'a>,
    ) -> egui::Response;
}

impl CockpitUi for Ui {
    fn keycap_menu<'a, R>(
        &mut self,
        text: impl egui::IntoAtoms<'a>,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        // Keep egui's submenu stack and pointer corridors for nested menus.
        if self.stack().contained_in(egui::UiKind::Menu) {
            return self.menu_button(text, contents);
        }
        let active = egui::Popup::is_id_open(self.ctx(), self.next_auto_id().with("popup"));
        let response = self.add(Keycap::selectable(active, text));
        let result = egui::Popup::menu(&response).gap(4.).show(contents);
        egui::InnerResponse::new(result.map(|inner| inner.inner), response)
    }

    fn keycap<'a>(&mut self, text: impl egui::IntoAtoms<'a>) -> egui::Response {
        self.add(Keycap::new(text))
    }

    fn small_keycap<'a>(&mut self, text: impl egui::IntoAtoms<'a>) -> egui::Response {
        self.add(Keycap::new(text).small())
    }

    fn select_keycap<'a>(
        &mut self,
        selected: bool,
        text: impl egui::IntoAtoms<'a>,
    ) -> egui::Response {
        self.add(Keycap::selectable(selected, text).left())
    }

    fn select_keycap_value<'a, T: PartialEq>(
        &mut self,
        value: &mut T,
        choice: T,
        text: impl egui::IntoAtoms<'a>,
    ) -> egui::Response {
        let mut response = self.select_keycap(*value == choice, text);
        if response.clicked() && *value != choice {
            *value = choice;
            response.mark_changed();
        }
        response
    }

    fn keycap_toggle<'a>(
        &mut self,
        active: &mut bool,
        text: impl egui::IntoAtoms<'a>,
    ) -> egui::Response {
        let mut response = self.add(Keycap::selectable(*active, text).led(NEON_BRIGHT));
        if response.clicked() {
            *active = !*active;
            response.mark_changed();
        }
        response
    }
}

/// A low-profile instrument tray, shared by Guide and Kweek.
pub(crate) fn titanium_panel<R>(
    ui: &mut Ui,
    contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    titanium_surface(ui, 8, contents)
}

pub(crate) fn titanium_strip<R>(
    ui: &mut Ui,
    contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    titanium_surface(ui, 2, contents)
}

pub(crate) fn titanium_key_strip(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let size = vec2(186., 30.);
    let frame = Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1., SOFT_LINE))
        .corner_radius(5)
        .inner_margin(Margin::symmetric(7, 3));
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(size);
            brushed_frame(ui, frame, 0.66, false, |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.spacing_mut().button_padding.x = 5.;
                contents(ui);
            });
        },
    );
}

fn titanium_surface<R>(
    ui: &mut Ui,
    vertical_padding: i8,
    contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let frame = Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1., LINE))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, vertical_padding));
    brushed_frame(ui, frame, 0.52, true, |ui| {
        ui.set_min_width(ui.available_width());
        contents(ui)
    })
}

pub(crate) fn gesture_pressure_bar(ui: &mut Ui, fill: f32, released: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4., OBSIDIAN);
    p.rect_stroke(rect, 4., Stroke::new(1., LINE), egui::StrokeKind::Inside);
    let well = rect.shrink(2.);
    let segments = (well.width() / 9.).max(1.).floor() as usize;
    for index in 0..segments {
        let start = index as f32 / segments as f32;
        let end = (index + 1) as f32 / segments as f32;
        let cell = egui::Rect::from_min_max(
            pos2(egui::lerp(well.x_range(), start), well.top()),
            pos2(egui::lerp(well.x_range(), end) - 2., well.bottom()),
        );
        let lit = (fill * segments as f32 - index as f32).clamp(0., 1.);
        let accent = if released && end >= fill { GOLD } else { NEON };
        if lit > 0. {
            p.rect_filled(cell.expand(1.), 2., accent.gamma_multiply(lit * 0.26));
        }
        p.rect_filled(cell, 1., INK.lerp_to_gamma(accent, lit));
    }
}

fn arrow_step(ui: &Ui, axis: [egui::Key; 2]) -> f32 {
    let (direction, fine) = ui.input_mut(|input| {
        let modifiers = if input.modifiers.shift {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        };
        let direction = input.count_and_consume_key(modifiers, axis[1]) as f32
            - input.count_and_consume_key(modifiers, axis[0]) as f32;
        (direction, modifiers.shift)
    });
    direction * if fine { 0.01 } else { 0.05 }
}

pub(crate) fn titanium_fader(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    value: &mut f32,
    width: f32,
    label: &str,
) -> egui::Response {
    let width = width.min(ui.available_width()).max(24.);
    let (_, rect) = ui.allocate_space(vec2(width, 24.));
    let mut response = ui.interact(rect, ui.make_persistent_id(id), Sense::click_and_drag());
    let rail = rect.shrink2(vec2(9., 9.));
    let previous = *value;
    if response.double_clicked() {
        *value = 0.5;
    } else if (response.clicked() || response.dragged())
        && let Some(pos) = response.interact_pointer_pos()
    {
        if ui.input(|input| input.modifiers.shift) && response.dragged() {
            *value += response.drag_delta().x / (rail.width() * 5.);
        } else {
            *value = (pos.x - rail.left()) / rail.width();
        }
    }
    if response.has_focus() {
        *value += arrow_step(ui, [egui::Key::ArrowLeft, egui::Key::ArrowRight]);
    }
    *value = value.clamp(0., 1.);
    if *value != previous {
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(*value), label));

    let p = ui.painter();
    p.rect_filled(rail.expand(2.), 4., OBSIDIAN);
    p.rect_stroke(
        rail.expand(2.),
        4.,
        Stroke::new(1., LINE),
        egui::StrokeKind::Inside,
    );
    recessed_bevel(p, rail.expand(2.), 4.);
    for step in 0..=10 {
        let x = egui::lerp(rail.x_range(), step as f32 / 10.);
        p.vline(
            x,
            rail.top() - 3. ..=rail.top() - 1.,
            Stroke::new(1., FAINT),
        );
    }
    let x = egui::lerp(rail.x_range(), *value);
    let lit = egui::Rect::from_min_max(rail.min, pos2(x, rail.bottom()));
    p.rect_filled(lit.expand2(vec2(0., 1.)), 3., NEON_SOFT);
    p.rect_filled(lit, 2., NEON);
    let thumb = egui::Rect::from_center_size(pos2(x, rect.center().y + 0.5), vec2(14., 18.));
    let travel = paint_tactile_keycap(
        ui,
        thumb,
        response.id,
        3.,
        response.dragged(),
        response.hovered() || response.has_focus(),
        response.is_pointer_button_down_on(),
        response.clicked(),
        NEON,
    );
    p.vline(
        x,
        (thumb.top() + 4. + travel)..=(thumb.bottom() - 4. + travel),
        Stroke::new(
            1.,
            if response.dragged() {
                GOLD
            } else {
                NEON_BRIGHT
            },
        ),
    );
    response
}

pub(crate) fn gold_switch(ui: &mut Ui, title: &str, active: bool) -> egui::Response {
    ui.add(Keycap::selectable(active, title).small().led(GOLD))
}

pub(crate) fn cycle_ring(ui: &mut Ui, label: &str, turn: f32, held: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(78., 78.), Sense::hover());
    let center = rect.center();
    let p = ui.painter_at(rect);
    let stroke = |width, color| Stroke::new(width, color);
    p.circle_filled(center + vec2(0., 2.), 36., OBSIDIAN);
    p.circle(center, 35., PANEL, stroke(1.3, LINE));
    p.circle_stroke(
        center - vec2(0., 0.7),
        33.7,
        stroke(1., STEEL_SPECULAR.gamma_multiply(0.35)),
    );
    p.circle(center, 29., OBSIDIAN, stroke(1.1, SOFT_LINE));
    for i in 0..24 {
        let dir =
            Vec2::angled(std::f32::consts::TAU * i as f32 / 24. - std::f32::consts::FRAC_PI_2);
        p.line_segment([center + dir * 30., center + dir * 33.], stroke(0.8, MUTED));
    }
    let arc: Vec<_> = (0..=48)
        .map(|i| {
            center
                + 26.
                    * Vec2::angled(
                        std::f32::consts::TAU * turn.clamp(0., 1.) * i as f32 / 48.
                            - std::f32::consts::FRAC_PI_2,
                    )
        })
        .collect();
    if turn > 0. {
        p.add(egui::Shape::line(arc.clone(), stroke(7., NEON_GLOW)));
        p.add(egui::Shape::line(arc, stroke(2., NEON)));
    }
    let notch = [center - vec2(0., 35.), center - vec2(0., 27.)];
    p.line_segment(notch, stroke(7., GOLD.gamma_multiply(0.25)));
    p.line_segment(notch, stroke(2., GOLD));
    p.text(
        center,
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(8.5),
        if held { BONE } else { GOLD },
    );
    response
}

pub(crate) fn titanium_dial(
    ui: &mut Ui,
    value: &mut f32,
    default: f32,
    label: &str,
) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(62., 49.), Sense::click_and_drag());
    let previous = *value;
    if response.double_clicked() {
        *value = default;
    } else if response.dragged() {
        let delta = response.drag_delta();
        let fine = ui.input(|input| input.modifiers.shift);
        *value += (delta.x - delta.y) * if fine { 0.0015 } else { 0.008 };
    }
    if response.has_focus() {
        *value += arrow_step(ui, [egui::Key::ArrowDown, egui::Key::ArrowUp]);
    }
    *value = value.clamp(0., 1.);
    if *value != previous {
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(*value), label));
    paint_rotary(ui, &response, rect.center(), 23., *value);
    response
}

pub(crate) fn harmony_compass(ui: &mut Ui, xy: &mut [f64; 2], hearing: bool) -> egui::Response {
    use egui::{Align2, StrokeKind};
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 119.), Sense::click_and_drag());
    let field = rect.shrink2(vec2((rect.width() * 0.18).min(106.), 16.));
    let previous = *xy;
    if (response.clicked() || response.dragged() || response.is_pointer_button_down_on())
        && let Some(pos) = response.interact_pointer_pos()
    {
        *xy = [
            f64::from(((pos.x - field.left()) / field.width()).clamp(0., 1.)),
            f64::from(((field.bottom() - pos.y) / field.height()).clamp(0., 1.)),
        ];
    }
    if response.has_focus() {
        for (coordinate, axis) in xy.iter_mut().zip([
            [egui::Key::ArrowLeft, egui::Key::ArrowRight],
            [egui::Key::ArrowDown, egui::Key::ArrowUp],
        ]) {
            *coordinate = (*coordinate + f64::from(arrow_step(ui, axis))).clamp(0., 1.);
        }
    }
    if *xy != previous {
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), "Harmoniekompas")
    });

    let p = ui.painter();
    p.rect_filled(rect.translate(vec2(0., 2.)), 7., OBSIDIAN);
    p.rect_filled(rect, 7., Color32::from_rgb(17, 15, 25));
    let glass = rect.shrink(3.);
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        (glass.left_top(), Color32::from_rgb(32, 24, 48)),
        (glass.right_top(), Color32::from_rgb(42, 30, 65)),
        (glass.right_bottom(), Color32::from_rgb(23, 20, 38)),
        (glass.left_bottom(), Color32::from_rgb(20, 17, 29)),
    ] {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
    p.rect_stroke(
        rect.shrink(2.),
        6.,
        Stroke::new(1., SOFT_LINE),
        StrokeKind::Inside,
    );
    paint_neon_halo(
        p,
        rect.shrink(1.),
        7.,
        hearing,
        response.hovered() || response.has_focus(),
    );
    let grid = Stroke::new(1., NEON_BRIGHT.gamma_multiply(0.10));
    for n in 0..=12 {
        let x = egui::lerp(field.x_range(), n as f32 / 12.);
        p.vline(x, field.y_range(), grid);
    }
    for n in 0..=5 {
        let y = egui::lerp(field.y_range(), n as f32 / 5.);
        p.hline(field.x_range(), y, grid);
    }
    for (pos, align, label) in [
        (
            rect.left_center() + vec2(12., 0.),
            Align2::LEFT_CENTER,
            "Donker / Spiegel",
        ),
        (
            rect.right_center() + vec2(-12., 0.),
            Align2::RIGHT_CENTER,
            "Lydisch / Licht",
        ),
        (
            rect.center_bottom() + vec2(0., -5.),
            Align2::CENTER_BOTTOM,
            "Open (3)",
        ),
        (
            rect.center_top() + vec2(0., 4.),
            Align2::CENTER_TOP,
            "Dicht (8)",
        ),
    ] {
        p.text(pos, align, label, FontId::proportional(11.), BONE);
    }
    let point = pos2(
        egui::lerp(field.x_range(), xy[0] as f32),
        egui::lerp(field.y_range(), 1. - xy[1] as f32),
    );
    let beam = Stroke::new(1., NEON_SOFT);
    p.hline(field.x_range(), point.y, beam);
    p.vline(point.x, field.y_range(), beam);
    for radius in [17., 12., 8.] {
        p.circle_filled(point, radius, NEON_GLOW.gamma_multiply(0.50));
    }
    p.circle_stroke(point, 8., Stroke::new(1.3, NEON_BRIGHT));
    p.circle_filled(point, 3.5, if hearing { GOLD } else { NEON_BRIGHT });
    response
}

pub fn paint_rotary(
    ui: &Ui,
    response: &egui::Response,
    center: egui::Pos2,
    radius: f32,
    value: f32,
) {
    let p = ui.painter();
    let engaged = response.hovered() || response.dragged() || response.has_focus();
    let glow = ui
        .ctx()
        .animate_bool_with_time(response.id.with("dial"), engaged, 0.14);
    let lift = 1.4
        * ui.ctx()
            .animate_bool_with_time(response.id.with("sink"), response.dragged(), 0.07);
    let value = ui.ctx().animate_value_with_time(
        response.id.with("dial_angle"),
        value,
        if response.dragged() { 0.045 } else { 0.12 },
    );
    let cap = center + vec2(0., lift);
    let point = |center: egui::Pos2, position: f32, r: f32| {
        let angle = std::f32::consts::TAU * (0.375 + 0.75 * position);
        center + vec2(angle.cos(), angle.sin()) * r
    };
    let arc = |center, start, length, radius| -> Vec<_> {
        (0..=28)
            .map(|i| point(center, start + length * i as f32 / 28., radius))
            .collect()
    };
    p.circle_filled(cap + vec2(0., 2.7 - lift), radius * 0.81 + 1., OBSIDIAN);
    p.circle_filled(
        cap,
        radius * 0.79,
        PANEL.lerp_to_gamma(RAISED, 0.5 + 0.5 * glow),
    );
    p.circle_filled(
        cap - vec2(0., radius * 0.08),
        radius * 0.66,
        RAISED.lerp_to_gamma(STEEL_SPECULAR, 0.07 + 0.06 * glow),
    );
    p.circle_stroke(
        cap,
        radius * 0.80,
        Stroke::new(1.2, LINE.lerp_to_gamma(NEON, glow)),
    );
    p.add(egui::Shape::line(
        arc(cap, 0.20, 0.34, radius * 0.69),
        Stroke::new(
            1.15,
            STEEL_SPECULAR
                .lerp_to_gamma(NEON_BRIGHT, glow * 0.45)
                .gamma_multiply(0.32 + 0.26 * glow),
        ),
    ));
    p.add(egui::Shape::line(
        arc(center, 0., 1., radius),
        Stroke::new(1.2, SOFT_LINE),
    ));
    if value > 0. {
        let sweep = arc(center, 0., value, radius);
        if glow > 0.05 {
            p.add(egui::Shape::line(
                sweep.clone(),
                Stroke::new(3.6, NEON_GLOW.gamma_multiply(0.38 + 0.62 * glow)),
            ));
        }
        p.add(egui::Shape::line(
            sweep,
            Stroke::new(1.5, NEON.lerp_to_gamma(NEON_BRIGHT, glow)),
        ));
    }
    let highlight = cap + vec2(-0.30 * radius, -0.36 * radius);
    for (size, strength) in [(0.23, 0.06), (0.14, 0.09), (0.075, 0.16)] {
        p.circle_filled(
            highlight,
            radius * size,
            STEEL_SPECULAR.gamma_multiply(strength),
        );
    }
    let start = point(cap, value, radius * 0.32);
    let tip = point(cap, value, radius * 0.64);
    p.line_segment([start, tip], Stroke::new(3., OBSIDIAN));
    p.line_segment(
        [start + vec2(0.5, 0.5), tip + vec2(0.5, 0.5)],
        Stroke::new(1.2, BONE),
    );
}

#[derive(Clone, Copy)]
pub enum Glyph {
    Record,
}

pub fn glyph_button(ui: &mut Ui, glyph: Glyph, active: bool, name: &str) -> egui::Response {
    let id = egui::IdSalt::new("record");
    let accent = if active { CLIP } else { BONE };
    let result = Keycap::selectable(active, egui::Atom::custom(id, vec2(16., 16.)))
        .min_size(vec2(28., 25.))
        .accent(accent)
        .small()
        .atom_ui(ui);
    if let Some(rect) = result.rect(id) {
        paint_glyph(ui, rect.center(), glyph, accent);
    }
    result.response.on_hover_text(name)
}

pub fn paint_glyph(ui: &Ui, center: egui::Pos2, glyph: Glyph, color: Color32) {
    match glyph {
        Glyph::Record => ui.painter().circle_filled(center, 4.3, color),
    };
}

pub fn meter(ui: &mut Ui, peak: [f32; 2], size: Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let y = (size.y - 3.) / 2.;
    for (i, p) in peak.into_iter().enumerate() {
        let top = rect.top() + i as f32 * (y + 3.);
        let rail = egui::Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), y));
        ui.painter().rect_filled(rail, 2., DARK);
        let db = 20. * p.max(0.001).log10();
        let lit = ((db + 60.) / 60.).clamp(0., 1.);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rail.min, vec2(rail.width() * lit, y)),
            2.,
            if p >= 1. { CLIP } else { GOLD },
        );
        if p >= 1. {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(pos2(rail.right() - 3., rail.top()), rail.max),
                0.,
                BONE,
            );
        }
    }
    response.on_hover_text(format!(
        "Peak {:.1} dBFS{}",
        20. * peak[0].max(peak[1]).max(0.00001).log10(),
        if peak.into_iter().any(|p| p >= 1.) {
            " · clipping"
        } else {
            ""
        }
    ))
}

pub fn text_field(
    ui: &mut Ui,
    id: egui::Id,
    current: &str,
    width: f32,
    hint: &str,
) -> Option<String> {
    text_field_response(ui, id, current, width, hint).0
}

pub(crate) fn text_field_response(
    ui: &mut Ui,
    id: egui::Id,
    current: &str,
    width: f32,
    hint: &str,
) -> (Option<String>, egui::Response) {
    let mut text = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| current.into());
    let was = text.clone();
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .desired_width(width)
            .font(FontId::proportional(12.))
            .margin(vec2(3., 2.))
            .hint_text(hint),
    );
    let done = response.lost_focus()
        || (response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
    if done {
        response.surrender_focus();
    }
    if done || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.data_mut(|d| d.remove::<String>(id));
    } else if response.has_focus() || text != was {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    let edited = (done && text != current && !ui.input(|i| i.key_pressed(egui::Key::Escape)))
        .then_some(text);
    (edited, response)
}

/// Compact progress keys in the Guide header. Holding over a key reveals its musical task.
pub(crate) fn plan_arc(
    ui: &mut Ui,
    plan: &nada_core::GuidePlan,
    selected: Option<&str>,
) -> Option<usize> {
    let selected = selected.or_else(|| plan.active_step().map(|step| step.id.as_str()));
    let mut picked = None;
    for (index, step) in plan.steps.iter().enumerate() {
        let current = selected == Some(&step.id);
        let done = step.choice.is_some();
        let (status, text, accent) = if step.skipped {
            (
                "Overgeslagen",
                format!("{} · overgeslagen", step.title),
                MUTED,
            )
        } else if done {
            ("Afgerond", format!("✓ {}", step.title), GOLD)
        } else if current {
            ("Huidige stap", step.title.clone(), NEON)
        } else {
            ("Te doen", step.title.clone(), MUTED)
        };
        if ui
            .add(Keycap::selectable(current, text).small().led(accent))
            .on_hover_text(format!("{status} · {}", step.task))
            .clicked()
        {
            picked = Some(index);
        }
    }
    picked
}

/// The actual stream supplies the points of light as the drawing takes shape.
pub(crate) fn paint_resonance_portal(ui: &mut Ui, received: usize) {
    use std::f32::consts::TAU;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 157.), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 12., FIELD);
    let t = ui.input(|input| input.time) as f32;
    let center = rect.center();
    let radius = (rect.width() * 0.28).min(93.);
    let point = |angle: f32, r: f32, y: f32| center + vec2(angle.cos() * r, angle.sin() * r * y);
    for layer in 0..4 {
        let l = layer as f32;
        let r = radius * (0.53 + l * 0.15);
        let rotation = t * [0.52, -0.78, 0.32, -0.21][layer];
        let hue = if layer % 2 == 0 { NEON_BRIGHT } else { GOLD };
        let points = (0..=96)
            .map(|i| {
                let a = i as f32 / 96. * TAU;
                point(a, r * (1. + 0.045 * (a * 8. + rotation).sin()), 0.67)
            })
            .collect::<Vec<_>>();
        for (width, light) in [(8., 0.07), (3., 0.24), (0.8, 0.7)] {
            p.add(egui::Shape::line(
                points.clone(),
                Stroke::new(width, hue.gamma_multiply(light)),
            ));
        }
        for index in 0..8 {
            let angle = index as f32 / 8. * TAU + rotation;
            let pos = point(angle, r, 0.67);
            let neighbor = point(angle + TAU * 3. / 8., r, 0.67);
            p.line_segment([pos, neighbor], Stroke::new(0.65, hue.gamma_multiply(0.27)));
            p.circle_filled(pos, 4., hue.gamma_multiply(0.17));
            p.circle_filled(pos, 1.5, hue);
        }
    }
    for root in nada_core::e8_ontology::roots() {
        let (ring, _) = nada_core::e8_ontology::coxeter_ring(root);
        let [x, y] = nada_core::e8_ontology::coxeter_xy(root);
        let rotation = if ring % 2 == 0 { t * 0.18 } else { t * -0.23 };
        let (sin, cos) = rotation.sin_cos();
        let star = center + vec2(x * cos - y * sin, (x * sin + y * cos) * 0.72) * radius;
        p.circle_filled(
            star,
            0.9,
            if ring % 2 == 0 { NEON_BRIGHT } else { GOLD }.gamma_multiply(0.40),
        );
    }
    let wave = (0..=120)
        .map(|i| {
            let x = i as f32 / 120.;
            let envelope = (x * std::f32::consts::PI).sin();
            pos2(
                egui::lerp(rect.shrink2(vec2(15., 0.)).x_range(), x),
                center.y
                    + envelope
                        * (12. + 5. * (t * 1.8).sin())
                        * ((TAU * x * 5. - t * 3.).sin() + 0.35 * (TAU * x * 9. + t).sin()),
            )
        })
        .collect::<Vec<_>>();
    for (width, color) in [(8., NEON_GLOW), (3., NEON), (0.9, GOLD)] {
        p.add(egui::Shape::line(wave.clone(), Stroke::new(width, color)));
    }
    for index in 0..(received / 42 + usize::from(received > 0)).min(8) {
        let pos = wave[12 + index * 13];
        p.circle_filled(pos, 9., GOLD.gamma_multiply(0.2));
        p.circle_filled(pos, 3., GOLD);
        p.circle_filled(pos, 1.3, BONE);
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(16));
}

pub(crate) fn paint_preview_strip(p: &egui::Painter, rect: egui::Rect) {
    let rect = rect.shrink(1.5);
    let stroke = Stroke::new(1.2, GOLD);
    for (from, to) in [
        (rect.left_top(), rect.right_top()),
        (rect.right_top(), rect.right_bottom()),
        (rect.right_bottom(), rect.left_bottom()),
        (rect.left_bottom(), rect.left_top()),
    ] {
        let length = from.distance(to);
        if length <= 0. {
            continue;
        }
        let direction = (to - from) / length;
        for start in (0..length as usize).step_by(9) {
            let start = start as f32;
            p.line_segment(
                [
                    from + direction * start,
                    from + direction * (start + 5.).min(length),
                ],
                stroke,
            );
        }
    }
}

pub(crate) fn preview_badge() -> RichText {
    strong("PROEF", 10.).color(GOLD)
}

pub(crate) fn library_plate(
    ui: &mut Ui,
    size: Vec2,
    playing: bool,
    contents: impl FnOnce(&mut Ui),
) {
    let (_, rect) = ui.allocate_space(size);
    let clip = rect.intersect(ui.clip_rect());
    let painter = ui.painter_at(clip);
    let hovered = ui.rect_contains_pointer(rect);
    painter.rect_filled(rect, 7., PANEL.gamma_multiply(0.94));
    paint_brushed_surface(ui, clip, 6., 0.72, false);
    painter.hline(
        rect.left() + 7. ..=rect.right() - 7.,
        rect.top() + 1.5,
        Stroke::new(1., STEEL_SPECULAR.gamma_multiply(0.19)),
    );
    painter.rect_stroke(
        rect,
        7.,
        Stroke::new(1., if playing || hovered { NEON } else { LINE }),
        egui::StrokeKind::Inside,
    );
    painter.hline(
        rect.left() + 6. ..=rect.right() - 6.,
        rect.bottom() - 1.5,
        Stroke::new(1.5, OBSIDIAN),
    );
    if playing || hovered {
        paint_neon_halo(&painter, rect.shrink(1.), 6., playing, hovered);
    }
    let mut inset = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(7., 4.))));
    inset.set_clip_rect(clip);
    contents(&mut inset);
}

pub(crate) fn library_scope(ui: &mut Ui, peaks: &[u8], progress: Option<f32>) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width().max(18.), 20.), Sense::drag());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4., OBSIDIAN);
    p.rect_stroke(
        rect,
        4.,
        Stroke::new(1., SOFT_LINE),
        egui::StrokeKind::Inside,
    );
    let graph = rect.shrink2(vec2(4., 3.));
    let center = graph.center().y;
    p.hline(graph.x_range(), center, Stroke::new(1., SOFT_LINE));
    let columns = graph.width().max(1.) as usize;
    let stride = peaks.len().div_ceil(columns).max(1);
    let bins = peaks.len().div_ceil(stride).max(1) as f32;
    let scale = f32::from(peaks.iter().copied().max().unwrap_or(0).max(9));
    for (i, chunk) in peaks.chunks(stride).enumerate() {
        let x = graph.left() + (i as f32 + 0.5) * graph.width() / bins;
        let level = f32::from(chunk.iter().copied().max().unwrap_or(0)) / scale;
        let amplitude = (level.sqrt() * graph.height() * 0.49).max(0.45);
        p.vline(
            x,
            center - amplitude..=center + amplitude,
            Stroke::new(
                1.,
                if progress.is_some() {
                    NEON_BRIGHT
                } else {
                    MUTED
                },
            ),
        );
    }
    if let Some(progress) = progress {
        let x = egui::lerp(graph.x_range(), progress.clamp(0., 1.));
        p.vline(x, graph.y_range(), Stroke::new(4., NEON_GLOW));
        p.vline(x, graph.y_range(), Stroke::new(1.4, NEON));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    response
}
