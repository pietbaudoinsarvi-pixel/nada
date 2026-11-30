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
fn start_keeps_one_composer_when_ctrl_l_moves_it_between_surfaces() {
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
        ui.size = vec2(1280., 760.);
        ui.studio.main_mode = mode;
        ui.studio.stillness = stillness;
        ui.draw(vec![]);
        assert!(!ui.studio.agent_nada.open);
        assert_eq!(
            ui.ctx.read_response(Id::unique(INPUT_ID)).is_some(),
            !project
        );
        let ctrl_l = || tap(Key::L, Modifiers::CTRL | Modifiers::COMMAND);
        for (open, focused) in [(true, true), (false, false), (true, true)] {
            ui.draw(ctrl_l());
            assert_eq!(ui.studio.agent_nada.open, open);
            if !project {
                ui.draw(vec![]);
                let composer = ui.ctx.read_response(Id::unique(INPUT_ID)).unwrap();
                assert_eq!(composer.rect.center().x > ui.size.x * 0.7, open);
            }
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
    ui.studio.agent_nada.open = true;
    let temp = TempProject::new();
    let requests = mock_worker(&mut ui.studio);
    let answer = r#"Laat de toon uitklinken. <nada-optie label="Meer ruimte">Voeg meer ruimte toe</nada-optie>"#;
    click_text(&mut ui, "2. Eerste klank");
    ui.size.y = 1000.;
    click_text(&mut ui, "Hout en snaren dichtbij");
    click_text(&mut ui, "3. Werkplek");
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
    assert!(request.0.direction.studio.unsaved_sketch);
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

    click_text(&mut ui, "Studio");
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
fn start_draft_opens_as_a_new_guide_piece_from_its_chat_turn() {
    let mut ui = TestUi::new();
    ui.studio.agent_nada.open = true;
    let requests = mock_worker(&mut ui.studio);
    click_text(&mut ui, "Geef een startidee");
    let (mut request, reply) = requests.try_recv().unwrap();
    let AskProject::Sketch(sketch) = request.project else {
        panic!("expected a Start sketch");
    };
    let original_text = sketch.to_text().unwrap();
    let mut project = *sketch;
    project.tempo_bpm = 107.;
    let proposed_text = project.to_text().unwrap();
    let answer = "Probeer deze schets.";
    let scratch = TempProject::new();
    let scratch_dir = scratch.0.clone();
    drop(scratch);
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
                pending: Some(Box::new(PendingChange {
                    dir: scratch_dir,
                    diff: nada_agent::ProjectDiff::between(&original_text, &proposed_text),
                    original_text,
                    proposed_text,
                    generated_files: Vec::new(),
                    wrote_full_project: false,
                })),
                studio_actions: Vec::new(),
            },
        ))))
        .unwrap();
    let button = "Open dit voorstel als nieuw stuk →";
    let frame = ui.draw(vec![]);
    assert!(text_rect(&frame, button).top() > text_rect(&frame, answer).bottom());
    assert!(ui.studio.pending_change.is_none());
    assert!(ui.studio.doc.is_none());
    assert!(ui.commands.try_recv().is_err());

    click_text(&mut ui, button);
    click_text(&mut ui, button);
    let Command::NewStory(draft, LaunchMode::StoryGuide, None) = ui.commands.try_recv().unwrap()
    else {
        panic!("expected one new Guide piece");
    };
    assert_eq!(*draft, project);
    assert!(ui.commands.try_recv().is_err());
    let temp = TempProject::new();
    let doc = temp.write_doc(*draft);
    ui.replies
        .send(Event::Loaded(doc.clone(), true, LaunchMode::StoryGuide))
        .unwrap();
    ui.draw(vec![]);
    assert_eq!(ui.studio.main_mode, MainMode::Guide);
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, project);
    assert_eq!(
        Conversation::load(&doc.dir).unwrap().visible_turns().len(),
        1
    );
}

#[test]
fn creating_a_kweek_piece_saves_start_chat_and_keeps_its_in_flight_turn() {
    let mut ui = TestUi::new();
    let requests = mock_worker(&mut ui.studio);
    let initial = "Welke richting kan ik kiezen?";
    ui.studio.ask_agent_nada(&ui.ctx, initial.into());
    finish(requests.try_recv().unwrap(), "Kruis twee lijnen.");
    ui.draw(vec![]);
    let id = ui.studio.agent_nada.conversation.session_id();
    let next = "Hoe geef ik het ritme lucht?";
    ui.studio.ask_agent_nada(&ui.ctx, next.into());
    let request = requests.try_recv().unwrap();

    ui.studio.switch_main_mode(MainMode::Kweek);
    let temp = TempProject::new();
    let project = Project::default();
    crate::kweek::open_kweek_project(&project, &temp.0).unwrap();
    let text = project.to_text().unwrap();
    let session = nada_core::Session::for_studio(&temp.0, &text).unwrap();
    let doc = Arc::new(Document::new(temp.0.clone(), text, &session));
    ui.replies
        .send(Event::Loaded(doc, true, LaunchMode::Kweek))
        .unwrap();
    ui.draw(vec![]);
    assert_eq!(ui.studio.agent_nada.conversation.session_id(), id);
    assert_eq!(ui.studio.agent_nada.messages.len(), 2);
    assert_eq!(ui.studio.agent_nada.messages[0].prompt, initial);
    assert_eq!(ui.studio.agent_nada.messages[1].prompt, next);
    assert!(ui.studio.agent_nada.busy());
    assert_eq!(
        Conversation::load(&temp.0).unwrap().visible_turns(),
        [(initial.into(), "Kruis twee lijnen.".into())]
    );

    finish(request, "Laat af en toe een tel leeg.");
    ui.draw(vec![]);
    assert_eq!(
        Conversation::load(&temp.0).unwrap().visible_turns(),
        [
            (initial.into(), "Kruis twee lijnen.".into()),
            (next.into(), "Laat af en toe een tel leeg.".into()),
        ]
    );
}

#[test]
fn start_starter_asks_for_a_plain_dutch_line_about_each_workspace() {
    let mut ui = TestUi::new();
    ui.studio.agent_nada.open = true;
    let requests = mock_worker(&mut ui.studio);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Help mij beginnen");
    text_rect(&frame, "Geef een startidee");
    assert!(crate::test_ui::text_rects(&frame, "Naar Kweek").is_empty());
    ui.click(text_rect(&frame, "Wat doet elk scherm?").center());
    let (request, _) = requests.try_recv().unwrap();
    assert_eq!(
        request.prompt,
        "Leg in drie korte regels in gewoon Nederlands uit wat ik kan doen in Guide, Kweek en Studio. Geef elk scherm één regel."
    );
    assert_eq!(request.direction.studio.surface.as_deref(), Some("Start"));
    assert_eq!(ui.studio.main_mode, MainMode::Studio);
    assert!(ui.studio.doc.is_none());
}

#[test]
fn starter_chips_follow_the_surface_and_navigation_stays_local() {
    let mut ui = TestUi::new();
    ui.studio.agent_nada.open = true;
    let requests = mock_worker(&mut ui.studio);
    click_text(&mut ui, "3. Werkplek");
    click_text(&mut ui, "Kweek");
    assert_eq!(ui.studio.main_mode, MainMode::Kweek);
    assert!(requests.try_recv().is_err());
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Hoe kruis ik twee lijnen?");
    text_rect(&frame, "Geef een ritme-idee");
    click_text(&mut ui, "Naar Start");
    assert_eq!(ui.studio.main_mode, MainMode::Studio);
    assert!(ui.studio.doc.is_none());
    assert!(requests.try_recv().is_err());

    ui.open_empty_project();
    for mode in [MainMode::Kweek, MainMode::Studio, MainMode::Guide] {
        ui.studio.switch_main_mode(mode);
        let frame = ui.draw(vec![]);
        if mode == MainMode::Kweek {
            text_rect(&frame, "Hoe kruis ik twee lijnen?");
            text_rect(&frame, "Geef een ritme-idee");
        } else {
            text_rect(&frame, "Drie richtingen");
            text_rect(&frame, "Breek herhaling open");
        }
        click_text(&mut ui, "Open Zielen");
        if mode == MainMode::Guide {
            assert!(matches!(
                ui.studio.guide.detour,
                Some((_, _, guide::FocusKind::SongKits))
            ));
        } else {
            assert!(ui.studio.songkits_open);
            ui.studio.songkits_open = false;
        }
        assert!(requests.try_recv().is_err());
    }
}

#[test]
fn story_button_sends_musical_words_to_one_agent_and_keeps_the_story() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.studio.agent_nada.open = false;
    let requests = mock_worker(&mut ui.studio);
    let story = "Piano, warmer en sneller";
    type_in(&mut ui, INPUT_ID, story);
    click_text(&mut ui, "Stuur");
    assert!(!ui.studio.agent_nada.open);
    assert_eq!(ui.studio.obsidian.story, story);
    let request = requests.try_recv().unwrap();
    assert_eq!(request.0.prompt, story);
    let AskProject::Sketch(ref sketch) = request.0.project else {
        panic!("Start sends the sketch")
    };
    assert_eq!(sketch.story.as_deref(), Some(story));
    finish(request, "Begin bij de aanslag.");
    ui.draw(vec![]);
    assert!(
        ui.ctx
            .memory(|memory| memory.has_focus(Id::unique(INPUT_ID)))
    );
    click_text(&mut ui, "2. Eerste klank");
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Bouw je eerste klank");
    assert!(
        ui.ctx
            .read_response(Id::unique("obsidian_answer"))
            .is_none()
    );
}

#[test]
fn ctrl_enter_sends_the_story_without_adding_a_newline() {
    let mut ui = TestUi::new();
    let requests = mock_worker(&mut ui.studio);
    type_in(&mut ui, INPUT_ID, "Een nachtelijke bas");
    ui.draw(tap(Key::Enter, Modifiers::CTRL));
    let (request, _) = requests.try_recv().unwrap();
    assert_eq!(request.prompt, "Een nachtelijke bas");
    assert_eq!(ui.studio.obsidian.story, request.prompt);
}

#[test]
fn opening_recording_and_keeping_a_proposal_use_dutch_status_messages() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.replies
        .send(Event::Loaded(doc.clone(), true, LaunchMode::Normal))
        .unwrap();
    ui.studio.poll(&ui.ctx);
    assert_eq!(ui.studio.status, format!("{} geopend", title(&doc)));

    ui.audio_events.send(AudioEvent::Capturing).unwrap();
    ui.studio.poll(&ui.ctx);
    assert_eq!(ui.studio.status, "Opnemen…");

    let project = Project {
        tempo_bpm: 91.,
        ..doc.project.clone()
    };
    let proposed_text = project.to_text().unwrap();
    ui.studio.pending_change = Some(Box::new(PendingChange {
        dir: doc.dir.clone(),
        original_text: doc.text.clone(),
        diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
        proposed_text,
        generated_files: vec![],
        wrote_full_project: false,
    }));
    assert!(ui.studio.keep_change(false).is_some());
    assert_eq!(
        ui.studio.status,
        "Voorstel van Agent Nada bewaard (één stap voor Ongedaan maken)"
    );
}

#[test]
fn start_question_keeps_the_picker_on_its_step_and_offers_settings_on_error() {
    let mut ui = TestUi::new();
    let requests = mock_worker(&mut ui.studio);
    ui.studio.agent_nada.open = false;
    click_text(&mut ui, "2. Eerste klank");
    click_text(&mut ui, "Vraag akkoorden of tips aan Agent Nada →");
    type_in(&mut ui, INPUT_ID, "wat betekent dit?");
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
    text_rect(&frame, "Bouw je eerste klank");
    assert!(ui.studio.agent_nada.messages[0].answer.is_empty());
    text_rect(
        &frame,
        "De aanbieder weigert de API-sleutel van Agent Nada.",
    );
    click_text(&mut ui, "Instellingen openen");
    assert!(ui.studio.settings);
}

#[test]
fn option_sends_its_prompt_and_action_controls_the_project_without_switching_editor() {
    let mut ui = TestUi::new();
    ui.studio.agent_nada.open = true;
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
fn guide_detours_are_clickable_and_questions_use_the_shared_agent() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    ui.studio.main_mode = MainMode::Guide;
    ui.studio.agent_nada.open = false;
    let requests = mock_worker(&mut ui.studio);
    click_text(&mut ui, "Field");
    ui.draw(vec![]);
    assert_eq!(
        ui.studio.guide_current_step_label().as_deref(),
        Some("Uitstapje · Field")
    );
    assert!(requests.try_recv().is_err());

    click_text(&mut ui, "Vraag Agent Nada →");
    ui.draw(vec![]);
    assert!(
        ui.ctx
            .memory(|memory| memory.has_focus(Id::unique(INPUT_ID)))
    );
    for id in ["guide_quick_input", "guide_spark_input", "obsidian_answer"] {
        assert!(ui.ctx.read_response(Id::unique(id)).is_none(), "{id}");
    }
    let question = "Wat doet Delay?";
    type_in(&mut ui, INPUT_ID, question);
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert_eq!(
        ui.studio.agent_nada.messages.last().unwrap().prompt,
        question
    );
    let request = requests.try_recv().unwrap();
    assert_eq!(request.0.prompt, question);
    assert_eq!(request.0.direction.studio.surface.as_deref(), Some("Guide"));
    assert!(request.0.direction.studio.mentor_level.is_some());
    assert_eq!(
        request.0.direction.studio.guide_step.as_deref(),
        Some("Uitstapje · Field")
    );
    finish(request, "Draai Feedback naar links.");
    text_rect(&ui.draw(vec![]), "Draai Feedback naar links.");
}

#[test]
fn studio_sound_description_uses_the_agent_composer_and_restores_the_chat_draft() {
    let mut ui = TestUi::new();
    ui.open_empty_project();
    ui.studio.main_mode = MainMode::Studio;
    ui.studio.sounds_open = true;
    ui.studio.agent_nada.input = "Mijn onafgemaakte vraag".into();
    ui.studio.edit_sound_prompt();
    type_in(&mut ui, INPUT_ID, "Drie zachte slagen op glas");
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert_eq!(ui.studio.sound.prompt, "Drie zachte slagen op glas");
    assert_eq!(ui.studio.agent_nada.input, "Mijn onafgemaakte vraag");
    assert!(ui.ctx.read_response(Id::unique("sound_prompt")).is_none());
    assert!(ui.studio.agent_nada.messages.is_empty());
}

#[test]
fn opening_another_project_cancels_the_previous_job_and_shows_only_its_chat() {
    let mut ui = TestUi::new();
    ui.studio.agent_nada.open = true;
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

#[test]
fn start_auditions_the_agreement_and_opens_the_requested_plan_step() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let requests = mock_worker(&mut ui.studio);
    type_in(&mut ui, INPUT_ID, "Ik wil Hurricane zingen in D klein.");
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    finish(
        requests.try_recv().unwrap(),
        r#"Je wilt Hurricane in je eigen stemligging zingen.
<nada-actie label="Hoor D klein">{"klank":{"soul":"cannons-hurricane","key":"D minor","tempo_bpm":104,"antwoord":"Laat D klein op 104 staan."}}</nada-actie>"#,
    );
    click_text(&mut ui, "Hoor D klein");
    let request = requests.try_recv().unwrap();
    assert_eq!(request.0.prompt, "Laat D klein op 104 staan.");
    let AskProject::Sketch(project) = &request.0.project else {
        panic!("expected a Start sketch")
    };
    assert_eq!(project.key, "D minor");
    assert_eq!(project.tempo_bpm, 104.);
    assert!(ui.studio.audition.is(&AuditionOwner::StartSketch));
    finish(
        request,
        r#"Je stem ligt goed in D klein.
<nada-actie label="Zet mijn plan klaar">{"plan":{
    "understood":"Je zingt Hurricane in D klein op 104 BPM.",
    "summary":"Nachtelijke cover","key":"D minor","tempo_bpm":104,
    "steps":[
        {"id":"stem","title":"Stemligging","task":"Zing de hoogste zin twee halve tonen lager.","workform":"chords","choice":"D klein"},
        {"id":"klank","title":"Nachtklank","task":"Laat een droge snaar tussen de basnoten antwoorden.","workform":"sound"},
        {"id":"mix","title":"Eindmix","task":"Vergelijk de aanslag op gelijk volume.","workform":"master"}
    ]
}}</nada-actie>"#,
    );
    click_text(&mut ui, "Zet mijn plan klaar");
    let frame = ui.draw(vec![]);
    text_rect(
        &frame,
        "Begrepen · Je zingt Hurricane in D klein op 104 BPM.",
    );
    assert!(!ui.studio.agent_nada.open);
    assert_eq!(
        ui.studio
            .obsidian
            .plan
            .as_ref()
            .unwrap()
            .active_step()
            .unwrap()
            .id,
        "klank"
    );

    click_text(&mut ui, "Eindmix");
    let (draft, mode) = ui
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::NewStory(project, mode, None) => Some((project, mode)),
            _ => None,
        })
        .unwrap();
    assert_eq!(mode, LaunchMode::StoryGuide);
    assert_eq!(draft.plan, ui.studio.obsidian.plan);
    let temp = TempProject::new();
    ui.replies
        .send(Event::Loaded(temp.write_doc(*draft), true, mode))
        .unwrap();
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Vergelijk de aanslag op gelijk volume.");
    assert_eq!(
        ui.studio.guide_current_step_label().as_deref(),
        Some("Eindmix")
    );
}

#[test]
fn spoken_ideas_reopen_with_the_chat_and_never_become_project_audio() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let frames: Arc<[nada_core::Frame]> = Arc::from([[0.15, -0.2]; 480]);
    ui.studio.add_spoken_agent_idea(frames.clone());
    ui.studio.load_agent_chat(&doc.dir);
    ui.studio.agent_nada.open = true;
    assert_eq!(
        ui.studio.agent_nada.messages[0]
            .voice
            .as_ref()
            .unwrap()
            .frames
            .as_ref(),
        frames.as_ref()
    );
    click_text(&mut ui, "Hoor je idee");
    assert!(
        ui.audio.try_iter().any(
            |command| matches!(command, AudioCommand::Audition(Some(audio)) if audio == frames)
        )
    );
    assert_eq!(
        Project::parse(&fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap())
            .unwrap(),
        doc.project
    );
    assert!(ui.commands.try_recv().is_err());
}

#[test]
fn a_plan_only_turn_installs_one_revision_while_stilte_keeps_the_audition() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let action = nada_agent::StudioAction::parse_json(r#"{"plan": {
        "understood":"Je zoekt ruimte vóór de laatste inzet.",
        "summary":"Een maat rust",
        "steps":[{"id":"ruimte","title":"Breek de puls","task":"Laat de bas één maat zwijgen.","workform":"arrangement"}]
    }}"#).unwrap();
    let mut proposed = doc.project.clone();
    install_guide_plan(&mut proposed, action.plan.as_ref().unwrap());
    let change = |proposed: &Project| {
        let proposed_text = proposed.to_text().unwrap();
        Box::new(PendingChange {
            dir: doc.dir.clone(),
            original_text: doc.text.clone(),
            diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
            proposed_text,
            generated_files: vec![],
            wrote_full_project: false,
        })
    };
    ui.studio.finish_agent_outcome(
        &ui.ctx,
        nada_agent::Outcome {
            answer: "Laat de bas ademen.".into(),
            committed: false,
            usage: Default::default(),
            pending: Some(change(&proposed)),
            studio_actions: vec![action],
        },
    );
    assert!(ui.studio.pending_change.is_none());
    assert!(
        matches!(ui.commands.try_recv(), Ok(Command::Edit(_, project)) if *project == proposed)
    );
    assert!(ui.commands.try_recv().is_err());
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, proposed);

    proposed.tempo_bpm = 104.;
    ui.studio.pending_change = Some(change(&proposed));
    ui.studio.hear_change(true);
    ui.studio.play(true);
    ui.studio.panic_silence();
    assert!(!ui.studio.running);
    assert!(ui.studio.hear_after);
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        proposed.to_text().unwrap()
    );
    assert!(
        ui.audio
            .try_iter()
            .any(|command| matches!(command, AudioCommand::Panic))
    );
}
