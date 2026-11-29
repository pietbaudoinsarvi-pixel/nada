use super::*;
use crate::test_ui::{TestUi, text_rect};
use egui::{Event as UiEvent, FullOutput, Pos2};
use std::fs;

fn tap(key: Key, modifiers: Modifiers) -> Vec<UiEvent> {
    [true, false]
        .into_iter()
        .map(|pressed| UiEvent::Key {
            key,
            physical_key: None,
            modifiers,
            pressed,
            repeat: false,
        })
        .collect()
}

fn click_text(ui: &mut TestUi, label: &str) -> FullOutput {
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, label).center())
}

fn type_in(ui: &mut TestUi, id: &str, text: &str) {
    ui.draw(vec![]);
    let field = ui.ctx.read_response(Id::unique(id)).unwrap();
    ui.click(field.rect.center());
    ui.draw(vec![UiEvent::Text(text.to_owned())]);
}

fn finish((mut request, reply): MockTurn, answer: &str) {
    request
        .conversation
        .record_local_reply(&request.prompt, answer);
    reply
        .send(cloud::Reply::Done(Ok(cloud::Completed::new(
            request.conversation,
            nada_agent::Outcome {
                answer: answer.into(),
                committed: false,
                usage: Default::default(),
                pending: None,
                studio_actions: Vec::new(),
            },
        ))))
        .unwrap();
}

struct TempProject(PathBuf);

impl TempProject {
    fn new() -> Self {
        Self(
            nada_core::export::create_exclusive_staging_dir(
                &std::env::temp_dir(),
                "nada-agent-ui-test",
            )
            .unwrap(),
        )
    }

    fn write_doc(&self, project: Project) -> Arc<Document> {
        let text = project.to_text().unwrap();
        nada_core::new_project_from_text(&self.0, &text).unwrap();
        let session = nada_core::Session::for_studio(&self.0, &text).unwrap();
        Arc::new(Document::new(self.0.clone(), text, &session))
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn drawer_is_open_by_default_and_ctrl_l_focuses_and_toggles_in_every_mode() {
    for (mode, project, stillness) in [
        (MainMode::Studio, false, false),
        (MainMode::Guide, true, false),
        (MainMode::Kweek, true, false),
        (MainMode::Studio, true, false),
        (MainMode::Studio, true, true),
    ] {
        let mut ui = TestUi::new();
        if project {
            ui.open_empty_project();
        }
        ui.studio.main_mode = mode;
        ui.studio.stillness = stillness;
        ui.draw(vec![]);
        assert!(ui.studio.agent_nada.open);
        assert!(ui.ctx.read_response(Id::unique(INPUT_ID)).is_some());
        let ctrl_l = || tap(Key::L, Modifiers::CTRL | Modifiers::COMMAND);
        for (open, focused) in [(false, false), (true, true), (false, false)] {
            ui.draw(ctrl_l());
            assert_eq!(ui.studio.agent_nada.open, open);
            assert_eq!(
                ui.ctx.memory(|m| m.has_focus(Id::unique(INPUT_ID))),
                focused
            );
            assert_eq!(ui.studio.stillness, stillness);
        }
    }
}

#[test]
fn a_start_turn_thinks_live_survives_new_story_and_reappears_on_reopen() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let requests = mock_worker(&mut ui.studio);
    let answer = r#"Laat de toon uitklinken. <nada-optie label="Meer ruimte">Voeg meer ruimte toe</nada-optie>"#;
    click_text(&mut ui, "Hout en snaren, dichtbij");
    click_text(&mut ui, "Een pols die vrij ademt");
    click_text(&mut ui, "Hoop die langzaam stijgt");
    let id = ui.studio.agent_nada.conversation.session_id();
    let prompt = "Hoe geef ik de toon ruimte?";
    type_in(&mut ui, INPUT_ID, prompt);
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert!(ui.studio.agent_nada.busy());
    assert!(ui.studio.agent_nada.messages[0].answer.is_empty());
    text_rect(&ui.draw(vec![]), "Stop");
    let request = requests.try_recv().unwrap();
    assert!(matches!(request.0.project, AskProject::Sketch(_)));
    assert_eq!(request.0.direction.studio.surface.as_deref(), Some("Start"));
    assert_eq!(request.0.prompt, prompt);
    request
        .1
        .send(cloud::Reply::Stream(nada_agent::Update::Thinking(
            "Ik luister naar de inzet.".into(),
        )))
        .unwrap();
    request
        .1
        .send(cloud::Reply::Stream(
            nada_agent::Event::Text("Laat de toon".into()).into(),
        ))
        .unwrap();
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Ik luister naar de inzet.");
    text_rect(&frame, "Laat de toon");
    assert!(
        ui.studio
            .agent_nada
            .phase_label()
            .unwrap()
            .starts_with("Agent Nada denkt na")
    );

    click_text(&mut ui, "Naar Studio →");
    let (project, mode) = ui
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::NewStory(project, mode, _) => Some((project, mode)),
            _ => None,
        })
        .expect("the finished Start picker opens a new project");
    let doc = temp.write_doc(*project);
    ui.replies
        .send(Event::Loaded(doc.clone(), true, mode))
        .unwrap();
    ui.draw(vec![]);
    assert!(ui.studio.agent_nada.busy());
    assert_eq!(ui.studio.agent_nada.conversation.session_id(), id);
    assert!(temp.0.join("chat.json").is_file());
    assert!(ui.studio.agent_nada.phase_label().unwrap().contains('s'));

    finish(request, answer);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Laat de toon uitklinken.");
    text_rect(&frame, "Meer ruimte");
    assert_eq!(
        ui.studio.agent_nada.messages[0].thinking,
        "Ik luister naar de inzet."
    );
    assert_eq!(
        Conversation::load(&temp.0).unwrap().visible_turns(),
        vec![(prompt.into(), answer.into())]
    );
    assert!(ui.studio.editor == Editor::Devices);

    ui.replies
        .send(Event::Loaded(doc, true, LaunchMode::Normal))
        .unwrap();
    let frame = ui.draw(vec![]);
    assert_ne!(ui.studio.agent_nada.conversation.session_id(), id);
    assert_eq!(ui.studio.agent_nada.messages.len(), 1);
    assert_eq!(ui.studio.agent_nada.messages[0].prompt, prompt);
    text_rect(&frame, "Laat de toon uitklinken.");
    text_rect(&frame, "Meer ruimte");
}

#[test]
fn start_question_keeps_the_picker_on_its_step_and_offers_settings_on_error() {
    let mut ui = TestUi::new();
    let requests = mock_worker(&mut ui.studio);
    ui.studio.agent_nada.open = false;
    type_in(&mut ui, "obsidian_answer", "wat betekent dit?");
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert!(ui.studio.agent_nada.open);
    assert_eq!(ui.studio.agent_nada.messages[0].prompt, "wat betekent dit?");
    let (_, reply) = requests.try_recv().unwrap();
    reply
        .send(cloud::Reply::Done(Err(
            "Claude rejected the API key.".into()
        )))
        .unwrap();
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Hout en snaren, dichtbij");
    assert!(ui.studio.agent_nada.messages[0].answer.is_empty());
    text_rect(
        &frame,
        "De aanbieder weigert de API-sleutel van Agent Nada.",
    );
    click_text(&mut ui, "Instellingen openen");
    assert!(ui.studio.settings);
    assert!(looks_like_agent_intent("Voeg Reverb toe"));
    assert!(looks_like_agent_intent("How do I hear the difference"));
    assert!(!looks_like_agent_intent("Een open klank met veel lucht"));
    assert!(!looks_like_agent_intent("Bamboe in mist"));
}

#[test]
fn option_sends_its_prompt_and_action_controls_the_project_without_switching_editor() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    ui.studio.editor = Editor::Notes;
    let requests = mock_worker(&mut ui.studio);
    let answer = r#"Luister naar de inzet.
<nada-optie label="Nog een versie">Maak een stillere versie</nada-optie>
<nada-actie label="Speel mijn stuk">{"transport":"play","show_visuals":true}</nada-actie>"#;
    type_in(&mut ui, INPUT_ID, "Maak een ritme");
    ui.draw(tap(Key::Enter, Modifiers::SHIFT));
    assert!(!ui.studio.agent_nada.busy());
    assert!(ui.studio.agent_nada.input.contains('\n'));
    ui.draw(vec![UiEvent::Text("met een rust".into())]);
    ui.draw(tap(Key::Enter, Modifiers::CTRL | Modifiers::COMMAND));
    assert!(ui.studio.agent_nada.busy());
    let request = requests.try_recv().unwrap();
    assert_eq!(request.0.prompt, "Maak een ritme\nmet een rust");
    assert!(matches!(request.0.project, AskProject::Open(_)));
    finish(request, answer);
    ui.draw(vec![]);
    assert!(ui.studio.editor == Editor::Notes);

    click_text(&mut ui, "Speel mijn stuk");
    assert!(ui.studio.running);
    assert!(ui.studio.visuals.open);
    assert!(ui.studio.editor == Editor::Notes);
    click_text(&mut ui, "Nog een versie");
    assert_eq!(
        ui.studio.agent_nada.messages.last().unwrap().prompt,
        "Maak een stillere versie"
    );
    let request = requests.try_recv().unwrap();
    assert_eq!(request.0.prompt, "Maak een stillere versie");
    assert_eq!(request.0.conversation.visible_turns().len(), 1);
    finish(request, "Laat de eerste tel stil.");
    ui.draw(vec![]);
}

#[test]
fn guide_quick_input_opens_local_tools_and_sends_questions_unchanged() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    ui.studio.main_mode = MainMode::Guide;
    let requests = mock_worker(&mut ui.studio);
    type_in(&mut ui, "guide_quick_input", "Open Delay");
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert!(!ui.studio.agent_nada.busy());
    assert!(
        ui.studio
            .guide_current_step_label()
            .unwrap()
            .contains("Delay")
    );

    let question = "Wat doet Delay?";
    type_in(&mut ui, "guide_quick_input", question);
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert_eq!(
        ui.studio.agent_nada.messages.last().unwrap().prompt,
        question
    );
    let request = requests.try_recv().unwrap();
    assert_eq!(request.0.prompt, question);
    assert_eq!(request.0.direction.studio.surface.as_deref(), Some("Guide"));
    assert!(request.0.direction.studio.mentor_level.is_some());
    assert!(
        request
            .0
            .direction
            .studio
            .guide_step
            .as_deref()
            .unwrap()
            .contains("Delay")
    );
    finish(request, "Draai Feedback naar links.");
    text_rect(&ui.draw(vec![]), "Draai Feedback naar links.");
}

#[test]
fn opening_another_project_cancels_the_previous_job_and_shows_only_its_chat() {
    let mut ui = TestUi::new();
    let old = TempProject::new();
    let new = TempProject::new();
    ui.studio.doc = Some(old.write_doc(Project::default()));
    let requests = mock_worker(&mut ui.studio);
    let old_session = ui.studio.agent_nada.conversation.session_id();
    assert!(
        ui.studio
            .ask_agent_nada(&ui.ctx, "Wat hoor ik hier?".into())
    );
    let (request, reply) = requests.try_recv().unwrap();

    let next = new.write_doc(Project::default());
    let mut conversation = Conversation::default();
    conversation.record_local_reply("Wat hoor ik daar?", "Een droge slag.");
    conversation.save(&next.dir).unwrap();
    ui.replies
        .send(Event::Loaded(next, true, LaunchMode::Normal))
        .unwrap();
    let frame = ui.draw(vec![]);
    assert!(request.cancel.load(Ordering::Acquire));
    assert!(!ui.studio.agent_nada.busy());
    assert_ne!(ui.studio.agent_nada.conversation.session_id(), old_session);
    assert_eq!(ui.studio.agent_nada.messages.len(), 1);
    assert_eq!(ui.studio.agent_nada.messages[0].prompt, "Wat hoor ik daar?");
    text_rect(&frame, "Een droge slag.");
    assert!(
        reply
            .send(cloud::Reply::Done(Err("stale turn".into())))
            .is_err()
    );
    assert!(!old.0.join("chat.json").is_file());
}

#[test]
fn busy_pulse_moves_with_wall_clock_at_rest() {
    let mut ui = TestUi::new();
    let sample = |ui: &mut TestUi, time| {
        let mut pulse = 0.;
        let mut output = ui.ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1080., 620.))),
                ..Default::default()
            },
            |root| pulse = agent_pulse(root.ctx()),
        );
        output.textures_delta.clear();
        pulse
    };
    assert_ne!(sample(&mut ui, 1.), sample(&mut ui, 1.2));
    assert_eq!(ui.studio.position.field.phase_x, 0.);
}
