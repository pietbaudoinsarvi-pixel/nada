use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Sense, Stroke, TextStyle, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

pub const OBSIDIAN: Color32 = Color32::from_rgb(14, 16, 20);
pub const DARK: Color32 = Color32::from_rgb(20, 22, 27);
pub const INK: Color32 = Color32::from_rgb(25, 28, 34);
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
const STEEL_SPECULAR: Color32 = Color32::from_rgb(205, 214, 228);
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
    style.animation_time = 0.14;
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
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(185),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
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
pub fn paint_brushed_surface(
    ui: &Ui,
    rect: egui::Rect,
    radius: f32,
    strength: f32,
    top_neon_accent: bool,
) {
    if rect.width() < 2. || rect.height() < 2. {
        return;
    }
    let tex = brushed_metal_texture(ui.ctx());
    let uv = egui::Rect::from_min_max(
        pos2(rect.left() / 256., rect.top() / 256.),
        pos2(rect.right() / 256., rect.bottom() / 256.),
    );
    let tint = Color32::from_white_alpha((strength.clamp(0., 1.) * 255.) as u8);
    let p = ui.painter_at(rect);
    p.add(egui::epaint::RectShape::filled(rect, radius, tint).with_texture(tex.id(), uv));
    let inset = (radius + 1.).min(rect.width() * 0.4);
    p.line_segment(
        [
            pos2(rect.left() + inset, rect.top() + 0.8),
            pos2(rect.right() - inset, rect.top() + 0.8),
        ],
        Stroke::new(
            1.0,
            if top_neon_accent {
                NEON_SOFT
            } else {
                STEEL_SPECULAR.gamma_multiply(0.14)
            },
        ),
    );
    if top_neon_accent {
        let mid_w = (rect.width() * 0.28).clamp(36., 180.);
        let cx = rect.center().x;
        p.line_segment(
            [
                pos2(cx - mid_w * 0.5, rect.top() + 1.0),
                pos2(cx + mid_w * 0.5, rect.top() + 1.0),
            ],
            Stroke::new(2.2, NEON_GLOW),
        );
        p.line_segment(
            [
                pos2(cx - mid_w * 0.45, rect.top() + 1.0),
                pos2(cx + mid_w * 0.45, rect.top() + 1.0),
            ],
            Stroke::new(1.0, NEON_BRIGHT.gamma_multiply(0.85)),
        );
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
    let lift = 2.6 * (1. - 0.72 * press);
    p.rect_filled(rect.translate(vec2(0., 2.2)), radius, OBSIDIAN);
    let glow = (0.52 * hover + 0.44 * active + 0.45 * pulse).min(1.);
    if glow > 0.01 {
        p.rect_stroke(
            rect.expand(2.2),
            radius + 2.,
            Stroke::new(1.6, NEON_GLOW.gamma_multiply(glow * 0.85)),
            Outside,
        );
        p.rect_stroke(
            rect.expand(1.0),
            radius + 0.9,
            Stroke::new(1.15, accent.gamma_multiply(glow * 0.28)),
            Outside,
        );
    }
    p.rect_filled(
        face.translate(vec2(0., lift)),
        radius,
        DARK.lerp_to_gamma(SOFT_LINE, 0.65),
    );
    let fill = RAISED
        .lerp_to_gamma(NEON_DEEP, (0.55 * hover + 0.65 * active).min(0.85))
        .lerp_to_gamma(PRESSED, press * 0.78);
    let edge = LINE
        .lerp_to_gamma(NEON, hover.max(active) * 0.85)
        .lerp_to_gamma(accent, (active * 0.62 + press * 0.35).min(1.));
    p.rect_filled(face, radius, fill);
    // Fine horizontal brushed-aluminum grain across the machined keycap face.
    let tex = brushed_metal_texture(ctx);
    let uv = egui::Rect::from_min_max(
        pos2(face.left() / 256., face.top() / 256.),
        pos2(face.right() / 256., face.bottom() / 256.),
    );
    p.add(
        egui::epaint::RectShape::filled(face, radius, Color32::from_white_alpha(205))
            .with_texture(tex.id(), uv),
    );
    p.rect_stroke(face, radius, Stroke::new(1.05 + 0.25 * glow, edge), Inside);
    let inset = (radius + 1.).min(face.width() * 0.38);
    let specular = STEEL_SPECULAR.lerp_to_gamma(accent, (hover * 0.35 + active * 0.45).min(0.7));
    p.line_segment(
        [
            pos2(face.left() + inset, face.top() + 1.4),
            pos2(face.right() - inset, face.top() + 1.4),
        ],
        Stroke::new(
            1.,
            specular.gamma_multiply(0.24 + 0.18 * hover * (1. - 0.65 * press)),
        ),
    );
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

/// An egui atom layout keeps tab focus, accessibility and stable hit targets as the face moves.
pub(crate) struct Keycap<'a> {
    layout: egui::WidgetAtom<'a>,
    selected: Option<bool>,
    led: bool,
    mic_level: Option<f32>,
    accent: Color32,
    radius: f32,
    compact: bool,
    keyboard: Option<(bool, bool)>,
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
            led: false,
            mic_level: None,
            accent: NEON_BRIGHT,
            radius: 6.,
            compact: false,
            keyboard: None,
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
                right: x_pad,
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
        if !ui.is_rect_visible(response.rect) {
            return egui::WidgetAtomResponse::empty(response);
        }
        let active = self.selected.unwrap_or(false);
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
                face.min + vec2(7., 7.)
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
            Stroke::new(1.5, NEON.lerp_to_gamma(GOLD, glow)),
        ));
    }
    let tip = point(cap, value, radius * 0.55);
    p.circle_filled(tip, 3.0, NEON_GLOW.gamma_multiply(0.35 + 0.65 * glow));
    p.circle_filled(tip, 1.45, GOLD);
}

#[derive(Clone, Copy)]
pub enum Glyph {
    Record,
}

pub fn glyph_button(ui: &mut Ui, glyph: Glyph, active: bool, name: &str) -> egui::Response {
    let id = egui::IdSalt::new("record");
    let result = Keycap::selectable(active, egui::Atom::custom(id, vec2(16., 16.)))
        .min_size(vec2(28., 25.))
        .accent(if active { CLIP } else { NEON_BRIGHT })
        .small()
        .atom_ui(ui);
    if let Some(rect) = result.rect(id) {
        paint_glyph(ui, rect.center(), glyph, if active { CLIP } else { BONE });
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
    (done && text != current && !ui.input(|i| i.key_pressed(egui::Key::Escape))).then_some(text)
}

/// One musical route, shared by Start and Guide. Choices stay visible on their own keys.
pub(crate) fn plan_arc(
    ui: &mut Ui,
    plan: &nada_core::GuidePlan,
    selected: Option<&str>,
) -> Option<String> {
    let selected = selected.or_else(|| plan.active_step().map(|step| step.id.as_str()));
    let mut picked = None;
    cockpit_frame(false).inner_margin(9).show(ui, |ui| {
        paint_brushed_surface(ui, ui.max_rect(), 8., 0.72, true);
        ui.set_width(ui.available_width());
        egui::ScrollArea::horizontal()
            .id_salt("plan_arc")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                ui.horizontal(|ui| {
                    for (index, step) in plan.steps.iter().enumerate() {
                        if index > 0 {
                            let (wire, _) = ui.allocate_exact_size(vec2(17., 25.), Sense::hover());
                            for (width, color) in [(6., NEON_GLOW), (2., NEON), (0.7, GOLD)] {
                                ui.painter().hline(
                                    wire.x_range(),
                                    wire.center().y,
                                    Stroke::new(width, color),
                                );
                            }
                        }
                        let active = selected == Some(&step.id);
                        let accent = if active || step.choice.is_some() {
                            GOLD
                        } else {
                            NEON_BRIGHT
                        };
                        let title = match &step.choice {
                            Some(choice) => format!("{} · {choice}", step.title),
                            None if step.skipped => format!("{} · Overgeslagen", step.title),
                            None => step.title.clone(),
                        };
                        let key = ui
                            .add(
                                Keycap::selectable(
                                    active || step.choice.is_some(),
                                    strong(&title, 12.).color(if active { GOLD } else { BONE }),
                                )
                                .min_size(vec2(88., 33.))
                                .led(accent),
                            )
                            .on_hover_text(&step.task);
                        if active {
                            paint_neon_halo(ui.painter(), key.rect, 6., true, false);
                        }
                        if key.clicked() {
                            picked = Some(step.id.clone());
                        }
                    }
                });
            });
    });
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

pub(crate) fn cockpit_fader(
    ui: &mut Ui,
    name: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    reset: f64,
    unit: &str,
) -> egui::Response {
    let old = *value;
    let low = *range.start();
    let span = range.end() - low;
    ui.horizontal(|ui| {
        ui.add_sized(vec2(52., 17.), egui::Label::new(small(name)).truncate());
        let width = (ui.available_width() - 59.).clamp(21., 116.);
        let (rail, mut response) =
            ui.allocate_exact_size(vec2(width, 21.), Sense::click_and_drag());
        let travel = rail.shrink2(vec2(5., 0.));
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.double_clicked() {
            *value = reset;
        } else if response.dragged() {
            let fine = ui.input(|input| if input.modifiers.shift { 0.1 } else { 1. });
            *value = (*value + span * f64::from(response.drag_delta().x / travel.width() * fine))
                .clamp(low, *range.end());
        } else if response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            *value = low
                + span * f64::from(((pointer.x - travel.left()) / travel.width()).clamp(0., 1.));
        } else if response.has_focus() {
            let step = ui.input(|input| {
                let pressed = input.num_presses(egui::Key::ArrowRight) as f64
                    - input.num_presses(egui::Key::ArrowLeft) as f64;
                pressed * if input.modifiers.shift { 0.001 } else { 0.01 }
            });
            *value = (*value + span * step).clamp(low, *range.end());
        }
        if old != *value {
            response.mark_changed();
        }
        response.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), *value, name));
        let p = ui.painter();
        let y = rail.center().y;
        let x = egui::lerp(
            travel.x_range(),
            ((*value - low) / span).clamp(0., 1.) as f32,
        );
        let groove =
            egui::Rect::from_min_max(pos2(rail.left(), y - 4.), pos2(rail.right(), y + 4.));
        p.rect_filled(groove, 4., OBSIDIAN);
        p.rect_stroke(
            groove,
            4.,
            Stroke::new(1., SOFT_LINE),
            egui::StrokeKind::Inside,
        );
        p.line_segment([pos2(travel.left(), y), pos2(x, y)], Stroke::new(2.5, GOLD));
        let cap = egui::Rect::from_center_size(pos2(x, y), vec2(11., 16.));
        paint_tactile_keycap(
            ui,
            cap,
            response.id,
            3.,
            response.dragged(),
            response.hovered() || response.has_focus(),
            response.is_pointer_button_down_on(),
            response.clicked(),
            NEON_BRIGHT,
        );
        p.hline(cap.shrink(3.).x_range(), y, Stroke::new(1.1, GOLD));
        let shown = if unit == "%" {
            format!("{:.0}%", *value * 100.)
        } else {
            format!("{value:.0} {unit}")
        };
        frame(FIELD, 4, 1).corner_radius(6).show(ui, |ui| {
            ui.label(small(shown).color(GOLD));
        });
        response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
    })
    .inner
}
