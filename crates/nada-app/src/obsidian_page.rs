use super::*;
use crate::glyphs::{self, Glyph, GlyphState};
use egui::{RichText, ScrollArea, Sense, Stroke, pos2};
use nada_core::nada_yoga::ShowcaseKind;
use nada_core::rigs::{SoundCraftSpec, build_crafted_track};

#[path = "start_sculptor.rs"]
pub(crate) mod sculptor;
use sculptor::{FELT_STATES, Sculptor, StartPreview, seed_felt_state, start_mood};

#[derive(Default)]
pub(crate) struct ObsidianState {
    pub(crate) story: String,
    pub(crate) plan: Option<nada_core::GuidePlan>,
    sculptor: Sculptor,
    preview: StartPreview,
    previous_mood: Option<AscentLevel>,
    pub(crate) felt_state: Option<AscentLevel>,
    pub(crate) pending_image: Option<PathBuf>,
    pub(super) creating: bool,
    pub(super) has_sketch: bool,
}

impl ObsidianState {
    pub(crate) fn crafted_spec(&self) -> SoundCraftSpec {
        self.sculptor.spec.clone()
    }

    fn takeaway(&self, font: egui::FontId) -> Option<egui::text::LayoutJob> {
        let mood = start_mood(self.felt_state)?;
        let mut line = egui::text::LayoutJob::default();
        let mut add = |text: &str, color| {
            line.append(
                text,
                0.,
                egui::TextFormat {
                    font_id: font.clone(),
                    color,
                    ..Default::default()
                },
            )
        };
        add(&format!("Nu: {} · ", mood.name), BONE);
        let previous = start_mood(self.previous_mood);
        if let Some(old) = previous {
            add(&format!("{} → ", old.key_nl), MUTED);
        }
        let changed = if previous.is_some() { GOLD } else { BONE };
        add(mood.key_nl, changed);
        add(" · ", MUTED);
        if let Some(old) = previous {
            add(&format!("{} → ", old.bpm), MUTED);
        }
        add(&format!("{} BPM", mood.bpm), changed);
        add(
            &format!(
                " · {} en grondtoon · wordt je 1e spoor in Studio en Guide of startlijn in Kweek",
                mood.sound
            ),
            BONE,
        );
        Some(line)
    }

    pub(crate) fn project(&self) -> Project {
        let sculptor = &self.sculptor;
        let mut project = Project {
            story: Some(self.story.clone()),
            tempo_bpm: sculptor.tempo,
            key: sculptor.key.clone(),
            plan: self.plan.clone().map(|mut plan| {
                if sculptor.agreed_key {
                    plan.key = Some(sculptor.key.clone());
                }
                if sculptor.agreed_tempo {
                    plan.tempo_bpm = Some(sculptor.tempo);
                }
                plan
            }),
            ..Project::default()
        };
        seed_felt_state(&mut project, self.felt_state);
        if let Some(mood) = start_mood(self.felt_state) {
            mood.add_voice(&mut project, &sculptor.spec);
        } else {
            build_crafted_track(&mut project, &sculptor.spec);
        }
        project
    }
}

const START_MODES: [(MainMode, Glyph, &str, &str, &str); 3] = [
    (
        MainMode::Guide,
        Glyph::Guide,
        "Guide",
        "Componeren in gesprek met je componist. Bouw je stuk partij voor partij en vorm elke klankkleur.",
        "Begin een gesprek →",
    ),
    (
        MainMode::Kweek,
        Glyph::Kweek,
        "Kweek",
        "Zaai één klank, akkoord of stem en laat levende variaties uit elkaar groeien.",
        "Kweek een klank →",
    ),
    (
        MainMode::Studio,
        Glyph::Studio,
        "Studio",
        "Direct de volledige werktafel in met tijdlijn, rack, veld, mixer en Klanklab.",
        "Open de studio →",
    ),
];

fn start_mode_card(
    ui: &mut Ui,
    size: Vec2,
    compact: bool,
    glyph: Glyph,
    title: &str,
    description: &Arc<egui::Galley>,
    action: &str,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(size);
    let response = ui.interact(
        rect,
        egui::Id::unique(("start mode", title)),
        Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), title));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let lit = response.hovered() || response.has_focus();
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id.with("rim"), lit, 0.12);
    let press = ui.ctx().animate_bool_with_time(
        response.id.with("travel"),
        response.is_pointer_button_down_on(),
        0.055,
    );
    let face = rect.translate(vec2(0., 2. * press));
    let p = ui.painter();
    let radius = 9.;
    p.rect_filled(rect.translate(vec2(0., 4.)), radius, OBSIDIAN);
    p.rect_filled(face, radius, PANEL.lerp_to_gamma(RAISED, 0.18 * hover));
    paint_brushed_surface(ui, face, radius, 0.92, false);
    p.rect_stroke(
        face,
        radius,
        Stroke::new(1., LINE.lerp_to_gamma(NEON, hover)),
        egui::StrokeKind::Inside,
    );
    if hover > 0.01 {
        p.rect_stroke(
            face.expand(2.),
            radius + 2.,
            Stroke::new(1.4, NEON_GLOW.gamma_multiply(hover)),
            egui::StrokeKind::Outside,
        );
    }
    // On a short screen the mark and title share a row, leaving the measured
    // description and the action their own space above the project controls.
    let inset = face.shrink(if compact { 13. } else { 22. });
    let mark = egui::Rect::from_min_size(
        inset.min,
        if compact {
            vec2(30., 29.)
        } else {
            vec2(35., 34.)
        },
    );
    p.rect_filled(mark.translate(vec2(0., 2.)), 6., OBSIDIAN);
    p.rect_filled(mark, 6., INK);
    paint_brushed_surface(ui, mark, 6., 0.7, false);
    p.rect_stroke(
        mark,
        6.,
        Stroke::new(1., SOFT_LINE),
        egui::StrokeKind::Inside,
    );
    glyphs::paint_glyph_sized(
        p,
        mark,
        glyph,
        if lit {
            GlyphState::Hover
        } else {
            GlyphState::Idle
        },
        0.,
        20.,
    );
    p.text(
        if compact {
            pos2(mark.right() + 10., mark.center().y)
        } else {
            pos2(inset.left(), mark.bottom() + 10.)
        },
        if compact {
            egui::Align2::LEFT_CENTER
        } else {
            egui::Align2::LEFT_TOP
        },
        title,
        egui::FontId::proportional(26.),
        BONE,
    );
    p.galley(
        pos2(inset.left(), mark.bottom() + if compact { 7. } else { 47. }),
        description.clone(),
        MUTED,
    );
    let seam = inset.bottom() - if compact { 21. } else { 27. };
    p.line_segment(
        [pos2(inset.left(), seam), pos2(inset.right(), seam)],
        Stroke::new(1., SOFT_LINE),
    );
    p.text(
        inset.left_bottom(),
        egui::Align2::LEFT_BOTTOM,
        action,
        egui::FontId::proportional(13.),
        BONE.lerp_to_gamma(NEON_BRIGHT, hover * 0.65),
    );
    response
}

impl Studio {
    pub(crate) fn obsidian_page(&mut self, ui: &mut Ui) -> Option<egui::Rect> {
        const GAP: f32 = 16.;
        const MAX_WIDTH: f32 = 1136.;
        const LENS_BAND: f32 = 110.;
        let bounds = ui.available_rect_before_wrap();
        if !self.obsidian.creating
            && let Some(path) = ui.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .rev()
                    .map(|file| file.path())
                    .find(|path| crate::dialogs::is_supported_image(path))
                    .map(std::path::Path::to_path_buf)
            })
        {
            self.obsidian.pending_image = Some(path);
            self.open_start_mode(MainMode::Studio);
        }

        self.start_preview_tick(ui.ctx());
        let width = (bounds.width() - 42.).clamp(0., MAX_WIDTH);
        let stack = width < 660.;
        let short = bounds.height() < if self.info_view { 630. } else { 570. };
        let card_width = if stack {
            width
        } else {
            (width - GAP * 2.) / 3.
        };
        let descriptions = START_MODES.map(|(_, _, _, description, _)| {
            ui.painter().layout(
                description.to_owned(),
                egui::FontId::proportional(13.5),
                MUTED,
                (card_width - 44.).max(12.),
            )
        });
        let card_height = (if short { 94. } else { 157. })
            + descriptions
                .iter()
                .map(|text| text.size().y)
                .fold(34., f32::max);
        let page_height = if self.info_view {
            (bounds.height() - LENS_BAND).max(1.)
        } else {
            bounds.height()
        };
        ScrollArea::vertical()
            .max_height(page_height)
            .id_salt("start entry")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let slack = page_height - card_height - 350.;
                ui.add_space(if short {
                    6.
                } else {
                    (slack * 0.32).clamp(0., 50.)
                });
                let mut trace_nodes = None;
                let mut doors = Vec::with_capacity(3);
                let trace = ui.painter().add(egui::Shape::Noop);
                ui.vertical_centered(|ui| {
                    ui.label(strong("Nada Shesha", if short { 32. } else { 38. }));
                    ui.add_space(if short { 2. } else { 5. });
                    ui.label(
                        RichText::new("Klanken uit een ander heelal")
                            .size(15.)
                            .color(MUTED),
                    );
                    ui.add_space(if short { 12. } else { 22. });
                    ui.add_enabled_ui(!self.obsidian.creating && !self.voice_mic.busy(), |ui| {
                        trace_nodes = self.start_felt_states(ui, width);
                    });
                    ui.add_space(if short { 9. } else { 20. });
                    ui.allocate_ui_with_layout(
                        vec2(width, 0.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing = vec2(GAP, if short { 4. } else { 13. });
                            ui.add_enabled_ui(!self.obsidian.creating, |ui| {
                                let mut cards = |ui: &mut Ui| {
                                    for ((mode, glyph, title, description, default_action), text) in
                                        START_MODES.into_iter().zip(&descriptions)
                                    {
                                        let carry_sound = self.obsidian.has_sketch;
                                        let action =
                                            match (start_mood(self.obsidian.felt_state), mode) {
                                                (Some(_), MainMode::Kweek) => {
                                                    "Kweek vanuit deze sfeer →".into()
                                                }
                                                (Some(mood), _) => {
                                                    format!("Verder met {} →", mood.name)
                                                }
                                                (None, _)
                                                    if carry_sound && mode != MainMode::Kweek =>
                                                {
                                                    "Verder met deze klank →".into()
                                                }
                                                _ => default_action.to_owned(),
                                            };
                                        let response = start_mode_card(
                                            ui,
                                            vec2(card_width, card_height),
                                            short,
                                            glyph,
                                            title,
                                            text,
                                            &action,
                                        );
                                        doors.push(response.rect.center_top());
                                        self.note_hover(
                                            &response,
                                            title,
                                            description,
                                            carry_sound.then_some("Verder met deze klank"),
                                        );
                                        if response.clicked() {
                                            self.open_start_mode(mode);
                                        }
                                    }
                                };
                                if stack {
                                    cards(ui);
                                } else {
                                    ui.horizontal_top(cards);
                                }
                            });
                            ui.add_space(if short { 7. } else { 12. });
                            let (seam, _) = ui.allocate_exact_size(vec2(width, 2.), Sense::hover());
                            for (dy, tint) in [(0., OBSIDIAN), (1., SOFT_LINE)] {
                                ui.painter().hline(
                                    seam.x_range(),
                                    seam.top() + dy,
                                    Stroke::new(1., tint),
                                );
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.add_enabled_ui(!self.obsidian.creating, |ui| {
                                    self.start_project_links(ui);
                                });
                                if self.obsidian.creating {
                                    ui.label(small("Project openen…"));
                                }
                            });
                        },
                    );
                });
                if !stack
                    && let Some((hero, card, gaps)) = trace_nodes
                    && let (Some(first), Some(last)) = (doors.first(), doors.last())
                {
                    let right = card.center().x >= hero.center().x;
                    let side = if right { 1. } else { -1. };
                    let start = hero.center() + vec2(side * hero.width() * 0.5, 0.);
                    let elbow = start.x + side * 24.;
                    let neck = card.top() - 6.;
                    let branch = first.y - 7.;
                    let x = card.center().x;
                    let rail_center = (first.x + last.x) * 0.5;
                    let rail_half = (last.x - rail_center).max((x - rail_center).abs());
                    let stroke = Stroke::new(1., GOLD.gamma_multiply(0.54));
                    let mut shapes = vec![
                        egui::Shape::line(
                            vec![
                                start,
                                pos2(elbow, start.y),
                                pos2(elbow, neck),
                                pos2(card.center().x, neck),
                                card.center_top(),
                            ],
                            stroke,
                        ),
                        egui::Shape::line_segment(
                            [
                                pos2(rail_center - rail_half, branch),
                                pos2(rail_center + rail_half, branch),
                            ],
                            stroke,
                        ),
                    ];
                    let mut y = card.bottom();
                    for gap in gaps.map(|rect| rect.expand2(vec2(5., 2.))) {
                        if gap.x_range().contains(x) && gap.top() > y && gap.bottom() < branch {
                            shapes.push(egui::Shape::line_segment(
                                [pos2(x, y), pos2(x, gap.top())],
                                stroke,
                            ));
                            y = gap.bottom();
                        }
                    }
                    shapes.push(egui::Shape::line_segment(
                        [pos2(x, y), pos2(x, branch)],
                        stroke,
                    ));
                    for point in doors {
                        shapes.push(egui::Shape::line_segment(
                            [pos2(point.x, branch), point],
                            stroke,
                        ));
                        shapes.push(egui::Shape::circle_filled(point, 1.7, GOLD));
                    }
                    ui.painter().set(trace, egui::Shape::Vec(shapes));
                }
                ui.add_space(if self.info_view { 4. } else { 16. });
            });

        (self.info_view && !ui.ctx().any_popup_open()).then(|| {
            egui::Rect::from_min_max(
                pos2(
                    bounds.left(),
                    (bounds.bottom() - LENS_BAND).max(bounds.top()),
                ),
                bounds.right_bottom(),
            )
        })
    }

    fn start_felt_states(
        &mut self,
        ui: &mut Ui,
        width: f32,
    ) -> Option<(egui::Rect, egui::Rect, [egui::Rect; 2])> {
        let columns = if width >= 650. { 4 } else { 2 };
        let gap = 10.;
        let width = width.min(860.);
        let card = (width - (columns - 1) as f32 * gap) / columns as f32;
        ui.allocate_ui_with_layout(
            vec2(width, 0.),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.;
                let mut selected = None;
                let reduced = ui.style().animation_time <= 0.;
                let now = ui.input(|input| input.time) as f32;
                let breath = if reduced {
                    0.5
                } else {
                    0.5 - 0.5 * (std::f32::consts::TAU * now / 10.).cos()
                };
                let light = ui.painter().add(egui::Shape::Noop);
                let response = ui.add(
                    Keycap::selectable(
                        self.audition.is(&AuditionOwner::StartBed),
                        strong("Voel de grondtoon", 15.).color(BONE.lerp_to_gamma(GOLD, 0.32)),
                    )
                    .min_size(vec2(186., 36.))
                    .led(GOLD),
                );
                let p = ui.painter();
                p.set(
                    light,
                    egui::epaint::RectShape::filled(
                        response.rect.expand(4. + 2. * breath),
                        10.,
                        GOLD.gamma_multiply(0.26 + 0.27 * breath),
                    )
                    .with_blur_width(16. + 6. * breath),
                );
                p.rect_stroke(
                    response.rect.expand(0.6),
                    7.,
                    Stroke::new(0.8, GOLD.gamma_multiply(0.48 + 0.22 * breath)),
                    egui::StrokeKind::Outside,
                );
                if response.hovered() {
                    let baseline = response.rect.bottom() - 4.;
                    let mut line = Vec::with_capacity(49);
                    for i in 0..=48 {
                        let t = i as f32 / 48.;
                        let dy = if reduced {
                            0.
                        } else {
                            (t * std::f32::consts::PI).sin() * (t * 13. - now * 9.).sin() * 1.3
                        };
                        line.push(pos2(
                            response.rect.left() + 14. + (response.rect.width() - 28.) * t,
                            baseline + dy,
                        ));
                    }
                    p.add(egui::Shape::line(
                        line,
                        Stroke::new(0.85, GOLD.gamma_multiply(0.8)),
                    ));
                }
                let hero = response.rect;
                if response.clicked() {
                    if self.audition.is(&AuditionOwner::StartBed) {
                        self.release_audition(&AuditionOwner::StartBed);
                    } else {
                        self.surprise_start(
                            self.obsidian.felt_state.unwrap_or(AscentLevel::VasteGrond),
                        );
                    }
                }
                if !reduced {
                    ui.ctx()
                        .request_repaint_after(Duration::from_millis(if response.hovered() {
                            16
                        } else {
                            80
                        }));
                }
                ui.add_space(6.);
                ui.label(
                    RichText::new("Raak de snaar. De stilte gaat zingen.")
                        .color(BONE)
                        .size(12.),
                );
                ui.add_space(7.);
                for row in FELT_STATES.chunks(columns) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for mood in row {
                            let (level, title, detail) = (mood.level, mood.name, mood.detail);
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(card, 52.), Sense::click());
                            let active = self.obsidian.felt_state == Some(level);
                            if active {
                                selected = Some(rect);
                            }
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::Button,
                                    ui.is_enabled(),
                                    active,
                                    title,
                                )
                            });
                            let travel = paint_tactile_keycap(
                                ui,
                                rect,
                                response.id,
                                7.,
                                active,
                                response.hovered() || response.has_focus(),
                                response.is_pointer_button_down_on(),
                                response.clicked(),
                                GOLD,
                            );
                            let p = ui.painter_at(rect);
                            p.text(
                                pos2(rect.center().x, rect.top() + 17. + travel),
                                egui::Align2::CENTER_CENTER,
                                title,
                                egui::FontId::proportional(14.),
                                if active { GOLD } else { BONE },
                            );
                            p.text(
                                pos2(rect.center().x, rect.top() + 36. + travel),
                                egui::Align2::CENTER_CENTER,
                                detail,
                                egui::FontId::proportional(11.),
                                MUTED,
                            );
                            if response.on_hover_text(level.subtitle_nl()).clicked() {
                                self.surprise_start(level);
                                selected = Some(rect);
                            }
                        }
                    });
                }
                let (line, _) = ui.allocate_exact_size(vec2(width, 24.), Sense::hover());
                let font = (width / 68.).clamp(9., 12.5);
                let takeaway = self
                    .obsidian
                    .takeaway(egui::FontId::proportional(font))
                    .map(|takeaway| {
                        let galley = ui.painter().layout_job(takeaway);
                        let rect = egui::Rect::from_center_size(line.center(), galley.size());
                        ui.painter().galley(rect.min, galley, BONE);
                        rect
                    });
                ui.add_space(10.);
                let surprise = ui.small_keycap("Verras me");
                if surprise.clicked() {
                    let alternatives = FELT_STATES
                        .iter()
                        .map(|mood| mood.level)
                        .filter(|level| Some(*level) != self.obsidian.felt_state)
                        .collect::<Vec<_>>();
                    let index = crate::vibes::fresh_salt() as usize % alternatives.len();
                    self.surprise_start(alternatives[index]);
                }
                selected.map(|card| {
                    (
                        hero,
                        card,
                        [takeaway.unwrap_or(egui::Rect::NOTHING), surprise.rect],
                    )
                })
            },
        )
        .inner
    }

    pub(crate) fn start_seed_project(&self) -> Project {
        if self.obsidian.felt_state.is_some() {
            self.obsidian.project()
        } else {
            Project::default()
        }
    }

    fn open_start_mode(&mut self, mode: MainMode) {
        let launch = match mode {
            MainMode::Guide => LaunchMode::StoryGuide,
            MainMode::Studio => LaunchMode::StoryStudio,
            MainMode::Kweek => {
                self.switch_main_mode(MainMode::Kweek);
                return;
            }
        };
        let project = if self.obsidian.has_sketch {
            self.obsidian.project()
        } else {
            self.start_seed_project()
        };
        self.launch_story(Box::new(project), launch, None);
    }

    pub(super) fn on_start(&self) -> bool {
        self.doc.is_none() && self.main_mode != MainMode::Kweek
    }

    pub(super) fn set_start_plan(&mut self, plan: &nada_core::GuidePlan) {
        if let Some(key) = &plan.key {
            self.obsidian.sculptor.agree_key(key.clone());
        }
        if let Some(tempo) = plan.tempo_bpm {
            self.obsidian.sculptor.agree_tempo(tempo);
        }
        self.obsidian.plan = Some(plan.clone());
    }

    pub(crate) fn can_launch_story(&self) -> bool {
        !self.obsidian.creating && !self.voice_mic.busy()
    }

    pub(crate) fn launch_story(
        &mut self,
        project: Box<Project>,
        mode: LaunchMode,
        voice: Option<Arc<[u8]>>,
    ) {
        self.finish_voice_mic();
        self.stop_all_auditions();
        self.obsidian.creating = true;
        self.send(Command::NewStory(project, mode, voice));
    }

    pub(crate) fn cancel_start_sketch(&mut self) {
        self.obsidian.preview.cancel();
    }

    pub(crate) fn reset_start_audio(&mut self) {
        self.cancel_start_sketch();
        self.obsidian.creating = false;
        self.obsidian.has_sketch = self.obsidian.felt_state.is_some();
    }

    pub(crate) fn start_create_failed(&mut self) {
        self.obsidian.creating = false;
        self.obsidian.pending_image = None;
    }

    fn start_project_links(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if let Some(path) = self.prefs.recent.first()
                && ui
                    .add(
                        Keycap::new(format!(
                            "Hervat {}",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ))
                        .accent(GOLD),
                    )
                    .clicked()
            {
                self.open_document(path.clone());
            }
            if ui.keycap("Open een project...").clicked() {
                self.project_dialog(crate::panels::ProjectAction::Open);
            }
            ui.keycap_menu("Recent", |ui| {
                if self.prefs.recent.is_empty() {
                    ui.label(small("Nog geen projecten"));
                }
                for path in &self.prefs.recent {
                    if ui
                        .small_keycap(path.file_name().unwrap_or_default().to_string_lossy())
                        .clicked()
                    {
                        self.open_document(path.clone());
                        ui.close();
                        break;
                    }
                }
            });
            let examples = ui.keycap_menu("Voorbeelden", |ui| {
                ui.spacing_mut().button_padding.x = 12.;
                for (label, command) in [
                    ("First Light (Fluit boven snaren)", Command::Example),
                    ("Kruisklank (vier klanken vloeien samen)", Command::SeedChimera(None)),
                    ("Adem-reis (Reine klank)", Command::Showcase(ShowcaseKind::AdemReis)),
                    ("Discipline (6 tegen 7)", Command::Showcase(ShowcaseKind::Discipline)),
                    ("Avondtrio (Kamerband)", Command::Showcase(ShowcaseKind::Avondtrio)),
                    ("Nachtbrons (Donkere trap · 142 BPM)", Command::Showcase(ShowcaseKind::Nachtbrons)),
                    ("Mond in de Zak (Alt-rap · 100 BPM)", Command::Showcase(ShowcaseKind::MondInDeZak)),
                ] {
                    if ui.add(Keycap::new(label).left().min_size(vec2(176., 24.))).clicked() {
                        if let Command::Showcase(kind) = command {
                            self.notice(format!("{} laden…", kind.title()));
                        }
                        self.replace_document(command);
                        ui.close();
                        break;
                    }
                }
            });
            self.note_hover(
                &examples.response,
                "Voorbeelden",
                "Open een speelbaar stuk. Ga mee met bamboefluit en zacht zoemende snaren, hoor twee gitaren verschuiven of luister naar drie spelers in een houtkamer.",
                Some("Spatie om te luisteren"),
            );
            if ui
                .add(Keycap::selectable(self.sounds_open, "Bibliotheek"))
                .clicked()
            {
                if self.sounds_open {
                    self.set_sounds_drawer(false);
                } else {
                    self.open_library_drawer(false);
                }
            }
            let label = self.tutorial_link_label();
            let tutorial = ui.add(Keycap::new(label.as_str()).left().min_size(vec2(
                70. + label.chars().count() as f32 * 7., 27.)));
            let nodes_x = tutorial.rect.right() - 45.;
            let nodes_y = tutorial.rect.center().y;
            let painter = ui.painter();
            painter.hline(nodes_x..=nodes_x+33., nodes_y, Stroke::new(0.7, GOLD.gamma_multiply(0.5)));
            for (i, complete) in self.prefs.tutorial_completed.iter().enumerate() {
                let x = nodes_x + 5.5 * i as f32;
                painter.circle_filled(pos2(x, nodes_y), 1.7, if *complete { GOLD } else { GOLD.gamma_multiply(0.58) });
            }
            if tutorial.on_hover_text("Zeven kralen met elk een basisreis en een dieptereis.").clicked() {
                self.open_tutorial_selector();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};
    use std::fs;

    struct TempProject(PathBuf);

    impl TempProject {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("nada-start-{}", crate::vibes::fresh_salt()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn blank_document(&self) -> Arc<Document> {
            let text = Project::default().to_text().unwrap();
            let session = nada_core::Session::for_studio(&self.0, &text).unwrap();
            Arc::new(Document::new(self.0.clone(), text, &session))
        }
    }

    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Debug)]
    struct TestImage(PathBuf);

    impl egui::DroppedFile for TestImage {
        fn path(&self) -> &std::path::Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            fs::read(&self.0).map_err(|error| error.to_string())
        }
    }

    fn click_text(ui: &mut TestUi, label: &str) {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, label).center());
    }

    fn at_start() -> TestUi {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui
    }

    #[test]
    fn start_shows_three_aligned_choices_and_no_composer() {
        let mut ui = at_start();
        let frame = ui.draw(vec![]);
        let [guide, kweek, studio] = ["Guide", "Kweek", "Studio"].map(|title| {
            text_rect(&frame, title);
            ui.ctx
                .read_response(egui::Id::unique(("start mode", title)))
                .unwrap()
                .rect
        });
        assert!(guide.right() < kweek.left() && kweek.right() < studio.left());
        for card in [kweek, studio] {
            assert!((guide.top() - card.top()).abs() < 1.);
            assert!((guide.width() - card.width()).abs() < 1.);
            assert!((guide.height() - card.height()).abs() < 1.);
        }
        assert!((kweek.left() - guide.right() - (studio.left() - kweek.right())).abs() < 1.);
        text_rect(&frame, "Nada Shesha");
        text_rect(&frame, "Klanken uit een ander heelal");
        for label in [
            "Begin een gesprek →",
            "Kweek een klank →",
            "Open de studio →",
            "Open een project...",
        ] {
            text_rect(&frame, label);
        }
        for title in ["1. Verhaal", "2. Eerste klank", "3. Werkplek", "Verstuur"] {
            assert!(text_rects(&frame, title).is_empty(), "{title}");
        }
        assert!(!ui.ctx.text_edit_focused());

        ui.open_empty_project();
        let workspace = ui.draw(vec![]);
        let [guide, kweek, studio] =
            ["Guide", "Kweek", "Studio"].map(|name| text_rect(&workspace, name));
        assert!(guide.right() < kweek.left() && kweek.right() < studio.left());
    }

    fn wait_for_bed(ui: &mut TestUi) -> Arc<[nada_core::Frame]> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            ui.draw(vec![]);
            for command in ui.audio.try_iter() {
                match command {
                    AudioCommand::GroundLoop(frames) => return frames,
                    AudioCommand::Audition(None) => panic!("a mood change cut the current bed"),
                    _ => {}
                }
            }
            assert!(Instant::now() < deadline, "StartBed did not become audible");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn start_bed_switches_without_stopping_and_keeps_the_takeaway_between_controls() {
        let mut ui = at_start();
        ui.studio.info_view = true;
        click_text(&mut ui, "Voel de grondtoon");
        let first = wait_for_bed(&mut ui);
        assert!(ui.studio.audition.is(&AuditionOwner::StartBed));
        click_text(&mut ui, "Zacht ontwaken");
        let frame = ui.draw(vec![]);
        let takeaway = text_rect(
            &frame,
            "Nu: Zacht ontwaken · C → D mineur · 68 → 78 BPM · Bamboefluit en grondtoon · wordt je 1e spoor in Studio en Guide of startlijn in Kweek",
        );
        let card = text_rect(&frame, "Rustige adem, langzaam open");
        let surprise = text_rect(&frame, "Verras me");
        let door = text_rect(&frame, "Kweek vanuit deze sfeer →");
        assert!(takeaway.top() > card.bottom() && surprise.top() >= takeaway.bottom() + 8.);
        assert!(door.top() > surprise.bottom());
        let link = text_rect(&frame, "Leer Nada · 7 kralen");
        assert!(link.bottom() < 650.);
        let second = wait_for_bed(&mut ui);
        for bed in [&first, &second] {
            assert_eq!(bed.len(), 52 * nada_core::SAMPLE_RATE as usize / 10);
            assert!(bed.iter().flatten().all(|sample| sample.is_finite()));
            assert!(bed.iter().flatten().any(|sample| sample.abs() > 0.01));
            assert!((bed[0][0] - bed[bed.len() - 1][0]).abs() < 0.02);
        }
        assert_ne!(first, second);
        click_text(&mut ui, "Voel de grondtoon");
        assert!(!ui.studio.audition.is(&AuditionOwner::StartBed));
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::Audition(None)))
        );
    }

    #[test]
    fn start_felt_state_reaches_each_door_with_the_heard_bamboo_voice() {
        for door in ["Guide", "Kweek", "Studio"] {
            let mut ui = at_start();
            click_text(&mut ui, "Zacht ontwaken");
            let seed = ui.studio.start_seed_project();
            click_text(&mut ui, door);
            let project = if door == "Kweek" {
                assert_eq!(ui.studio.start_seed_project(), seed);
                click_text(&mut ui, "Melodie");
                click_text(&mut ui, "Glijdende stemlijn");
                click_text(&mut ui, "Behoud");
                *ui.commands
                    .try_iter()
                    .find_map(|command| {
                        if let Command::NewKweek(project) = command {
                            Some(project)
                        } else {
                            None
                        }
                    })
                    .expect("expected Kweek to open the grown piece")
            } else {
                let Command::NewStory(project, _, None) = ui.commands.try_recv().unwrap() else {
                    panic!("expected a seeded piece");
                };
                assert_eq!(*project, seed);
                *project
            };
            assert_eq!(project.tuning.as_deref(), Some("22_shruti"));
            assert_eq!(project.ascent, Some(AscentLevel::VrijeStroming.unit()));
            assert_eq!(project.key, "D minor");
            assert_eq!(project.tempo_bpm, 78.);
            assert_eq!(project.tanpura.unwrap().string.as_deref(), Some("sa_ma"));
            assert!(
                project
                    .tracks
                    .values()
                    .any(|t| t.instrument.as_ref().is_some_and(|d| d.kind == "bansuri"))
            );
        }
    }

    #[test]
    fn kweek_enters_without_creating_a_project_even_with_an_old_start_draft() {
        let mut ui = at_start();
        ui.studio.obsidian.story = "Een oud verhaal".into();
        click_text(&mut ui, "Kweek");
        assert_eq!(ui.studio.main_mode, MainMode::Kweek);
        assert!(!ui.studio.on_start());
        assert!(ui.studio.doc.is_none());
        assert!(ui.commands.try_recv().is_err());
    }

    #[test]
    fn heard_start_sketch_opens_as_the_same_piece_in_each_workspace() {
        for (audition, workspace, mode) in [
            ("Verras me", "Guide", LaunchMode::StoryGuide),
            ("Zacht ontwaken", "Studio", LaunchMode::StoryStudio),
        ] {
            let mut ui = at_start();
            click_text(&mut ui, audition);
            let project = ui.studio.obsidian.project();
            assert!(!project.tracks.is_empty());
            assert!(ui.studio.obsidian.has_sketch);
            click_text(&mut ui, workspace);
            let Command::NewStory(opened, target, None) = ui.commands.try_recv().unwrap() else {
                panic!("The heard sketch must open as a project");
            };
            assert_eq!(target, mode);
            assert_eq!(*opened, project);
            let before = ui.studio.obsidian.felt_state;
            click_text(&mut ui, "Verras me");
            assert_eq!(ui.studio.obsidian.felt_state, before);
            assert!(!ui.studio.audition.is(&AuditionOwner::StartSketch));
        }
    }

    #[test]
    fn guide_and_studio_open_blank_projects_and_guide_focuses_the_composer() {
        for (label, mode, launch) in [
            ("Guide", MainMode::Guide, LaunchMode::StoryGuide),
            ("Studio", MainMode::Studio, LaunchMode::StoryStudio),
        ] {
            let mut ui = at_start();
            ui.studio.obsidian.story = "Dit verhaal begint geen nieuw stuk.".into();
            click_text(&mut ui, label);
            let Command::NewStory(project, actual, None) = ui.commands.try_recv().unwrap() else {
                panic!("opening a fresh workspace must send NewStory");
            };
            assert_eq!(actual, launch);
            assert_eq!(*project, Project::default());
            project.validate().unwrap();
            click_text(&mut ui, label);
            assert!(ui.commands.try_recv().is_err());

            let project_dir = TempProject::new();
            let doc = project_dir.blank_document();
            ui.replies.send(Event::Loaded(doc, true, launch)).unwrap();
            let frame = ui.draw(vec![]);
            assert_eq!(ui.studio.main_mode, mode);
            assert!(!ui.studio.on_start());
            if mode == MainMode::Guide {
                let send = text_rect(&frame, "Verstuur");
                assert!(send.center().y > ui.size.y - 145.);
                assert!(ui.ctx.text_edit_focused());
            }
        }
    }

    #[test]
    fn start_and_nieuw_return_to_the_same_entry_screen() {
        for labels in [&["Start"][..], &["Project", "Nieuw"][..]] {
            let project_dir = TempProject::new();
            let mut ui = at_start();
            ui.studio.doc = Some(project_dir.blank_document());
            assert!(!ui.studio.on_start());
            for label in labels {
                click_text(&mut ui, label);
            }
            let frame = ui.draw(vec![]);
            assert!(ui.studio.on_start());
            assert!(ui.studio.doc.is_none());
            for label in ["Guide", "Kweek", "Studio"] {
                text_rect(&frame, label);
            }
        }
    }

    #[test]
    fn resume_recent_and_both_examples_use_existing_project_commands() {
        let mut ui = at_start();
        let newest = PathBuf::from("/tmp/Laatste stuk");
        let older = PathBuf::from("/tmp/Ouder stuk");
        ui.studio.prefs.recent = vec![newest.clone(), older.clone()];
        click_text(&mut ui, "Hervat Laatste stuk");
        assert!(matches!(ui.commands.try_recv(), Ok(Command::Open(path)) if path == newest));
        ui.studio.start_create_failed();
        click_text(&mut ui, "Recent");
        click_text(&mut ui, "Ouder stuk");
        assert!(matches!(ui.commands.try_recv(), Ok(Command::Open(path)) if path == older));
        ui.studio.start_create_failed();
        click_text(&mut ui, "Voorbeelden");
        let frame = ui.draw(vec![]);
        text_rect(&frame, "First Light (Fluit boven snaren)");
        text_rect(&frame, "Kruisklank (vier klanken vloeien samen)");
        click_text(&mut ui, "First Light (Fluit boven snaren)");
        assert!(matches!(ui.commands.try_recv(), Ok(Command::Example)));
        ui.studio.start_create_failed();
        click_text(&mut ui, "Voorbeelden");
        click_text(&mut ui, "Kruisklank (vier klanken vloeien samen)");
        assert!(matches!(
            ui.commands.try_recv(),
            Ok(Command::SeedChimera(None))
        ));
    }

    #[test]
    fn every_example_opens_and_plays_from_the_start_menu() {
        use crate::project_io::Worker;
        use std::sync::mpsc;

        let root = TempProject::new();
        let root_dir = root.0.canonicalize().unwrap();
        let (send_engine, receive_engine) = mpsc::channel();
        let mut worker = Worker::with_project_root(send_engine, root_dir.clone());
        let examples = [
            ("First Light (Fluit boven snaren)", None),
            ("Kruisklank (vier klanken vloeien samen)", None),
            ("Adem-reis (Reine klank)", Some(ShowcaseKind::AdemReis)),
            ("Discipline (6 tegen 7)", Some(ShowcaseKind::Discipline)),
            ("Avondtrio (Kamerband)", Some(ShowcaseKind::Avondtrio)),
            (
                "Nachtbrons (Donkere trap · 142 BPM)",
                Some(ShowcaseKind::Nachtbrons),
            ),
            (
                "Mond in de Zak (Alt-rap · 100 BPM)",
                Some(ShowcaseKind::MondInDeZak),
            ),
        ];
        for (label, kind) in examples {
            let mut ui = at_start();
            if kind.is_some() {
                ui.studio.main_mode = MainMode::Guide;
            }
            click_text(&mut ui, "Voorbeelden");
            let frame = ui.draw(vec![]);
            let menu_rows = examples.map(|(label, _)| text_rect(&frame, label));
            assert!(
                menu_rows
                    .windows(2)
                    .all(|rows| rows[0].bottom() < rows[1].top())
            );
            click_text(&mut ui, label);
            let command = ui.commands.try_recv().unwrap();
            if let Some(kind) = kind {
                assert!(matches!(command, Command::Showcase(actual) if actual == kind));
            }
            worker
                .run(command, &|event| ui.replies.send(event).unwrap())
                .unwrap_or_else(|error| panic!("{label}: {error}"));

            let AudioCommand::Engine(mut engine, true) = receive_engine.try_recv().unwrap() else {
                panic!("{label} must reset the playback engine");
            };
            let mut frames = vec![[0.; 2]; nada_core::SAMPLE_RATE as usize];
            engine.render(&mut frames);
            assert!(
                frames.iter().flatten().all(|sample| sample.is_finite()),
                "{label}"
            );
            assert!(
                frames.iter().flatten().any(|sample| sample.abs() > 0.005),
                "{label}"
            );

            ui.draw(vec![]);
            assert!(!ui.studio.on_start());
            let doc = ui.studio.doc.as_ref().unwrap();
            doc.project.validate().unwrap();
            assert!(doc.dir.starts_with(&root_dir));
            if let Some(kind) = kind {
                assert_eq!(doc.dir.file_name().unwrap(), kind.title());
                assert_eq!(ui.studio.main_mode, MainMode::Studio);
                assert!(!ui.studio.obsidian.creating);
            }
            if matches!(
                kind,
                Some(ShowcaseKind::Nachtbrons | ShowcaseKind::MondInDeZak)
            ) {
                assert!(ui.studio.running && ui.studio.looping, "{label}");
                assert!(
                    ui.audio
                        .try_iter()
                        .any(|c| matches!(c, AudioCommand::Play(true)))
                );
                continue;
            }
            ui.draw(vec![egui::Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
            assert!(
                ui.audio
                    .try_iter()
                    .any(|command| matches!(command, AudioCommand::Play(true))),
                "{label}"
            );
        }

        let first = root_dir.join("Adem-reis");
        let first_text = fs::read(first.join(nada_core::PROJECT_FILE)).unwrap();
        let (send_event, receive_event) = mpsc::channel();
        worker
            .run(Command::Showcase(ShowcaseKind::AdemReis), &|event| {
                send_event.send(event).unwrap()
            })
            .unwrap();
        let Event::Loaded(doc, true, LaunchMode::Showcase(ShowcaseKind::AdemReis)) =
            receive_event.try_recv().unwrap()
        else {
            panic!("expected a fresh showcase");
        };
        assert_eq!(doc.dir, root_dir.join("Adem-reis-2"));
        assert_eq!(
            fs::read(first.join(nada_core::PROJECT_FILE)).unwrap(),
            first_text
        );
    }

    #[test]
    fn dropping_an_image_creates_a_blank_studio_project_and_opens_paint() {
        let project_dir = TempProject::new();
        let mut ui = at_start();
        let path = project_dir.0.join("drop.png");
        image::RgbImage::from_pixel(2, 2, image::Rgb([124, 38, 225]))
            .save(&path)
            .unwrap();
        let mut output = ui.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, ui.size)),
                dropped_files: vec![Arc::new(TestImage(path.clone()))],
                ..Default::default()
            },
            |root| {
                ui.studio.obsidian_page(root);
            },
        );
        output.textures_delta.clear();
        let Command::NewStory(project, LaunchMode::StoryStudio, None) =
            ui.commands.try_recv().unwrap()
        else {
            panic!("a dropped image must open Studio");
        };
        assert_eq!(*project, Project::default());
        assert_eq!(ui.studio.obsidian.pending_image.as_ref(), Some(&path));
        let doc = project_dir.blank_document();
        ui.replies
            .send(Event::Loaded(doc, true, LaunchMode::StoryStudio))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert_eq!(ui.studio.main_mode, MainMode::Studio);
        assert!(ui.studio.editor == Editor::Paint);
        assert!(ui.studio.obsidian.pending_image.is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.studio.paint.canvas().is_none() && Instant::now() < deadline {
            ui.studio.paint_tick(&ui.ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ui.studio.paint.canvas().is_some());
    }
}
