use super::*;
use egui::{Align2, Area, Order, Response, RichText, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardSide {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoverInfo {
    pub title: String,
    pub body: String,
    pub tip: Option<String>,
    side: CardSide,
}

impl HoverInfo {
    pub(crate) fn record(
        slot: &mut Option<Self>,
        response: &Response,
        title: &str,
        body: &str,
        tip: Option<&str>,
    ) {
        if (response.hovered() || slot.is_none())
            && let Some(info) = hover_info(response, title, body, tip)
        {
            *slot = Some(info);
        }
    }
}

fn hover_info(resp: &Response, title: &str, body: &str, tip: Option<&str>) -> Option<HoverInfo> {
    (resp.hovered() || resp.has_focus()).then(|| {
        let x = resp.hover_pos().unwrap_or_else(|| resp.rect.center()).x;
        let side = if x < resp.ctx.content_rect().center().x {
            CardSide::Right
        } else {
            CardSide::Left
        };
        HoverInfo {
            title: title.into(),
            body: body.into(),
            tip: tip.map(str::to_owned),
            side,
        }
    })
}

fn info_shortcut(ctx: &Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: Key::F1,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                    ..
                }
            )
        })
    })
}

impl Studio {
    pub(crate) fn note_hover(
        &mut self,
        resp: &Response,
        title: &str,
        body: &str,
        tip: Option<&str>,
    ) {
        if self.info_view {
            HoverInfo::record(&mut self.hover_info, resp, title, body, tip);
        }
    }

    pub(crate) fn info_shortcut(&mut self, ctx: &Context) {
        if info_shortcut(ctx) {
            self.toggle_info_view();
        }
    }

    fn toggle_info_view(&mut self) {
        self.info_view = !self.info_view;
        self.prefs.info_view = self.info_view;
        self.send(Command::SavePreferences(self.prefs.clone()));
    }

    pub(crate) fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            use crate::glyphs::{self, Glyph};
            let info = glyphs::button(ui, Glyph::Info, "Info", self.info_view, 0.0);
            if info.clicked() {
                self.toggle_info_view();
            }
            self.note_hover(
                &info,
                "Info View",
                "Lees wat een bediening muzikaal doet terwijl je die aanwijst.",
                Some("F1"),
            );
            ui.separator();
            let activity = if self.agent_nada.busy() {
                crate::agent_nada::agent_pulse(ui.ctx())
            } else {
                0.
            };
            let agent = glyphs::button(
                ui,
                Glyph::AgentNada,
                "Agent Nada",
                self.agent_nada.open || self.agent_nada.busy(),
                activity,
            );
            self.note_hover(
                &agent,
                "Agent Nada",
                "Vraag om advies of laat een bewerkbaar voorstel maken.",
                None,
            );
            if agent.clicked() {
                self.toggle_agent_nada(ui.ctx());
            }
            self.voice_stop_button(ui);
            let status = self.status.lines().next().unwrap_or_default();
            if !status.is_empty() {
                ui.separator();
                ui.label(
                    RichText::new(status)
                        .color(if self.fault { GOLD } else { FAINT })
                        .size(11.),
                )
                .on_hover_text(&self.status);
            }
            if self.pending {
                ui.label(small("Opslaan…"));
            }
        });
    }

    pub(crate) fn show_info_view(
        &mut self,
        ctx: &Context,
        mut workspace: egui::Rect,
        bottom_bar_top: f32,
    ) {
        if !self.info_view {
            self.last_hover_info = None;
            return;
        }
        if let Some(info) = &self.hover_info {
            self.last_hover_info = Some(info.clone());
        }
        let Some(info) = self.last_hover_info.clone() else {
            return;
        };
        workspace.max.y = workspace.max.y.min(bottom_bar_top);
        let workspace = workspace.shrink2(vec2(12., 7.));
        if workspace.width() < 160. || workspace.height() < 78. {
            return;
        }
        let corner = match info.side {
            CardSide::Left => Align2::LEFT_BOTTOM,
            CardSide::Right => Align2::RIGHT_BOTTOM,
        };
        let start = self.doc.is_none() && self.main_mode != MainMode::Kweek;
        let width = workspace.width().min(if start { 368. } else { 300. });
        let height = workspace.height().min(94.);
        let area = Area::new(egui::Id::unique("nada_info_view"))
            .constrain_to(workspace)
            .default_width(width)
            .order(Order::Foreground)
            .movable(false);
        let area = if start {
            let x = match info.side {
                CardSide::Left => workspace.left(),
                CardSide::Right => workspace.right() - width,
            };
            area.fixed_pos(egui::pos2(x, workspace.bottom() - height))
                .default_height(height)
        } else {
            area.anchor(corner, Vec2::ZERO)
        };
        let ask = area
            .show(ctx, |ui| {
                cockpit_frame(false)
                    .fill(OBSIDIAN)
                    .stroke(Stroke::new(1., NEON_SOFT))
                    .inner_margin(if start { 8 } else { 12 })
                    .show(ui, |ui| {
                        ui.set_width(width - if start { 18. } else { 26. });
                        let ask = |ui: &mut Ui| {
                            ui.add_enabled(
                                !self.agent_nada.busy(),
                                Keycap::new("Vraag Agent Nada →").small(),
                            )
                            .clicked()
                        };
                        let details = |ui: &mut Ui| {
                            ui.label(RichText::new(&info.body).color(MUTED));
                            if let Some(tip) = &info.tip {
                                ui.label(small(tip));
                            }
                        };
                        if start {
                            ui.set_height(height - 18.);
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.spacing_mut().interact_size.y = 18.;
                            let header = ui.horizontal_top(|ui| {
                                let max_title = (ui.available_width() - 145.).max(55.);
                                ui.add_sized(
                                    [max_title, 0.],
                                    egui::Label::new(strong(&info.title, 14.)).truncate(),
                                )
                                .on_hover_text(&info.title);
                                ask(ui)
                            });
                            // Leave room for the measured header, frame margins and the button's lower bevel.
                            let room = height - header.response.rect.height() - 26.;
                            egui::ScrollArea::vertical()
                                .id_salt(&info.title)
                                .auto_shrink([false, true])
                                .max_height(room.max(14.))
                                .show(ui, details);
                            header.inner
                        } else {
                            ui.label(strong(&info.title, 14.));
                            details(ui);
                            ask(ui)
                        }
                    })
                    .inner
            })
            .inner;
        if ask {
            let question = format!(
                "Wat doet '{}' precies en wat hoor ik als ik het gebruik?",
                info.title
            );
            self.agent_nada.pinned_info = Some(info);
            self.open_agent_nada();
            self.ask_agent_nada(ctx, question);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect};
    use egui::{Event, RawInput, Rect};

    #[test]
    fn info_card_stays_opposite_the_hover_and_can_be_clicked() {
        let ctx = Context::default();
        let mut studio = TestUi::new().studio;
        studio.info_view = true;
        studio.main_mode = MainMode::Studio;
        let view = Rect::from_min_size(egui::Pos2::ZERO, vec2(1080., 620.));
        let id = egui::Id::unique("nada_info_view");
        let requests = crate::agent_nada::mock_worker(&mut studio);
        let session = studio.agent_nada.conversation.session_id();
        studio
            .agent_nada
            .conversation
            .record_local_reply("Wat hoor ik?", "Luister naar de inzet.");
        studio.agent_nada.open = false;
        let mut render = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(view),
                    events,
                    ..Default::default()
                },
                |ui| {
                    studio.hover_info = None;
                    for (x, title) in [(30.0, "Left control"), (1030.0, "Right control")] {
                        let rect = Rect::from_center_size(egui::pos2(x, 480.0), vec2(40., 30.));
                        let response =
                            ui.interact(rect, egui::Id::unique(title), egui::Sense::click());
                        studio.note_hover(&response, title, "Control help", None);
                    }
                    studio.show_info_view(&ctx, view, view.bottom());
                },
            );
            output.textures_delta.clear();
            output
        };
        render(vec![]);
        for (x, right) in [(30.0, true), (1030.0, false)] {
            render(vec![Event::PointerMoved(egui::pos2(x, 480.))]);
            render(vec![]);
            let rect = egui::AreaState::load(&ctx, id).unwrap().rect();
            assert_eq!(rect.center().x > view.center().x, right);
        }
        let frame = render(vec![]);
        let link = text_rect(&frame, "Vraag Agent Nada →").center();
        let button = |pressed| Event::PointerButton {
            pos: link,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(link)]);
        render(vec![button(true)]);
        render(vec![button(false)]);
        assert!(studio.agent_nada.open);
        assert!(studio.agent_nada.busy());
        assert_eq!(
            studio.agent_nada.messages[0].prompt,
            "Wat doet 'Right control' precies en wat hoor ik als ik het gebruik?"
        );
        assert_eq!(
            studio.agent_nada.pinned_info.as_ref().unwrap().title,
            "Right control"
        );
        let (request, _) = requests.try_recv().unwrap();
        assert_eq!(request.conversation.session_id(), session);
        assert_eq!(request.conversation.visible_turns().len(), 1);
        assert_eq!(
            request.direction.studio.hovered_title.as_deref(),
            Some("Right control")
        );
    }

    #[test]
    fn info_view_clears_bottom_controls_in_each_mode_at_1080_by_620() {
        let mut ui = TestUi::new();
        ui.studio.info_view = true;
        ui.studio.last_hover_info = Some(HoverInfo {
            title: "Info View".into(),
            body: "Read about the active control.".into(),
            tip: None,
            side: CardSide::Right,
        });
        let card = |ctx: &Context| {
            egui::AreaState::load(ctx, egui::Id::unique("nada_info_view"))
                .unwrap()
                .rect()
        };
        let doc = ui.open_empty_project();
        let proposed = "tempo_bpm = 132";
        let change = PendingChange {
            dir: doc.dir.clone(),
            original_text: doc.text.clone(),
            proposed_text: proposed.into(),
            generated_files: vec![],
            diff: nada_agent::ProjectDiff::between(&doc.text, proposed),
            wrote_full_project: false,
        };
        for drawer in [false, true] {
            ui.studio.agent_nada.open = drawer;
            ui.studio.pending_change = Some(Box::new(change.clone()));
            for mode in [MainMode::Studio, MainMode::Guide] {
                ui.studio.main_mode = mode;
                ui.draw(vec![]);
                let frame = ui.draw(vec![]);
                let card = card(&ui.ctx);
                for control in ["Voor", "Na", "Bewaar", "Weggooien"] {
                    assert!(
                        !card.intersects(text_rect(&frame, control)),
                        "{mode:?}, {control}"
                    );
                }
                if drawer {
                    assert!(card.right() < text_rect(&frame, "(·) Agent Nada").left());
                }
            }
        }
        ui.studio.main_mode = MainMode::Kweek;
        for stillness in [false, true] {
            ui.studio.stillness = stillness;
            ui.draw(vec![]);
            let frame = ui.draw(vec![]);
            assert!(card(&ui.ctx).bottom() < text_rect(&frame, "Tik").top());
        }
    }

    #[test]
    fn start_info_card_has_clearance_on_every_step_at_both_window_sizes() {
        let breadcrumb = ["1. Verhaal", "2. Eerste klank", "3. Werkplek"];
        let files = ["Open een project…", "Recent", "Voorbeelden"];
        let step_controls: &[&[&str]] = &[
            &[
                "Waar begint je stuk?",
                "Neurie of spreek je begin",
                "Verder naar eerste klank →",
                "Sla over naar werkplek →",
            ],
            &[
                "← Terug naar verhaal",
                "Bouw je eerste klank",
                "Luister schets",
                "Verras me",
                "Herstel",
                "15 Zielen",
                "18 Klanken",
            ],
            &["Guide", "Kweek", "Studio", "← Opnieuw kiezen"],
        ];
        for compact in [true, false] {
            for drawer in [true, false] {
                for side in [CardSide::Left, CardSide::Right] {
                    let mut ui = TestUi::new();
                    ui.size = if compact {
                        vec2(1080., 620.)
                    } else {
                        vec2(1280., 760.)
                    };
                    ui.studio.agent_nada.open = drawer;
                    ui.studio.info_view = true;
                    ui.studio.last_hover_info = Some(HoverInfo {
                        title: "Inktstreek".into(),
                        body: "Houd de streek vast om te luisteren. Laat los om een klank uit te laten waaieren. ".repeat(4),
                        tip: Some("Spatie".into()),
                        side,
                    });
                    for (step, controls) in breadcrumb.into_iter().zip(step_controls) {
                        let frame = ui.draw(vec![]);
                        ui.click(text_rect(&frame, step).center());
                        ui.draw(vec![]);
                        let frame = ui.draw(vec![]);
                        let card =
                            egui::AreaState::load(&ui.ctx, egui::Id::unique("nada_info_view"))
                                .unwrap()
                                .rect();
                        assert!(card.bottom() <= ui.size.y - 27.);
                        for name in breadcrumb.into_iter().chain(controls.iter().copied()) {
                            let control = text_rect(&frame, name);
                            assert!(
                                control.bottom() < card.top(),
                                "{step}: overlapping {name} at {:?}, drawer={drawer}, {side:?}",
                                ui.size
                            );
                        }
                        for file in files {
                            let control = text_rect(&frame, file);
                            if compact {
                                assert!(card.bottom() < control.top(), "{step}: {file}");
                            } else {
                                assert!(card.top() > control.bottom(), "{step}: {file}");
                            }
                        }
                        if let Some(response) =
                            ui.ctx.read_response(egui::Id::unique("obsidian_story"))
                            && response.interact_rect.is_positive()
                        {
                            assert!(!card.intersects(response.interact_rect), "{step}: verhaal");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn start_sculptor_info_view_leaves_scrolled_controls_and_the_next_action_reachable() {
        for size in [vec2(1080., 620.), vec2(1280., 760.)] {
            let mut ui = TestUi::new();
            ui.size = size;
            ui.studio.info_view = true;
            let first = ui.draw(vec![]);
            ui.click(text_rect(&first, "2. Eerste klank").center());
            let frame = ui.draw(vec![]);
            ui.click(text_rect(&frame, "18 Klanken").center());
            let frame = ui.draw(vec![]);
            ui.click(text_rect(&frame, "Glas, Piano & Orgel").center());
            let frame = ui.draw(vec![]);
            let start = text_rect(&frame, "Glas dat zacht oplicht").center();
            let frame = ui.scroll(start, -1000.);
            let next = text_rect(&frame, "Verder naar werkplek →");
            ui.draw(vec![egui::Event::PointerMoved(next.center())]);
            let frame = ui.draw(vec![]);
            text_rect(&frame, "Verder naar werkplek");
            let card = egui::AreaState::load(&ui.ctx, egui::Id::unique("nada_info_view"))
                .unwrap()
                .rect();
            let question = text_rect(&frame, "Vraag akkoorden of tips aan Agent Nada →");
            assert!(!card.intersects(question));
            assert!(next.bottom() < card.top());
            ui.click(next.center());
            text_rect(&ui.draw(vec![]), "Kweek");
        }
    }

    #[test]
    fn f1_toggles_on_press_and_preferences_round_trip() {
        let ctx = Context::default();
        let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert!(prefs.info_view);
        for repeat in [false, true] {
            ctx.run_ui(
                RawInput {
                    events: vec![Event::Key {
                        key: Key::F1,
                        physical_key: None,
                        pressed: true,
                        repeat,
                        modifiers: Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |_| {
                    if info_shortcut(&ctx) {
                        prefs.info_view = !prefs.info_view;
                    }
                },
            )
            .textures_delta
            .clear();
        }
        prefs.organism_keys = true;
        let saved = serde_json::to_string(&prefs).unwrap();
        let loaded: Preferences = serde_json::from_str(&saved).unwrap();
        assert!(!loaded.info_view);
        assert!(loaded.organism_keys);
    }
}
