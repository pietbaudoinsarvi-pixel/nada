use super::*;
use crate::sound_lab::{LabTarget, harmony_knob_menu, key_menu};
use egui::pos2;
use nada_agent::GuideModule;
use nada_core::{
    GuidePlan, PartRole, PlanStep, PlanWorkform,
    listening_compass::{CompassReport, inspect_compass_with_field},
    rigs::{
        CraftEngine, CraftHarmony, CraftMelody, CraftRhythm, CraftTimbre, SoundCraftSpec,
        build_crafted_track,
    },
};

const MODULES: [PlanWorkform; 6] = [
    PlanWorkform::Arrangement,
    PlanWorkform::Sound,
    PlanWorkform::Chords,
    PlanWorkform::Groove,
    PlanWorkform::Voice,
    PlanWorkform::Master,
];

pub(super) fn module_from_label(label: &str) -> Option<PlanWorkform> {
    MODULES
        .into_iter()
        .find(|workform| module_label(*workform).eq_ignore_ascii_case(label))
}

pub(super) fn module_label(workform: PlanWorkform) -> &'static str {
    match workform {
        PlanWorkform::Arrangement => "Partijen",
        PlanWorkform::Sound => "Klanklab",
        PlanWorkform::Chords => "Akkoorden",
        PlanWorkform::Groove => "Groove",
        PlanWorkform::Voice => "Stem",
        PlanWorkform::Master => "Opbouw",
        PlanWorkform::Field => "Klankveld",
        PlanWorkform::Paint => "Paint",
        PlanWorkform::Custom => "Stap",
    }
}

#[derive(Default)]
pub(super) struct ModuleEditor {
    adding_role: bool,
    name: String,
    job: String,
    key: String,
    harmony: CraftHarmony,
    tempo: f64,
    feel: Option<CraftRhythm>,
}

impl ModuleEditor {
    fn for_project(project: &Project) -> Self {
        Self {
            key: project.key_at(0.).to_owned(),
            tempo: project.tempo_bpm,
            ..Self::default()
        }
    }
}

pub(super) fn surface<R>(
    ui: &mut Ui,
    fill: Color32,
    body: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let frame = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1., LINE))
        .corner_radius(7)
        .inner_margin(egui::Margin::symmetric(12, 8));
    theme::brushed_frame(ui, frame, 0.42, false, body)
}

fn module(workform: PlanWorkform, role: Option<String>) -> GuideModule {
    GuideModule {
        workform,
        role,
        offer: None,
    }
}

fn track_roles(project: &Project) -> Vec<PartRole> {
    project
        .order
        .iter()
        .enumerate()
        .map(|(index, name)| PartRole {
            id: format!("partij-{}", index + 1),
            name: name.clone(),
            job: "Speelt mee in je stuk".into(),
            track: Some(name.clone()),
        })
        .collect()
}

fn role_plan(project: &Project) -> GuidePlan {
    let mut plan = project.plan.clone().unwrap_or_else(|| GuidePlan {
        understood: "Je bouwt een stuk partij voor partij.".into(),
        summary: "Geef elke partij een eigen taak en klank.".into(),
        steps: vec![PlanStep {
            id: "partijen".into(),
            title: "Partijen verdelen".into(),
            task: "Geef elke partij een taak en vorm haar klankkleur.".into(),
            workform: PlanWorkform::Arrangement,
            ..PlanStep::default()
        }],
        ..GuidePlan::default()
    });
    if plan.roles.is_empty() {
        plan.roles = track_roles(project);
    }
    plan
}

impl Studio {
    pub(crate) fn reset_guide_modules(&mut self) {
        self.close_guide_module();
        self.guide.completed_modules.clear();
        self.guide.voice_sound = None;
        self.guide.proef = None;
        self.guide.herkleur = Default::default();
        self.guide.duet = Default::default();
        self.guide.last_applied = None;
        self.guide.selected_step = None;
        self.guide.detour = None;
        self.guide.module_opened = false;
        self.guide.lab_needs_open = false;
    }

    pub(crate) fn open_guide_module(&mut self, requested: GuideModule) {
        self.guide.detour = None;
        if let Some(current) = &mut self.guide.active_module
            && current.workform == requested.workform
            && current.role == requested.role
        {
            self.guide.module_opened = true;
            if requested.offer.is_some() {
                current.offer = requested.offer;
            }
            return;
        }
        self.close_guide_module();
        self.guide.selected_step = None;
        if let Some(doc) = &self.doc {
            self.guide.module_editor = ModuleEditor::for_project(&doc.project);
        }
        self.guide.lab_needs_open = requested.workform == PlanWorkform::Sound;
        self.guide.active_module = Some(requested);
        self.guide.module_opened = true;
    }

    pub(super) fn open_guide_step(&mut self, step: &PlanStep) {
        self.open_guide_module(GuideModule {
            workform: step.workform,
            role: step.role.clone(),
            offer: Some(step.task.clone()),
        });
        self.guide.selected_step = Some(step.id.clone());
    }

    pub(super) fn close_guide_module(&mut self) {
        if let Some(closed) = self.guide.active_module.take() {
            self.stop_all_auditions();
            if closed.workform == PlanWorkform::Sound {
                self.guide.lab_needs_open = false;
                self.close_sound_lab();
            }
            if self.guide.module_completed {
                self.guide
                    .completed_modules
                    .retain(|entry| entry.workform != closed.workform || entry.role != closed.role);
                self.guide.completed_modules.push(closed);
            }
        }
        self.guide.module_completed = false;
        self.guide.last_applied = None;
    }

    pub(crate) fn complete_guide_module(&mut self) {
        self.guide.module_completed = true;
    }

    pub(crate) fn mark_guide_step(&self, project: &mut Project, choice: &str) {
        let Some(id) = self.guide.selected_step.as_ref() else {
            return;
        };
        if let Some(step) = project
            .plan
            .as_mut()
            .and_then(|plan| plan.steps.iter_mut().find(|step| &step.id == id))
        {
            step.choice = Some(choice.replace('\u{2014}', " · "));
            step.skipped = false;
        }
    }

    pub(crate) fn guide_view(&mut self, ui: &mut Ui, doc: &Arc<Document>) -> f32 {
        self.guide_header(ui, doc);
        let compass = inspect_compass_with_field(&doc.project, self.position.field);
        self.guide_resonantieboog(ui, doc, !compass.hints.is_empty());
        if self.guide.compass_open {
            self.guide_compass_card(ui, doc, &compass);
        }
        let preview = self.pending_change.is_some();
        let compact = (self.guide.active_module.is_some() || self.guide.detour.is_some())
            && self.guide_composer_compact(ui);
        let dock = Panel::bottom("guide_composer_dock")
            .exact_size(
                if compact { 50. } else { 121. }
                    + if preview {
                        self.preview_bar_height() + 2.
                    } else {
                        0.
                    }
                    + if self.agent_nada.active_masters.is_empty() {
                        0.
                    } else {
                        30.
                    },
            )
            .frame(frame(PANEL, 16, 7).stroke(Stroke::new(1., LINE)))
            .show(ui, |ui| {
                theme::paint_brushed_surface(ui, ui.max_rect(), 0., 0.65, false);
                ui.spacing_mut().item_spacing.y = 5.;
                if preview {
                    self.preview_bar(ui);
                }
                self.guide_agent_composer(ui, compact);
            });
        ui.add_space(8.);

        let mut lab = self
            .guide
            .active_module
            .as_ref()
            .filter(|m| m.workform == PlanWorkform::Sound)
            .cloned();
        if let Some(active) = &lab {
            if std::mem::take(&mut self.guide.lab_needs_open) {
                let target = active
                    .role
                    .clone()
                    .map_or(LabTarget::Active, LabTarget::Role);
                self.open_sound_lab(doc, target);
            }
            if self.sound_lab_header(ui, doc, true) {
                self.close_guide_module();
                self.guide.selected_step = None;
                lab = None;
            }
            ui.add_space(5.);
        }

        let conversation = self.guide.active_module.is_none() && self.guide.detour.is_none();
        let height = (dock.response.rect.top() - ui.next_widget_position().y - 5.).max(0.);
        let height_id = ui.scope_id().with("guide_conversation_height");
        let turn_id = ui.scope_id().with("guide_conversation_turns");
        let turns = self.agent_nada.messages.len();
        let reveal_latest = ui.data_mut(|data| {
            let previous = data.get_temp::<usize>(turn_id).unwrap_or(turns);
            data.insert_temp(turn_id, turns);
            turns > previous
        });
        let scroll = if lab.is_some() {
            Self::sound_lab_scroll(ui)
        } else {
            ScrollArea::vertical()
                .id_salt("guide_conversation_stream")
                .auto_shrink([false, false])
                .stick_to_bottom(conversation)
        };
        scroll.max_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(9., 6.);
            if conversation {
                let previous = ui.data(|data| data.get_temp::<f32>(height_id));
                if let Some(previous) = previous {
                    ui.add_space((height - previous - 10.).max(0.));
                }
            }
            let chat = Frame::new()
                .inner_margin(egui::Margin::symmetric(16, 0))
                .show(ui, |ui| {
                    if self.agent_nada.messages.is_empty() && conversation {
                        self.guide_welcome(ui);
                    }
                    self.guide_agent_turns(ui, reveal_latest && !conversation);
                    self.guide_modules(ui, doc);
                });
            if conversation {
                let measured = chat.response.rect.height();
                if ui.data(|data| data.get_temp::<f32>(height_id)) != Some(measured) {
                    ui.data_mut(|data| data.insert_temp(height_id, measured));
                    ui.ctx()
                        .request_discard("Anchor the Guide conversation above its composer");
                }
            } else if let Some(active) =
                lab.filter(|active| self.guide.active_module.as_ref() == Some(active))
            {
                if std::mem::take(&mut self.guide.module_opened) {
                    ui.scroll_to_cursor_animation(
                        Some(Align::TOP),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                guide_offer(ui, active.offer.as_deref());
                self.sound_lab_body(ui, doc);
            }
            if let Some(result) = &self.guide.last_applied {
                ui.label(small(result).color(GOLD));
            }
        });
        dock.response.rect.top()
    }

    pub(super) fn guide_compass_key(&mut self, ui: &mut Ui, has_hints: bool) {
        const HELP: &str = "Luistert zonder cloud naar je stuk en geeft hoogstens drie directe vervolgstappen via PROEF.";
        let key = ui.add(
            Keycap::selectable(self.guide.compass_open, "Kompas")
                .small()
                .accent(GOLD)
                .corner_light(has_hints.then_some(GOLD)),
        );
        self.note_hover(&key, "Luisterkompas", HELP, None);
        if key.clicked() {
            self.guide.compass_open = !self.guide.compass_open;
        }
        if !self.info_view {
            key.on_hover_text(HELP);
        }
    }

    fn guide_compass_card(&mut self, ui: &mut Ui, doc: &Arc<Document>, report: &CompassReport) {
        let available = self.can_offer_compass();
        theme::titanium_panel(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            ui.label(strong(
                "Luisterkompas · Wat helpt je stuk nu het meest?",
                14.,
            ));
            if report.hints.is_empty() {
                ui.label(small(&report.headline_nl));
            }
            let width = ui.available_width();
            let title_width = (width * 0.21).min(240.);
            let button_width = 154.;
            let reason_width =
                (width - title_width - button_width - 2. * ui.spacing().item_spacing.x).max(0.);
            let text_cell = |ui: &mut Ui, width, text| {
                ui.allocate_ui_with_layout(
                    vec2(width, 25.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(width);
                        ui.add(egui::Label::new(text).wrap());
                    },
                );
            };
            for hint in &report.hints {
                ui.horizontal(|ui| {
                    text_cell(ui, title_width, strong(&hint.title_nl, 13.).color(BONE));
                    text_cell(ui, reason_width, small(&hint.reason_nl));
                    if ui
                        .add_enabled(
                            available,
                            Keycap::new(if hint.action == CompassAction::BalanceMix {
                                "Klankbalans"
                            } else {
                                hint.action.button_nl()
                            })
                            .small()
                            .primary()
                            .accent(GOLD)
                            .min_size(vec2(button_width, 25.)),
                        )
                        .clicked()
                    {
                        self.offer_compass(ui.ctx(), doc, hint.action);
                    }
                });
            }
        });
    }

    fn guide_header(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let mut controls = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing = vec2(5., 0.);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 31.),
                Layout::right_to_left(Align::Center),
                |ui| {
                    for workform in MODULES.into_iter().rev() {
                        let selected = self.guide.detour.is_none()
                            && self
                                .guide
                                .active_module
                                .as_ref()
                                .is_some_and(|m| m.workform == workform);
                        if ui
                            .add(Keycap::selectable(selected, module_label(workform)).small())
                            .clicked()
                        {
                            if selected {
                                self.close_guide_module();
                                self.guide.selected_step = None;
                            } else {
                                self.open_guide_module(module(workform, None));
                            }
                        }
                    }
                    if let Some(plan) = &doc.project.plan {
                        ui.add_space(8.);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ScrollArea::horizontal()
                                .id_salt("guide_plan_chips")
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.x = 5.;
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [244., 24.],
                                            egui::Label::new(small(&plan.understood)).truncate(),
                                        )
                                        .on_hover_text(&plan.understood);
                                        for role in &plan.roles {
                                            let active =
                                                self.guide.active_module.as_ref().is_some_and(
                                                    |m| {
                                                        m.workform == PlanWorkform::Sound
                                                            && m.role.as_ref() == Some(&role.id)
                                                    },
                                                );
                                            if ui
                                                .add(
                                                    Keycap::selectable(active, &role.name)
                                                        .small()
                                                        .led(NEON),
                                                )
                                                .on_hover_text(&role.job)
                                                .clicked()
                                            {
                                                self.open_guide_module(module(
                                                    PlanWorkform::Sound,
                                                    Some(role.id.clone()),
                                                ));
                                            }
                                        }
                                        if !plan.roles.is_empty() && !plan.steps.is_empty() {
                                            ui.separator();
                                        }
                                        if let Some(index) = theme::plan_arc(
                                            ui,
                                            plan,
                                            self.guide.selected_step.as_deref(),
                                        ) {
                                            self.open_guide_step(&plan.steps[index]);
                                        }
                                    });
                                });
                        });
                    }
                },
            );
        };
        if doc.project.plan.is_some() {
            surface(ui, PANEL, controls);
        } else {
            controls(ui);
        }
    }

    fn guide_welcome(&mut self, ui: &mut Ui) {
        let width = ui.available_width().min(740.);
        surface(ui, PANEL, |ui| {
            ui.set_max_width((width - 26.).max(1.));
            ui.label(strong("Agent Nada", 16.));
            ui.label(RichText::new("Waar begin je vandaag? Wil je een eigen versie van een bestaand nummer maken, of iets compleet nieuws in partijen opbouwen?").size(15.).color(BONE));
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                for prompt in [
                    "Ik wil mijn eigen versie van een nummer maken",
                    "Nieuw stuk in partijen opbouwen",
                ] {
                    if ui.add(Keycap::new(prompt).small()).clicked() {
                        self.suggest_guide_prompt(prompt);
                    }
                }
                if ui
                    .add(Keycap::new(small("Open het Klanklab")).small())
                    .clicked()
                {
                    self.open_guide_module(module(PlanWorkform::Sound, None));
                }
            });
        });
    }

    fn guide_modules(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        if !self.guide.completed_modules.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for completed in self.guide.completed_modules.clone() {
                    if self.guide.active_module.as_ref().is_some_and(|active| {
                        completed.workform == active.workform && completed.role == active.role
                    }) {
                        continue;
                    }
                    let title = module_title(&completed, &doc.project);
                    if ui
                        .add(Keycap::new(format!("✓ {title}")).led(GOLD).small())
                        .clicked()
                    {
                        self.open_guide_module(completed);
                    }
                }
            });
        }

        if let Some((title, details, focus)) = self.guide.detour.clone() {
            surface(ui, PANEL, |ui| {
                if self.guide_module_heading(ui, &title, Some(&details)) {
                    self.stop_all_auditions();
                    self.guide.detour = None;
                    return;
                }
                match focus {
                    FocusKind::Choices(step) => self.guide_choices_card(ui, doc, step),
                    FocusKind::SoulTweaker(target) => {
                        self.guide_tweaker_card(ui, doc, target, self.mentor_level())
                    }
                    FocusKind::FieldMini => self.guide_field_mini_card(ui, doc),
                    FocusKind::SimpleArrangement => self.guide_arrangement_card(ui, doc),
                    FocusKind::VoiceSketch => self.guide_voice_sketch_card(ui, doc),
                    FocusKind::SongKits => self.guide_songkits_view(ui, doc),
                    FocusKind::MasterExport => self.guide_master_card(ui, doc),
                }
            });
            return;
        }

        let Some(active) = self.guide.active_module.clone() else {
            return;
        };
        if active.workform == PlanWorkform::Sound {
            return;
        }
        surface(ui, DARK, |ui| {
            let title = if active.workform == PlanWorkform::Arrangement {
                "De Bandstand".to_owned()
            } else {
                module_title(&active, &doc.project)
            };
            if self.guide_module_heading(ui, &title, active.offer.as_deref()) {
                self.close_guide_module();
                self.guide.selected_step = None;
                return;
            }
            match active.workform {
                PlanWorkform::Arrangement => self.guide_roles(ui, doc),
                PlanWorkform::Chords => self.guide_chords(ui, doc),
                PlanWorkform::Groove => self.guide_groove(ui, doc),
                PlanWorkform::Voice => self.guide_voice_sketch_card(ui, doc),
                PlanWorkform::Master => {
                    self.guide_vormgever_card(ui, doc);
                    self.guide_master_card(ui, doc);
                    self.guide_arc(ui, doc);
                }
                PlanWorkform::Field => self.guide_field_mini_card(ui, doc),
                PlanWorkform::Paint => {
                    if ui.keycap("Open Paint").clicked() {
                        self.switch_main_mode(MainMode::Studio);
                        self.editor = Editor::Paint;
                    }
                }
                PlanWorkform::Custom | PlanWorkform::Sound => {}
            }
        });
    }

    fn guide_module_heading(&mut self, ui: &mut Ui, title: &str, offer: Option<&str>) -> bool {
        let response = ui.horizontal(|ui| {
            ui.label(strong(title, 19.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Keycap::new("Sluit module").small()).clicked()
            })
            .inner
        });
        theme::paint_brushed_surface(ui, response.response.rect, 4., 0.36, true);
        if std::mem::take(&mut self.guide.module_opened) {
            response.response.scroll_to_me(Some(Align::TOP));
        }
        guide_offer(ui, offer);
        response.inner
    }

    fn guide_roles(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let plan = role_plan(&doc.project);
        let has_roles = doc
            .project
            .plan
            .as_ref()
            .is_some_and(|p| !p.roles.is_empty());
        let unlinked = track_roles(&doc.project)
            .into_iter()
            .filter(|track| !plan.roles.iter().any(|role| role.track == track.track));
        for (role, planned) in plan
            .roles
            .iter()
            .cloned()
            .map(|role| (role, has_roles))
            .chain(unlinked.map(|role| (role, false)))
        {
            ui.push_id((&role.id, &role.track), |ui| {
                theme::titanium_panel(ui, |ui| {
                    let linked = role
                        .track
                        .as_deref()
                        .filter(|name| doc.project.tracks.contains_key(*name));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(strong(display_nl::human_label(&role.name), 14.));
                        if planned && !role.job.is_empty() {
                            ui.label(small(role.job.replace('\u{2014}', " · ")).color(MUTED));
                        }
                        let button = if linked.is_some() {
                            "Bewerk klank →"
                        } else {
                            "Kies klank →"
                        };
                        if ui.small_keycap(button).clicked() {
                            let id = if planned {
                                role.id.clone()
                            } else {
                                role.track.clone().unwrap_or_else(|| role.id.clone())
                            };
                            self.open_guide_module(module(PlanWorkform::Sound, Some(id)));
                        }
                    });
                    if let Some(name) = linked {
                        self.bandstand_role_controls(ui, doc, name);
                    }
                });
            });
        }
        let mut adding_role = self.guide.module_editor.adding_role;
        self.bandstand_footer(ui, doc, &mut adding_role);
        self.guide.module_editor.adding_role = adding_role;
        let state = &mut self.guide.module_editor;
        if !state.adding_role {
            return;
        }
        let submitted = ui
            .horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.name)
                        .hint_text("Naam van de partij")
                        .desired_width(175.),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut state.job)
                        .hint_text("Wat draagt de partij bij?")
                        .desired_width(305.),
                );
                ui.add_enabled(
                    !state.name.trim().is_empty() && !state.job.trim().is_empty(),
                    Keycap::new("Voeg toe").accent(GOLD),
                )
                .clicked()
            })
            .inner;
        if submitted {
            let mut plan = plan;
            let id =
                crate::model::unique("partij", |id| plan.roles.iter().any(|role| role.id == id));
            plan.roles.push(PartRole {
                id,
                name: state.name.trim().replace('\u{2014}', " · "),
                job: state.job.trim().replace('\u{2014}', " · "),
                track: None,
            });
            let mut project = doc.project.clone();
            project.plan = Some(plan);
            self.mark_guide_step(&mut project, "Partij toegevoegd");
            match self.stage_master_change(doc, project, 0.) {
                Ok(()) => {
                    self.guide.module_editor.name.clear();
                    self.guide.module_editor.job.clear();
                    self.guide.module_editor.adding_role = false;
                    self.notice("Je partij staat klaar in PROEF.");
                }
                Err(error) => self.error(error),
            }
        }
    }

    fn guide_chords(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let state = &mut self.guide.module_editor;
        let changed = ui
            .horizontal_wrapped(|ui| {
                let key_changed = key_menu(ui, &mut state.key);
                harmony_knob_menu(ui, &mut state.harmony) || key_changed
            })
            .inner;
        if let Some(plan) = &doc.project.plan
            && !plan.chords.is_empty()
        {
            ui.label(strong(plan.chords.join(" · "), 14.).color(GOLD));
        }
        let key = state.key.clone();
        let harmony = state.harmony;
        self.guide_herkleur(ui, doc, &key);
        let build = |project: &mut Project| {
            project.key.clone_from(&key);
            if let Some(plan) = &mut project.plan {
                plan.key = Some(key.clone());
            }
            let spec = SoundCraftSpec {
                engine: if harmony == CraftHarmony::FacgceMaj9 {
                    CraftEngine::GuitarNeural
                } else {
                    CraftEngine::Synth
                },
                melody: CraftMelody::CirclingHypnotic,
                rhythm: if harmony == CraftHarmony::OpenFifthDrone {
                    CraftRhythm::FloatingDrone
                } else {
                    CraftRhythm::BreathingPulse
                },
                harmony,
                ..SoundCraftSpec::default()
            };
            if harmony == CraftHarmony::WarmMinor9
                && let Some(tonic) = key.split_whitespace().next()
            {
                project.key = format!("{tonic} minor");
            }
            let sections = std::mem::take(&mut project.sections);
            let track = build_crafted_track(project, &spec);
            project.sections = sections;
            project.key.clone_from(&key);
            track
        };
        const AUDITION: &str = "Hoor het akkoord";
        if changed && self.audition.guide_card() == Some(AUDITION) {
            let mut candidate = doc.project.clone();
            build(&mut candidate);
            self.seek(0.);
            self.start_guide_audition(doc, AUDITION, candidate);
        }
        self.guide_musical_card(ui, doc, AUDITION, harmony_description(harmony), build);
    }

    fn guide_groove(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        self.guide_levend_spel(ui, doc);
        let state = &mut self.guide.module_editor;
        let changed = ui
            .horizontal_wrapped(|ui| {
                ui.label(label("Tempo"));
                let tempo_changed = ui
                    .add(
                        egui::DragValue::new(&mut state.tempo)
                            .range(20.0..=300.0)
                            .speed(0.5)
                            .suffix(" BPM"),
                    )
                    .changed();
                ui.label(label("Ritmisch gevoel"));
                let feel_before = state.feel;
                egui::ComboBox::from_id_salt("guide_groove_feel")
                    .selected_text(state.feel.map_or("Eigen speelgevoel", feel_label))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut state.feel, None, "Eigen speelgevoel");
                        for feel in [
                            CraftRhythm::BreathingPulse,
                            CraftRhythm::LooseHumanSwing,
                            CraftRhythm::ForwardDrive,
                            CraftRhythm::FloatingDrone,
                            CraftRhythm::OshoStillnessPauses,
                            CraftRhythm::MathAsymmetric332,
                        ] {
                            ui.selectable_value(&mut state.feel, Some(feel), feel_label(feel));
                        }
                    });
                tempo_changed || feel_before != state.feel
            })
            .inner;
        let (tempo, feel) = (state.tempo, state.feel);
        for profile in Groove::ALL {
            let build = |project: &mut Project| {
                project.tempo_bpm = tempo;
                if let Some(plan) = &mut project.plan {
                    plan.tempo_bpm = Some(tempo);
                }
                profile.build(project, feel)
            };
            if changed && self.audition.guide_card() == Some(profile.title()) {
                let mut candidate = doc.project.clone();
                build(&mut candidate);
                self.seek(0.);
                self.start_guide_audition(doc, profile.title(), candidate);
            }
            self.guide_musical_card(ui, doc, profile.title(), profile.description(), build);
        }
    }

    fn guide_arc(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        self.guide_ademreis(ui, doc);
        let has_music = doc
            .project
            .tracks
            .values()
            .any(|track| !track.clips.is_empty());
        let threshold = self.audition.guide_card() == Some("Stilte voor de climax");
        let mut projected = Project {
            time_signature: doc.project.time_signature,
            tide: doc.project.tide.clone(),
            ..Project::default()
        };
        apply_whole_song_arc(&mut projected, threshold);
        let end_beat = projected.beats_per_bar() * 48.;
        surface(ui, INK, |ui| {
            ui.label(label("48 MATEN"));
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.), Sense::hover());
            let p = ui.painter_at(rect);
            let mut sections: Vec<_> = projected.sections.iter().collect();
            sections.sort_by(|a, b| a.1.start_beats.total_cmp(&b.1.start_beats));
            for (index, (name, section)) in sections.into_iter().enumerate() {
                let start = section.start_beats / end_beat;
                let stop = (section.start_beats + section.length_beats) / end_beat;
                let left = rect.left() + rect.width() * start as f32;
                let right = rect.left() + rect.width() * stop as f32;
                let panel =
                    Rect::from_min_max(pos2(left, rect.top()), pos2(right - 1., rect.bottom()));
                p.rect_filled(panel, 3., if index % 2 == 0 { DARK } else { PANEL });
                p.line_segment(
                    [panel.left_top(), panel.left_bottom()],
                    Stroke::new(1., LINE),
                );
                p.text(
                    pos2(left + 6., panel.bottom() - 3.),
                    egui::Align2::LEFT_BOTTOM,
                    name,
                    egui::FontId::proportional(11.),
                    MUTED,
                );
            }
            let ridge = (0..=96)
                .map(|bin| {
                    let fraction = bin as f32 / 96.;
                    let tide = projected.tide_at_beat(f64::from(fraction) * end_beat) as f32;
                    pos2(
                        rect.left() + rect.width() * fraction,
                        rect.bottom() - 17. - 40. * tide,
                    )
                })
                .collect();
            p.add(egui::Shape::line(ridge, Stroke::new(1.5, GOLD)));
        });
        if !has_music {
            ui.label(small("Zet eerst een hoorbare partij in je stuk om de spanningsboog te kunnen beluisteren."));
        }
        ui.add_enabled_ui(has_music, |ui| {
            for (title, description, threshold) in [
                ("Ademende spanningsboog", "Volume en filter openen geleidelijk naar de climax en vallen terug in de uitloop.", false),
                ("Stilte voor de climax", "Op maat 20 breekt de ruimte af. De climax brengt het volle geluid terug.", true),
            ] {
                self.guide_musical_card(ui, doc, title, description, |project| {
                    apply_whole_song_arc(project, threshold);
                    format!("{title} op je stuk gezet")
                });
            }
        });
    }

    fn guide_musical_card(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        title: &str,
        detail: &str,
        build: impl Fn(&mut Project) -> String,
    ) {
        let hearing = self.audition.guide_card() == Some(title);
        surface(ui, PANEL, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(strong(title, 14.));
                    ui.label(small(detail));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(Keycap::new("Zet in mijn stuk").accent(GOLD))
                        .clicked()
                    {
                        let mut candidate = doc.project.clone();
                        let result = build(&mut candidate);
                        self.mark_guide_step(&mut candidate, title);
                        self.offer_master_change(doc, candidate, 0., &result);
                    }
                    if cockpit_led_button(
                        ui,
                        if hearing { "▪ Stop" } else { "Proefluister" },
                        hearing,
                        GOLD,
                    )
                    .clicked()
                    {
                        if hearing {
                            self.stop_all_auditions();
                        } else {
                            let mut candidate = doc.project.clone();
                            build(&mut candidate);
                            self.seek(0.);
                            self.start_guide_audition(doc, title, candidate);
                        }
                    }
                });
            });
        });
    }
}

fn guide_offer(ui: &mut Ui, offer: Option<&str>) {
    if let Some(offer) = offer.filter(|offer| !offer.trim().is_empty()) {
        ui.label(RichText::new(offer.replace('\u{2014}', " · ")).color(BONE));
    }
}

fn module_title(module: &GuideModule, project: &Project) -> String {
    let label = match module.workform {
        PlanWorkform::Sound => "Klanklab",
        PlanWorkform::Master => "Opbouw & Master",
        _ => module_label(module.workform),
    };
    if let Some(role) = &module.role {
        let name = project
            .plan
            .as_ref()
            .and_then(|plan| plan.roles.iter().find(|candidate| candidate.id == *role))
            .map_or(role.as_str(), |candidate| candidate.name.as_str());
        format!("{label} · {name}")
    } else {
        label.into()
    }
}

fn harmony_description(harmony: CraftHarmony) -> &'static str {
    match harmony {
        CraftHarmony::FacgceMaj9 => {
            "Open FACGCE-snaren laten de negende boven de grondtoon zweven."
        }
        CraftHarmony::WarmMinor9 => {
            "Een kleine terts en hoge negende dragen een warme, donkere kleur."
        }
        CraftHarmony::BittersweetCluster => "De tonen rond het octaaf schuren zacht tegen elkaar.",
        CraftHarmony::OpenFifthDrone => "Kwinte en octaaf geven de grondtoon ruimte zonder terts.",
        CraftHarmony::SuspendedTension => "De kwart blijft hangen waar je een terts verwacht.",
    }
}

fn feel_label(feel: CraftRhythm) -> &'static str {
    match feel {
        CraftRhythm::BreathingPulse => "Ademende puls",
        CraftRhythm::LooseHumanSwing => "Menselijke swing",
        CraftRhythm::ForwardDrive => "Voorwaartse tred",
        CraftRhythm::FloatingDrone => "Lange, losse inzetten",
        CraftRhythm::OshoStillnessPauses => "Pauze vóór de inzet",
        CraftRhythm::MathAsymmetric332 => "3+3+2",
    }
}

#[derive(Clone, Copy)]
enum Groove {
    Osho,
    Kala,
    Bansuri,
    Midwest,
}

impl Groove {
    const ALL: [Self; 4] = [Self::Osho, Self::Kala, Self::Bansuri, Self::Midwest];

    fn title(self) -> &'static str {
        match self {
            Self::Osho => "Diepe stiltes",
            Self::Kala => "Geaarde hartslag",
            Self::Bansuri => "Golvende adem",
            Self::Midwest => "Midwest Emo 3+3+2",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Osho => "Laat de hele ruimte even wegvallen tussen twee inzetten.",
            Self::Kala => "Lage huidresonantie volgt de klemtonen van een spreekritme.",
            Self::Bansuri => "Glijdende bamboetonen volgen de buiging van een gezongen zin.",
            Self::Midwest => {
                "Open gitaarsnaren en drie ongelijke accenten trekken naar de volgende maat."
            }
        }
    }

    fn build(self, project: &mut Project, feel: Option<CraftRhythm>) -> String {
        let beats = project.beats_per_bar();
        let cadence = |profile| {
            let mut analysis = nada_core::cadence::from_profile(profile, 16, beats);
            if let Some(feel) = feel {
                for (index, onset) in analysis.onsets.iter_mut().enumerate() {
                    let length = onset.length_beats;
                    let strength = onset.strength;
                    let (duration, accent) = match feel {
                        CraftRhythm::BreathingPulse => {
                            (1., 0.78 + 0.22 * (index as f32 * 0.67).cos())
                        }
                        CraftRhythm::LooseHumanSwing => {
                            (if index % 2 == 0 { 1.22 } else { 0.78 }, 1.)
                        }
                        CraftRhythm::ForwardDrive => (0.82, 1.16),
                        CraftRhythm::FloatingDrone => (1.45, 0.85),
                        CraftRhythm::OshoStillnessPauses => (0.5, 0.95),
                        CraftRhythm::MathAsymmetric332 => (
                            0.8,
                            if matches!(index % 8, 0 | 3 | 6) {
                                1.25
                            } else {
                                0.73
                            },
                        ),
                    };
                    onset.length_beats = length * duration;
                    onset.strength = (strength * accent).clamp(0.25, 0.92);
                }
            }
            analysis
        };
        match self {
            Self::Osho => {
                if project.tracks.values().all(|track| track.clips.is_empty()) {
                    build_crafted_track(
                        project,
                        &SoundCraftSpec {
                            timbre: CraftTimbre::ThroatChoir,
                            rhythm: feel.unwrap_or(CraftRhythm::OshoStillnessPauses),
                            ..SoundCraftSpec::default()
                        },
                    );
                }
                nada_core::cadence::apply_pauses_to_tide(
                    project,
                    &cadence(SpeechProfile::Osho),
                    true,
                );
                "Diepe stiltes in de ruimtelaag gezet".into()
            }
            Self::Kala => nada_core::cadence::add_cadence_track(
                project,
                &cadence(SpeechProfile::Sadhguru),
                CadenceTarget::Kala,
                "hartslag",
            ),
            Self::Bansuri => nada_core::cadence::add_cadence_track(
                project,
                &cadence(SpeechProfile::Maharishi),
                CadenceTarget::Bansuri,
                "golvende_adem",
            ),
            Self::Midwest => build_crafted_track(
                project,
                &SoundCraftSpec {
                    engine: CraftEngine::GuitarNeural,
                    rhythm: feel.unwrap_or(CraftRhythm::MathAsymmetric332),
                    ..SoundCraftSpec::default()
                },
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};

    #[test]
    fn role_and_plan_chips_open_one_inline_module_at_a_time() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let doc = ui.open_empty_project();
        let mut project = doc.project.clone();
        let mut plan = role_plan(&project);
        plan.roles.push(PartRole {
            id: "bas".into(),
            name: "Bas".into(),
            job: "Draagt het refrein met een lange, warme grondtoon.".into(),
            track: None,
        });
        plan.steps.push(PlanStep {
            id: "bas-klank".into(),
            title: "Baskleur".into(),
            task: "Laat de aanslag van de bas onder de kick verdwijnen.".into(),
            workform: PlanWorkform::Sound,
            role: Some("bas".into()),
            ..PlanStep::default()
        });
        project.plan = Some(plan);
        ui.studio.doc = Some(Arc::new(doc.with_project(project)));
        ui.studio.switch_main_mode(MainMode::Guide);

        let guide = ui.draw(vec![]);
        ui.click(text_rect(&guide, "Bas").center());
        let guide = ui.draw(vec![]);
        assert_eq!(
            ui.studio.guide.active_module,
            Some(module(PlanWorkform::Sound, Some("bas".into())))
        );
        assert_eq!(text_rects(&guide, "Sluit module").len(), 1);
        assert!(text_rects(&guide, "Open het Klanklab").is_empty());
        let quick_switch = text_rect(&guide, "Klanklab");
        let module_close = text_rect(&guide, "Sluit module");
        let apply = text_rect(&guide, "Gebruik voor Bas");
        let composer = text_rect(&guide, "Verstuur");
        assert!(quick_switch.top() < 150.);
        assert!(module_close.top() > quick_switch.bottom());
        assert!(composer.top() > apply.bottom() + 170.);
        assert!(text_rect(&guide, "Subtiel").bottom() < text_rect(&guide, "Info").top());
        ui.scroll(pos2(1000., 501.), -880.);
        let bottom = ui.draw(vec![]);
        assert_eq!(text_rect(&bottom, "Sluit module"), module_close);
        assert_eq!(text_rect(&bottom, "Gebruik voor Bas"), apply);
        for fx in ["Herinnering", "Verwering", "Spiegelbeeld", "Zwaartekracht"] {
            let rect = text_rect(&bottom, fx);
            assert!(rect.top() > module_close.bottom() && rect.bottom() < composer.top());
        }

        let guide = ui.click(text_rect(&guide, "Baskleur").center());
        assert_eq!(ui.studio.guide.selected_step.as_deref(), Some("bas-klank"));
        assert_eq!(text_rects(&guide, "Sluit module").len(), 1);
        ui.click(text_rect(&guide, "Akkoorden").center());
        let guide = ui.draw(vec![]);
        assert_eq!(
            ui.studio.guide.active_module.as_ref().unwrap().workform,
            PlanWorkform::Chords
        );
        assert_eq!(text_rects(&guide, "Sluit module").len(), 1);
        ui.click(text_rect(&guide, "Sluit module").center());
        assert!(ui.studio.guide.active_module.is_none());
    }

    #[test]
    fn only_completed_modules_reopen_from_history() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.open_empty_project();
        ui.studio.switch_main_mode(MainMode::Guide);
        let chords = module(PlanWorkform::Chords, None);
        let groove = module(PlanWorkform::Groove, None);
        ui.studio.open_guide_module(chords.clone());
        ui.studio.complete_guide_module();
        ui.studio.open_guide_module(groove);
        assert_eq!(
            ui.studio.guide.completed_modules.as_slice(),
            std::slice::from_ref(&chords)
        );
        let guide = ui.draw(vec![]);
        ui.click(text_rect(&guide, "✓ Akkoorden").center());
        assert_eq!(ui.studio.guide.active_module, Some(chords.clone()));
        assert_eq!(ui.studio.guide.completed_modules, [chords]);
    }

    #[test]
    fn groove_options_generate_valid_distinct_and_audible_arrangements() {
        let mut variants = Vec::new();
        for option in Groove::ALL {
            let mut project = Project::default();
            option.build(&mut project, None);
            project.validate().unwrap();
            let mut engine =
                nada_core::Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
            let mut audio = vec![[0., 0.]; nada_core::SAMPLE_RATE as usize];
            engine.render(&mut audio);
            assert!(audio.iter().flatten().all(|sample| sample.is_finite()));
            assert!(
                audio.iter().flatten().any(|sample| sample.abs() > 0.005),
                "{}",
                option.title()
            );
            assert!(variants.iter().all(|previous| previous != &audio));
            variants.push(audio);
        }
    }
}
