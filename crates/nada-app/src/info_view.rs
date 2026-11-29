use super::*;
use egui::{Align2, Area, Frame, Order, Response, RichText, Stroke};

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
            let thinking = self.ask_job.is_some() || self.obsidian.agent_busy();
            let activity = if thinking {
                self.position.field.phase_x.abs().clamp(0.0, 1.0)
            } else {
                0.0
            };
            let agent = glyphs::button(
                ui,
                Glyph::AgentNada,
                "Agent Nada",
                self.agent_open,
                activity,
            );
            self.note_hover(
                &agent,
                "Agent Nada",
                "Vraag om advies of laat een bewerkbaar voorstel maken.",
                None,
            );
            if agent.clicked() {
                self.agent_open = !self.agent_open;
                self.agent_focus = self.agent_open;
            }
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

    pub(crate) fn show_info_view(&mut self, ctx: &Context, bottom_bar_top: f32) {
        if !self.info_view {
            self.last_hover_info = None;
            return;
        }
        if let Some(info) = &self.hover_info {
            self.last_hover_info = Some(info.clone());
        }
        let Some(info) = self.last_hover_info.as_ref() else {
            return;
        };
        let mut ask = false;
        let (corner, x) = match info.side {
            CardSide::Left => (Align2::LEFT_BOTTOM, 12.),
            CardSide::Right => (Align2::RIGHT_BOTTOM, -12.),
        };
        Area::new(egui::Id::unique("nada_info_view"))
            .anchor(
                corner,
                vec2(x, bottom_bar_top - ctx.content_rect().bottom() - 7.),
            )
            .order(Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(OBSIDIAN)
                    .stroke(Stroke::new(1., LINE))
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_width(276.);
                        ui.label(strong(&info.title, 14.));
                        ui.label(RichText::new(&info.body).color(MUTED));
                        if let Some(tip) = &info.tip {
                            ui.label(small(tip));
                        }
                        ask = ui.link("Vraag Agent Nada →").clicked();
                    });
            });
        if ask {
            self.prompt = format!(
                "Leg uit hoe {} muzikaal werkt in Nada Shesha en hoe ik het creatief kan inzetten.",
                info.title
            );
            self.agent_open = true;
            self.agent_focus = true;
        }
    }

    pub(crate) fn agent_window(&mut self, ctx: &Context) {
        if !self.agent_open {
            self.agent_focus = false;
            return;
        }
        let id = egui::Id::unique("nada_agent_window");
        // Earlier versions allowed this window to be collapsed.
        if let Some(mut state) =
            egui::collapsing_header::CollapsingState::load(ctx, id.with("collapsing"))
            && !state.is_open()
        {
            state.set_open(true);
            state.store(ctx);
        }
        let mut open = self.agent_open;
        egui::Window::new("Agent Nada")
            .id(id)
            .open(&mut open)
            .collapsible(false)
            .default_width(460.)
            .default_pos(egui::pos2(
                (ctx.content_rect().right() - 500.).max(16.),
                88.,
            ))
            .show(ctx, |ui| {
                if self.doc.is_some() {
                    egui::ScrollArea::vertical()
                        .max_height(290.)
                        .show(ui, |ui| self.conversation_panel(ui));
                    if self.main_mode == MainMode::Kweek || self.stillness {
                        self.preview_bar(ui);
                    }
                } else if let Some(reply) = &self.obsidian.agent_reply {
                    ui.label(RichText::new(reply).color(MUTED));
                }
                let busy = self.ask_job.is_some() || self.obsidian.agent_busy();
                let prompt_id = egui::Id::unique("nada_agent_text");
                let submit = !busy
                    && (self.agent_focus || ctx.memory(|memory| memory.has_focus(prompt_id)))
                    && ui.input_mut(|input| {
                        input.consume_key(Modifiers::COMMAND, Key::Enter)
                            || input.consume_key(Modifiers::CTRL, Key::Enter)
                    });
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.prompt)
                        .id(prompt_id)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .hint_text("Wat wil je muzikaal onderzoeken?"),
                );
                if self.agent_focus {
                    response.request_focus();
                }
                if busy {
                    if ui.link("Stop").clicked() {
                        self.cancel_ask();
                        self.obsidian.cancel_agent();
                    }
                } else if (ui.link("Vraag →").clicked() || submit) && !self.prompt.trim().is_empty()
                {
                    if self.doc.is_some() {
                        self.launch_ask(ctx);
                    } else {
                        self.ask_from_obsidian(ctx);
                    }
                }
            });
        self.agent_focus = false;
        self.agent_open = open;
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
                    studio.show_info_view(&ctx, view.bottom());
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
        assert!(studio.agent_open);
        assert!(studio.prompt.contains("Right control"));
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
        ui.draw(vec![]);
        let frame = ui.draw(vec![]);
        for link in ["Naar Kweek", "Open een project…", "Recent", "Voorbeelden"] {
            assert!(!card(&ui.ctx).intersects(text_rect(&frame, link)), "{link}");
        }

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
        for preview in [false, true] {
            ui.studio.pending_change = preview.then(|| Box::new(change.clone()));
            for (mode, controls) in [
                (MainMode::Studio, ["Before", "After"]),
                (MainMode::Guide, ["Voor", "Na"]),
            ] {
                ui.studio.main_mode = mode;
                ui.draw(vec![]);
                let frame = ui.draw(vec![]);
                let card = card(&ui.ctx);
                let prompt = ui
                    .ctx
                    .read_response(egui::Id::unique("nada_prompt"))
                    .unwrap();
                assert!(
                    card.bottom() < prompt.rect.top(),
                    "{mode:?}, preview={preview}"
                );
                if preview {
                    for control in controls {
                        assert!(
                            card.bottom() < text_rect(&frame, control).top(),
                            "{control}"
                        );
                    }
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
    fn agent_window_reopens_old_collapsed_state_and_cannot_collapse_again() {
        use egui::collapsing_header::CollapsingState;

        let mut ui = TestUi::new();
        let window = egui::Id::unique("nada_agent_window");
        let collapsing = window.with("collapsing");
        let mut state = CollapsingState::load_with_default_open(&ui.ctx, collapsing, false);
        state.set_open(false);
        state.store(&ui.ctx);
        ui.studio.agent_open = true;
        ui.studio.agent_focus = true;
        ui.draw(vec![]);
        assert!(!ui.studio.agent_focus);
        assert!(
            CollapsingState::load(&ui.ctx, collapsing)
                .unwrap()
                .is_open()
        );

        ui.draw(vec![]);
        let rect = egui::AreaState::load(&ui.ctx, window).unwrap().rect();
        let title = egui::pos2(rect.center().x, rect.top() + 12.);
        ui.click(title);
        ui.click(title);
        assert!(
            CollapsingState::load(&ui.ctx, collapsing)
                .unwrap()
                .is_open()
        );
        ui.draw(vec![]);
        assert!(ui.studio.editor_keys(&ui.ctx));
    }

    #[test]
    fn hover_captures_title_body_and_tip() {
        let ctx = Context::default();
        let render = |ui: &mut Ui| {
            let response = ui.label("Depth");
            (
                response.rect.center(),
                hover_info(&response, "Depth", "Balance", Some("Night")),
            )
        };
        let mut at = egui::Pos2::ZERO;
        ctx.run_ui(RawInput::default(), |ui| at = render(ui).0)
            .textures_delta
            .clear();
        ctx.run_ui(
            RawInput {
                events: vec![Event::PointerMoved(at)],
                ..Default::default()
            },
            |ui| {
                let info = render(ui).1.unwrap();
                assert_eq!(info.title, "Depth");
                assert_eq!(info.body, "Balance");
                assert_eq!(info.tip.as_deref(), Some("Night"));
            },
        )
        .textures_delta
        .clear();
    }

    #[test]
    fn control_and_command_enter_send_from_the_focused_agent_prompt() {
        use std::sync::mpsc;
        let ctx = Context::default();
        let icon = ctx.load_texture(
            "agent test",
            egui::ColorImage::filled([1, 1], egui::Color32::WHITE),
            egui::TextureOptions::NEAREST,
        );
        let mut studio = Studio::with_workers(
            icon,
            mpsc::channel().0,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().1,
        );
        studio.prefs.provider.clear();
        studio.agent_open = true;
        for (mode, modifiers) in [
            (MainMode::Studio, Modifiers::CTRL),
            (MainMode::Kweek, Modifiers::COMMAND),
        ] {
            studio.main_mode = mode;
            studio.agent_focus = true;
            studio.prompt = "Hoe klinkt deze lijn?".into();
            studio.obsidian.agent_reply = None;
            ctx.run_ui(RawInput::default(), |_| studio.agent_window(&ctx))
                .textures_delta
                .clear();
            ctx.run_ui(
                RawInput {
                    events: vec![Event::Key {
                        key: Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    }],
                    ..RawInput::default()
                },
                |_| studio.agent_window(&ctx),
            )
            .textures_delta
            .clear();
            assert!(studio.prompt.is_empty());
            assert!(studio.obsidian.agent_reply.is_some());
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
