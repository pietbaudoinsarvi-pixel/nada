use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Sense, Stroke, TextStyle, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

pub const OBSIDIAN: Color32 = Color32::from_rgb(22, 20, 19);
pub const INK: Color32 = Color32::from_rgb(34, 30, 27);
pub const DARK: Color32 = Color32::from_rgb(26, 23, 21);
pub const PANEL: Color32 = Color32::from_rgb(41, 36, 32);
pub const RAISED: Color32 = Color32::from_rgb(51, 45, 40);
pub const LINE: Color32 = Color32::from_rgb(65, 57, 50);
pub const SOFT_LINE: Color32 = Color32::from_rgb(53, 46, 41);
pub const BONE: Color32 = Color32::from_rgb(242, 234, 218);
pub const MUTED: Color32 = Color32::from_rgb(177, 163, 146);
pub const FAINT: Color32 = Color32::from_rgb(143, 129, 114);
pub const SAFFRON: Color32 = Color32::from_rgb(192, 138, 55);
pub const GOLD: Color32 = Color32::from_rgb(220, 172, 103);
pub const CLIP: Color32 = Color32::from_rgb(219, 118, 100);
pub const FIELD: Color32 = Color32::from_rgb(29, 25, 22);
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
    v.window_stroke = Stroke::new(1.0_f32, LINE);
    // Soft elevation shadows for floating modals & popups; crisp 1px strokes for structure.
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };
    // Concentric radii: 12px outer windows/cards -> 7px menus -> 5px inner controls.
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(7);
    v.override_text_color = Some(BONE);
    v.selection.bg_fill = SAFFRON.gamma_multiply(0.43);
    v.selection.stroke = Stroke::new(1.0_f32, GOLD);
    v.hyperlink_color = GOLD;
    v.warn_fg_color = GOLD;
    v.error_fg_color = GOLD;
    for (widget, background, edge, foreground) in [
        (&mut v.widgets.noninteractive, INK, LINE, MUTED),
        (&mut v.widgets.inactive, RAISED, LINE, BONE),
        (
            &mut v.widgets.hovered,
            Color32::from_rgb(67, 57, 45),
            SAFFRON,
            BONE,
        ),
        (
            &mut v.widgets.active,
            Color32::from_rgb(78, 61, 42),
            SAFFRON,
            BONE,
        ),
        (&mut v.widgets.open, RAISED, SAFFRON, BONE),
    ] {
        widget.weak_bg_fill = background;
        widget.bg_fill = background;
        widget.bg_stroke = Stroke::new(1.0_f32, edge);
        widget.fg_stroke = Stroke::new(1.0_f32, foreground);
        widget.corner_radius = CornerRadius::same(5);
        widget.expansion = 0.;
    }
    // Subtle physical press-in on active controls (tactile feedback without hover jitter).
    v.widgets.active.expansion = -0.6;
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
pub fn action(ui: &mut Ui, text: &str, active: bool) -> egui::Response {
    let text = strong(text, 12.).color(if active { INK } else { BONE });
    ui.add(
        egui::Button::new(text)
            .fill(if active { SAFFRON } else { RAISED })
            .stroke(Stroke::new(1.0_f32, if active { SAFFRON } else { LINE })),
    )
}
pub fn tab(ui: &mut Ui, text: &str, selected: bool) -> egui::Response {
    let response = ui.add(
        egui::Button::new(strong(text, 13.).color(if selected { GOLD } else { MUTED }))
            .frame(false)
            .min_size(vec2(76., 30.)),
    );
    if selected {
        let r = response.rect;
        ui.painter().line_segment(
            [
                pos2(r.left() + 8., r.bottom()),
                pos2(r.right() - 8., r.bottom()),
            ],
            Stroke::new(2.0_f32, SAFFRON),
        );
    }
    response
}

#[derive(Clone, Copy)]
pub enum Glyph {
    Play,
    Stop,
    Record,
    Prompt,
}

pub fn glyph_button(ui: &mut Ui, glyph: Glyph, active: bool, name: &str) -> egui::Response {
    let response = ui.add(
        egui::Button::new("")
            .min_size(vec2(28., 25.))
            .fill(if active { SAFFRON } else { RAISED }),
    );
    paint_glyph(
        ui,
        response.rect.center(),
        glyph,
        if active { INK } else { BONE },
    );
    response.on_hover_text(name)
}

pub fn paint_glyph(ui: &Ui, center: egui::Pos2, glyph: Glyph, color: Color32) {
    let p = ui.painter();
    match glyph {
        // Optical centering (+1.2 px right) so the Play triangle's visual mass sits dead-center.
        Glyph::Play => p.add(egui::Shape::convex_polygon(
            vec![
                center + vec2(-2.8, -5.),
                center + vec2(6.2, 0.),
                center + vec2(-2.8, 5.),
            ],
            color,
            Stroke::NONE,
        )),
        Glyph::Stop => p.rect_filled(
            egui::Rect::from_center_size(center, vec2(8., 8.)),
            1.,
            color,
        ),
        Glyph::Record => p.circle_filled(center, 4.3, color),
        Glyph::Prompt => p.add(egui::Shape::convex_polygon(
            vec![
                center + vec2(0., -8.),
                center + vec2(8., 0.),
                center + vec2(0., 8.),
                center + vec2(-8., 0.),
            ],
            color,
            Stroke::NONE,
        )),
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
