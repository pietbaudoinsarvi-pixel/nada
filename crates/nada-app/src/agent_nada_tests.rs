use super::*;
use crate::test_ui::{TestUi, text_rect, text_rects};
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

#[test]
fn atlas_preserves_question_mark_typing_in_agent_nada() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    type_in(&mut ui, INPUT_ID, "Hoe klinkt dit");
    assert!(ui.ctx.text_edit_focused());

    let mut events = tap(Key::Questionmark, Modifiers::SHIFT);
    events.push(UiEvent::Text("?".into()));
    let frame = ui.draw(events);
    assert_eq!(ui.studio.agent_nada.input, "Hoe klinkt dit?");
    assert!(text_rects(&frame, "Sneltoetsen").is_empty());

    ui.draw(tap(Key::F1, Modifiers::NONE));
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "Sneltoetsen").is_empty());
    assert!(ui.ctx.text_edit_focused());
    ui.draw(vec![UiEvent::Text(" En wat hoor ik?".into())]);
    assert_eq!(
        ui.studio.agent_nada.input,
        "Hoe klinkt dit? En wat hoor ik?"
    );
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

fn wait_for_mix_analysis(ui: &mut TestUi) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while ui.studio.master_job.is_some() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        ui.draw(vec![]);
    }
    assert!(ui.studio.master_job.is_none(), "mix analysis timed out");
}

fn klankbalans_test_piece() -> Project {
    let mut project = Project {
        key: "D minor".into(),
        ..Project::default()
    };
    for (name, kind, gain_db, notes) in [
        (
            "bamboefluit",
            "bansuri",
            -11.,
            "0 D4 1.8 0.72\n2 F4 1.8 0.74",
        ),
        ("koor", "synth", 10., "0 D3 3.8 0.88\n0 A3 3.8 0.84"),
        ("orgel", "synth", 10., "0 D3 3.8 0.85\n0 F3 3.8 0.82"),
        ("warme_bas", "synth", 10., "0 D2 3.8 0.90"),
    ] {
        project.order.push(name.into());
        project.tracks.insert(
            name.into(),
            nada_core::project::Track {
                instrument: Some(model::device(kind, &Default::default())),
                clips: vec![Clip::Notes(NoteClip {
                    length_beats: 4.,
                    notes: notes.into(),
                    ..NoteClip::default()
                })],
                gain_db,
                ..Default::default()
            },
        );
    }
    project
}

#[test]
fn bandstand_klankbalans_auditions_and_keeps_one_valid_revision() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let doc = temp.write_doc(klankbalans_test_piece());
    let path = doc.dir.join(nada_core::PROJECT_FILE);
    ui.studio.doc = Some(doc.clone());
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.open_guide_module(nada_agent::GuideModule {
        workform: nada_core::PlanWorkform::Arrangement,
        role: None,
        offer: None,
    });

    click_text(&mut ui, "Klankbalans");
    wait_for_mix_analysis(&mut ui);
    let pending = ui
        .studio
        .pending_change
        .as_ref()
        .expect("Klankbalans in PROEF");
    let proposed = pending.proposed_text.clone();
    assert_eq!(pending.original_text, doc.text);
    assert!(
        pending
            .diff
            .summary_lines
            .contains(&"Klankbalans op koor".into())
    );
    let after = Project::parse(&proposed).unwrap();
    assert!(
        after.tracks["koor"]
            .fx
            .iter()
            .any(|fx| fx.name.as_deref() == Some("mix_breath_eq"))
    );
    assert!(after.tracks["koor"].pan < 0. && after.tracks["orgel"].pan > 0.);
    assert_eq!(
        after.tracks["warme_bas"].gain_db,
        doc.project.tracks["warme_bas"].gain_db
    );
    assert!(
        after.tracks["warme_bas"]
            .fx
            .iter()
            .any(|fx| fx.name.as_deref() == Some("mix_breath_trim"))
    );
    let peak = |project: &Project| {
        let mut engine = nada_core::Engine::prepare(project, &doc.dir, None).unwrap();
        let end = engine.duration().min(nada_core::SAMPLE_RATE as u64 * 8);
        nada_core::measure::Measurements::analyze_range(&mut engine, 0, end).true_peak_db
    };
    assert!(peak(&doc.project) > -2. && peak(&after) <= -2.);
    assert_eq!(fs::read_to_string(&path).unwrap(), doc.text);
    assert!(!ui.studio.can_keep_proef());
    assert!(ui.commands.try_iter().any(
        |command| matches!(command, Command::ListenChange(Some(text), 0., _, None, _) if text == proposed)
    ));

    let frame = ui.draw(vec![]);
    text_rect(&frame, "Luister eerst naar je huidige stuk");
    click_text(&mut ui, "Mijn stuk");
    assert!(!ui.studio.hear_after);
    ui.acknowledge_original();
    click_text(&mut ui, "Voorstel");
    assert!(ui.studio.hear_after);
    assert!(ui.commands.try_iter().any(
        |command| matches!(command, Command::ListenChange(Some(text), 0., _, None, _) if text == proposed)
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), doc.text);
    click_text(&mut ui, "Zet in mijn stuk");
    assert!(ui.studio.pending_change.is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), proposed);
    nada_core::undo(&doc.dir).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), doc.text);
}

#[test]
fn opbouw_vormgever_stages_a_piece_with_a_drempel_and_keeps_in_one_undo() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let doc = temp.write_doc(klankbalans_test_piece());
    let path = doc.dir.join(nada_core::PROJECT_FILE);
    ui.studio.doc = Some(doc.clone());
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.guide_focus_from_name("opbouw", &doc);

    click_text(&mut ui, "Band op het podium");
    assert!(ui.studio.pending_change.is_none());
    click_text(&mut ui, "Beluister deze vorm");
    let pending = ui
        .studio
        .pending_change
        .as_ref()
        .expect("Vormgever in PROEF");
    let proposed = pending.proposed_text.clone();
    assert_eq!(pending.original_text, doc.text);
    let arranged = Project::parse(&proposed).unwrap();
    let climax = &arranged.sections["hoogtepunt"];
    assert_eq!(arranged.sections.len(), 5);
    assert!(
        arranged
            .tide
            .iter()
            .any(|point| point.snap && point.beat == climax.start_beats)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), doc.text);
    assert!(!ui.studio.can_keep_proef());
    click_text(&mut ui, "Mijn stuk");
    ui.acknowledge_original();
    click_text(&mut ui, "Voorstel");
    click_text(&mut ui, "Zet in mijn stuk");
    assert_eq!(fs::read_to_string(&path).unwrap(), proposed);
    nada_core::undo(&doc.dir).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), doc.text);
}

#[test]
fn opbouw_klaar_om_te_delen_stages_balance_and_the_selected_master() {
    use nada_core::{arranger::finish_for_sharing, master::MasterStyle};

    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let mut sketch = klankbalans_test_piece();
    sketch.returns.insert("Ruimte".into(), Default::default());
    let doc = temp.write_doc(sketch);
    ui.studio.doc = Some(doc.clone());
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.guide_focus_from_name("opbouw", &doc);

    click_text(&mut ui, MasterStyle::Vinyl.label());
    click_text(&mut ui, "Beluister de eindmix");
    wait_for_mix_analysis(&mut ui);
    let pending = ui
        .studio
        .pending_change
        .as_ref()
        .expect("Klaar om te delen in PROEF");
    let after = Project::parse(&pending.proposed_text).unwrap();
    let mut expected = doc.project.clone();
    let report = finish_for_sharing(&mut expected, &doc.dir, MasterStyle::Vinyl).unwrap();
    assert_eq!(after, expected);
    assert!(after.tracks["koor"].pan < 0. && after.tracks["orgel"].pan > 0.);
    assert!(
        after
            .master
            .fx
            .iter()
            .any(|fx| fx.name.as_deref() == Some("ai_master_limiter"))
    );
    assert!(report.master.after.true_peak_db <= -1.1);
    assert_eq!(
        fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
    assert!(!ui.studio.can_keep_proef());
    text_rect(&ui.draw(vec![]), "PROEF");

    ui.studio.switch_main_mode(MainMode::Studio);
    ui.studio.view = View::Mixer;
    ui.studio
        .select(Channel::Track("bamboefluit".into()), Some(0));
    ui.studio.editor = Editor::Notes;
    ui.draw(vec![]);
    let mixer = ui.draw(vec![]);
    for label in ["−11.0 dB", "0.0 dB"] {
        assert!(
            mixer.shapes.iter().any(|entry| {
                matches!(&entry.shape, egui::Shape::Text(text)
                if text.galley.text() == label
                    && entry.clip_rect.shrink(4.).contains_rect(text.visual_bounding_rect()))
            }),
            "{label} must fit inside the mixer viewport with PROEF open"
        );
    }
}

#[test]
fn bandstand_and_studio_mixer_share_the_klankbalans_preview_with_agent_nada() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let doc = temp.write_doc(klankbalans_test_piece());
    ui.studio.doc = Some(doc.clone());
    ui.studio.switch_main_mode(MainMode::Studio);
    ui.studio.view = View::Mixer;
    click_text(&mut ui, "Klankbalans");
    wait_for_mix_analysis(&mut ui);
    let mix = ui
        .studio
        .pending_change
        .as_ref()
        .expect("Mixer PROEF")
        .proposed_text
        .clone();
    assert!(!ui.studio.can_keep_proef());
    text_rect(&ui.draw(vec![]), "PROEF");
    ui.studio.discard_change();

    let action = nada_agent::StudioAction::parse_json(r#"{"mix_breath":true}"#).unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    assert!(ui.studio.master_job.is_some());
    ui.studio.panic_silence();
    wait_for_mix_analysis(&mut ui);
    assert!(!ui.studio.running && !ui.studio.hear_after);
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        mix
    );
    assert!(!ui.studio.can_keep_proef());
    ui.studio.hear_change(false);
    ui.acknowledge_original();
    let weave = nada_agent::StudioAction::parse_json(r#"{"field_auto_weave":true}"#).unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[weave], None);
    assert!(!ui.studio.can_keep_proef());
    assert!(
        ui.studio
            .pending_change
            .as_ref()
            .unwrap()
            .proposed_text
            .contains("mix_breath_eq")
    );
    assert_eq!(
        fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
}

#[test]
fn only_one_agent_composer_follows_the_active_workspace() {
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
        assert!(!ui.studio.agent_drawer_visible());
        let guide = mode == MainMode::Guide;
        assert_eq!(ui.ctx.read_response(Id::unique(INPUT_ID)).is_some(), guide);
        for toggle in [true, false, true] {
            ui.draw(tap(Key::L, Modifiers::CTRL | Modifiers::COMMAND));
            let drawer = !guide && toggle;
            assert_eq!(ui.studio.agent_drawer_visible(), drawer);
            assert_eq!(
                ui.ctx.memory(|m| m.has_focus(Id::unique(INPUT_ID))),
                drawer || guide
            );
            assert_eq!(ui.studio.stillness, stillness);
        }
    }
}

#[test]
fn offline_stem_slot_lettergreep_edits_the_voice_track_in_both_lessons() {
    use nada_core::journey::{
        JourneyEdition, JourneyId, JourneyKey, JourneyLevel, build_journey_key,
        journey_example_voice, journey_voice_track,
    };
    for level in [JourneyLevel::Basis, JourneyLevel::Diepte] {
        let mut ui = TestUi::new();
        let temp = TempProject::new();
        let key = JourneyKey::new(JourneyId::Stem, level);
        let mut project = build_journey_key(key, JourneyEdition::Starter).unwrap();
        if level == JourneyLevel::Basis {
            project.order.push("voorbeeldstem".into());
            project
                .tracks
                .insert("voorbeeldstem".into(), journey_example_voice());
        }
        let voice = journey_voice_track(&project).unwrap().to_owned();
        let doc = temp.write_doc(project);
        ui.studio.doc = Some(doc.clone());
        ui.studio.journey_listening_proof(key, false);
        let draft = &ui
            .studio
            .pending_change
            .as_ref()
            .expect("een proef voor de slotlettergreep")
            .proposed_text;
        let revised = Project::parse(draft).unwrap();
        assert_ne!(revised.tracks[&voice], doc.project.tracks[&voice]);
        assert_eq!(
            revised.tracks["bamboefluit"],
            doc.project.tracks["bamboefluit"]
        );
    }
}

#[test]
fn guide_turn_streams_in_place_and_reappears_when_project_is_reopened() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let requests = mock_worker(&mut ui.studio);
    click_text(&mut ui, "Guide");
    let Command::NewStory(project, LaunchMode::StoryGuide, None) = ui.commands.try_recv().unwrap()
    else {
        panic!("expected blank Guide project");
    };
    let doc = temp.write_doc(*project);
    ui.replies
        .send(Event::Loaded(doc.clone(), true, LaunchMode::StoryGuide))
        .unwrap();
    ui.draw(vec![]);
    assert!(ui.ctx.memory(|m| m.has_focus(Id::unique(INPUT_ID))));
    let prompt = "Hoe geef ik de toon ruimte?";
    ui.draw(vec![UiEvent::Text(prompt.into())]);
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert!(ui.studio.agent_nada.busy());
    let request = requests.try_recv().unwrap();
    assert!(matches!(request.0.project, AskProject::Open(_)));
    assert_eq!(request.0.direction.studio.surface.as_deref(), Some("Guide"));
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
    text_rect(&frame, "Laat de toon");
    let phase = ui.studio.agent_nada.phase_label(true).unwrap();
    assert!(phase.starts_with("Agent Nada denkt na"));
    assert_eq!(text_rects(&frame, &phase).len(), 1);
    assert_eq!(text_rects(&frame, "Stop").len(), 1);
    assert!(text_rects(&frame, "Claude").is_empty());
    assert!(text_rects(&frame, "Agent Nada").is_empty());
    text_rect(&frame, "Stijl:");
    let answer = r#"Laat de toon uitklinken. <nada-optie label="Meer ruimte">Voeg meer ruimte toe</nada-optie>"#;
    finish(request, answer);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Laat de toon uitklinken.");
    text_rect(&frame, "Meer ruimte");
    assert_eq!(
        Conversation::load(&temp.0).unwrap().visible_turns(),
        [(prompt.into(), answer.into())]
    );
    click_text(&mut ui, "Start");
    assert!(ui.studio.on_start());
    assert!(ui.studio.agent_nada.messages.is_empty());
    ui.replies
        .send(Event::Loaded(doc, true, LaunchMode::Normal))
        .unwrap();
    ui.draw(vec![]);
    ui.studio.switch_main_mode(MainMode::Guide);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Laat de toon uitklinken.");
    text_rect(&frame, "Meer ruimte");
}

#[test]
fn kweek_draft_opens_as_a_new_guide_piece_from_its_chat_turn() {
    let mut ui = TestUi::new();
    ui.studio.main_mode = MainMode::Kweek;
    ui.studio.agent_nada.open = true;
    let requests = mock_worker(&mut ui.studio);
    click_text(&mut ui, "Geef een ritme-idee");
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
fn guide_starter_sends_a_rendition_request_to_the_shared_agent() {
    let mut ui = TestUi::new();
    ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    let requests = mock_worker(&mut ui.studio);
    let rendition = "Ik wil mijn eigen versie van een nummer maken";
    click_text(&mut ui, rendition);
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    let (request, _) = requests.try_recv().unwrap();
    assert_eq!(request.prompt, rendition);
    assert_eq!(request.direction.studio.surface.as_deref(), Some("Guide"));
    assert!(!ui.studio.agent_drawer_visible());
}

#[test]
fn kweek_starters_and_start_navigation_preserve_projectless_entry() {
    let mut ui = TestUi::new();
    let requests = mock_worker(&mut ui.studio);
    click_text(&mut ui, "Kweek");
    assert_eq!(ui.studio.main_mode, MainMode::Kweek);
    assert!(ui.studio.doc.is_none());
    ui.studio.open_agent_nada();
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Hoe kruis ik twee lijnen?");
    text_rect(&frame, "Geef een ritme-idee");
    click_text(&mut ui, "Naar Start");
    assert!(ui.studio.on_start());
    assert!(requests.try_recv().is_err());
}

#[test]
fn guide_composer_button_sends_multiline_words_and_keeps_focus() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    ui.studio.switch_main_mode(MainMode::Guide);
    let requests = mock_worker(&mut ui.studio);
    type_in(&mut ui, INPUT_ID, "Piano, warmer en sneller");
    ui.draw(tap(Key::Enter, Modifiers::SHIFT));
    assert!(!ui.studio.agent_nada.busy());
    ui.draw(vec![UiEvent::Text("met meer lucht".into())]);
    click_text(&mut ui, "Verstuur");
    let request = requests.try_recv().unwrap();
    assert_eq!(request.0.prompt, "Piano, warmer en sneller\nmet meer lucht");
    assert!(matches!(request.0.project, AskProject::Open(_)));
    finish(request, "Begin bij de aanslag.");
    ui.draw(vec![]);
    assert!(
        ui.ctx
            .memory(|memory| memory.has_focus(Id::unique(INPUT_ID)))
    );
    assert!(!ui.studio.agent_drawer_visible());
}

#[test]
fn ctrl_enter_sends_the_guide_prompt_without_adding_a_newline() {
    let mut ui = TestUi::new();
    ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    let requests = mock_worker(&mut ui.studio);
    type_in(&mut ui, INPUT_ID, "Een nachtelijke bas");
    ui.draw(tap(Key::Enter, Modifiers::CTRL));
    let (request, _) = requests.try_recv().unwrap();
    assert_eq!(request.prompt, "Een nachtelijke bas");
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
fn guide_error_offers_settings_in_the_same_chat() {
    let mut ui = TestUi::new();
    ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    let requests = mock_worker(&mut ui.studio);
    type_in(&mut ui, INPUT_ID, "wat betekent dit?");
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    assert!(!ui.studio.agent_drawer_visible());
    let (_, reply) = requests.try_recv().unwrap();
    reply
        .send(cloud::Reply::Done(Err(
            "Claude rejected the API key.".into()
        )))
        .unwrap();
    let frame = ui.draw(vec![]);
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
fn guide_quick_modules_use_the_same_agent_context() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    ui.studio.switch_main_mode(MainMode::Guide);
    let requests = mock_worker(&mut ui.studio);
    click_text(&mut ui, "Akkoorden");
    assert_eq!(
        ui.studio.guide.active_module.as_ref().unwrap().workform,
        nada_core::PlanWorkform::Chords
    );
    assert!(requests.try_recv().is_err());
    for id in ["guide_quick_input", "guide_spark_input", "obsidian_answer"] {
        assert!(ui.ctx.read_response(Id::unique(id)).is_none(), "{id}");
    }
    type_in(&mut ui, INPUT_ID, "Wat doet een grote none?");
    let compact = ui.ctx.read_response(Id::unique(INPUT_ID)).unwrap().rect;
    assert_eq!(
        ui.studio.agent_nada.input, "Wat doet een grote none?",
        "{compact:?}"
    );
    assert!(
        ui.ctx
            .memory(|memory| memory.has_focus(Id::unique(INPUT_ID)))
    );
    assert!(compact.height() < 32.);
    ui.draw(tap(Key::Enter, Modifiers::SHIFT));
    assert_eq!(ui.studio.agent_nada.input, "Wat doet een grote none?\n");
    ui.draw(vec![UiEvent::Text("En hoe klinkt die?".into())]);
    ui.draw(vec![]);
    let expanded = ui.ctx.read_response(Id::unique(INPUT_ID)).unwrap().rect;
    assert!(
        expanded.height() > compact.height() + 16.,
        "{compact:?} vs {expanded:?}"
    );
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    let request = requests.try_recv().unwrap();
    assert_eq!(
        request.0.prompt,
        "Wat doet een grote none?\nEn hoe klinkt die?"
    );
    assert_eq!(request.0.direction.studio.surface.as_deref(), Some("Guide"));
    assert_eq!(
        request.0.direction.studio.guide_step.as_deref(),
        Some("Akkoorden")
    );
    finish(request, "Een grote none geeft een open boventoon.");
    ui.draw(vec![]);
    assert_eq!(
        ui.studio.agent_nada.messages.last().unwrap().answer,
        "Een grote none geeft een open boventoon."
    );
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
fn completed_agent_turn_opens_the_module_and_a_second_turn_replaces_it() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    ui.studio.switch_main_mode(MainMode::Guide);
    let requests = mock_worker(&mut ui.studio);
    for (workform, answer) in [
        (nada_core::PlanWorkform::Chords, "Probeer een open kwint."),
        (
            nada_core::PlanWorkform::Groove,
            "Laat een tel leeg na de aanslag.",
        ),
    ] {
        type_in(&mut ui, INPUT_ID, "Wat kan ik hier spelen?");
        ui.draw(tap(Key::Enter, Modifiers::NONE));
        let (mut request, reply) = requests.try_recv().unwrap();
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
                    studio_actions: vec![nada_agent::StudioAction {
                        module: Some(nada_agent::GuideModule {
                            workform,
                            role: None,
                            offer: Some(answer.into()),
                        }),
                        ..Default::default()
                    }],
                },
            ))))
            .unwrap();
        ui.draw(vec![]);
        assert_eq!(
            ui.studio.guide.active_module.as_ref().unwrap().workform,
            workform
        );
        assert!(!ui.studio.agent_drawer_visible());
    }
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
fn a_plan_only_turn_waits_in_proef_despite_a_model_keep() {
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
            studio_actions: vec![nada_agent::StudioAction {
                preview_decision: Some("keep".into()),
                ..action
            }],
        },
        ui.studio.studio_action_origin(),
    );
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        proposed.to_text().unwrap()
    );
    assert!(
        !ui.commands
            .try_iter()
            .any(|c| matches!(c, Command::Edit(..)))
    );
    assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, doc.project);

    proposed.tempo_bpm = 104.;
    ui.studio.finish_agent_outcome(
        &ui.ctx,
        nada_agent::Outcome {
            answer: "Proef dit tempo.".into(),
            committed: false,
            usage: Default::default(),
            pending: Some(change(&proposed)),
            studio_actions: vec![nada_agent::StudioAction {
                preview_decision: Some("keep".into()),
                ..Default::default()
            }],
        },
        ui.studio.studio_action_origin(),
    );
    assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);
    ui.studio.hear_change(true);
    ui.studio.play(true);
    ui.studio.panic_silence();
    assert!(!ui.studio.running);
    assert!(!ui.studio.hear_after);
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        proposed.to_text().unwrap()
    );
    assert!(
        ui.audio
            .try_iter()
            .any(|command| matches!(command, AudioCommand::Panic(_)))
    );
}

#[test]
fn keep_release_can_only_commit_the_revision_where_the_press_started() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let propose = |ui: &mut TestUi, tempo_bpm| {
        let project = Project {
            tempo_bpm,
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
        ui.draw(vec![])
    };
    let label = "Zet in mijn stuk";
    let pos = text_rect(&propose(&mut ui, 110.), label).center();
    let pointer = |pressed| UiEvent::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    ui.draw(vec![UiEvent::PointerMoved(pos)]);
    ui.draw(vec![pointer(true)]);
    let replaced = propose(&mut ui, 120.);
    assert!(text_rect(&replaced, label).contains(pos));
    ui.draw(vec![pointer(false)]);
    assert!(ui.studio.pending_change.is_some());
    assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);
    click_text(&mut ui, label);
    assert!(ui.studio.pending_change.is_none());
    assert_eq!(nada_core::load(&doc.dir).unwrap().tempo_bpm, 120.);
}

#[test]
fn master_lenses_combine_cap_remove_and_clear() {
    let mut agent = AgentNada::default();
    let masters = &nada_agent::MASTERS;
    for master in &masters[..3] {
        agent.toggle_master(master.id);
    }
    assert_eq!(agent.active_masters.len(), nada_agent::MAX_ACTIVE_MASTERS);
    agent.toggle_master(masters[3].id);
    assert_eq!(agent.active_masters.len(), 3);
    assert!(!agent.active_masters.iter().any(|id| id == masters[3].id));
    agent.toggle_master(masters[1].id);
    agent.toggle_master(masters[3].id);
    assert_eq!(
        agent.active_masters,
        [masters[0].id, masters[2].id, masters[3].id]
    );
    agent.toggle_master("unknown-master");
    assert_eq!(agent.active_masters.len(), 3);
    agent.set_masters(&[]);
    assert!(agent.active_masters.is_empty());
}

#[test]
fn master_lenses_reach_the_worker_across_rooms_and_actions_clear_them() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    let requests = mock_worker(&mut ui.studio);
    ui.studio
        .agent_nada
        .toggle_master(nada_agent::MASTERS[0].id);
    ui.studio
        .agent_nada
        .toggle_master(nada_agent::MASTERS[1].id);
    let expected = ui.studio.agent_nada.active_masters.clone();
    for mode in [MainMode::Guide, MainMode::Kweek, MainMode::Studio] {
        ui.studio.switch_main_mode(mode);
        assert!(ui.studio.ask_agent_nada(
            &ui.ctx,
            "Hoe laat ik de gitaar antwoorden op de bas?".into()
        ));
        let request = requests.try_recv().unwrap();
        assert_eq!(request.0.direction.studio.active_masters, expected);
        finish(request, "Laat de gitaar een kwart later inzetten.");
        ui.studio.poll_agent_nada(&ui.ctx);
    }
    ui.studio.run_agent_choice(
        &ui.ctx,
        nada_agent::StudioAction {
            masters: Some(vec![nada_agent::MASTERS[2].id.into()]),
            ..Default::default()
        },
    );
    assert_eq!(
        ui.studio.agent_nada.active_masters,
        [nada_agent::MASTERS[2].id]
    );
    ui.studio.run_agent_choice(
        &ui.ctx,
        nada_agent::StudioAction {
            masters: Some(Vec::new()),
            ..Default::default()
        },
    );
    assert!(ui.studio.agent_nada.active_masters.is_empty());
    assert!(
        ui.studio
            .agent_studio_context(None)
            .active_masters
            .is_empty()
    );
}

#[test]
fn master_picker_searches_selects_and_removes_in_the_shared_composer() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    click_text(&mut ui, "Meesters");
    assert!(ui.studio.agent_nada.masters_open);
    let master = &nada_agent::MASTERS[0];
    ui.draw(vec![]);
    assert!(
        ui.ctx
            .memory(|memory| memory.has_focus(Id::unique("agent_master_search")))
    );
    ui.draw(vec![UiEvent::Text(master.name.into())]);
    assert_eq!(ui.studio.agent_nada.masters_query, master.name);
    let frame = ui.draw(vec![]);
    let card = format!(
        "+ {}\n{}\n{}",
        master.name, master.region, master.tagline_nl
    );
    ui.click(text_rect(&frame, &card).center());
    assert_eq!(ui.studio.agent_nada.active_masters, [master.id]);
    click_text(&mut ui, "Wis alles");
    assert!(ui.studio.agent_nada.active_masters.is_empty());
    click_text(&mut ui, &card);
    ui.draw(tap(Key::Escape, Modifiers::NONE));
    assert!(!ui.studio.agent_nada.masters_open);
    assert!(
        ui.ctx
            .memory(|memory| memory.has_focus(Id::unique(INPUT_ID)))
    );
    let chip = format!("{} ×", master.name);
    click_text(&mut ui, &chip);
    assert!(ui.studio.agent_nada.active_masters.is_empty());
    ui.studio.switch_main_mode(MainMode::Studio);
    ui.studio.agent_nada.open = true;
    click_text(&mut ui, "Meesters");
    assert!(ui.studio.agent_nada.masters_open);
    assert_eq!(ui.studio.agent_nada.masters_query, master.name);
}

#[test]
fn master_picker_disables_a_fourth_lens_and_keeps_drawer_controls_visible() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.open_empty_project();
    ui.studio.main_mode = MainMode::Studio;
    ui.studio.agent_nada.open = true;
    click_text(&mut ui, "Meesters");
    for (index, master) in nada_agent::MASTERS[..4].iter().enumerate() {
        ui.studio.agent_nada.masters_query = master.name.into();
        let frame = ui.draw(vec![]);
        let card = format!(
            "+ {}\n{}\n{}",
            master.name, master.region, master.tagline_nl
        );
        ui.click(text_rect(&frame, &card).center());
        assert_eq!(
            ui.studio.agent_nada.active_masters.len(),
            (index + 1).min(3)
        );
    }
    ui.draw(tap(Key::Escape, Modifiers::NONE));
    ui.studio.agent_nada.active_masters =
        vec!["js_bach".into(), "j_dilla".into(), "king_crimson".into()];
    let frame = ui.draw(vec![]);
    let send = text_rect(&frame, "Stuur");
    assert!(send.top() > 0. && send.bottom() < 733.);
    let input = ui.ctx.read_response(Id::unique(INPUT_ID)).unwrap();
    assert!(input.rect.bottom() <= send.top());
}

#[test]
fn master_picker_closes_with_its_composer_without_losing_the_lenses() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.agent_nada.toggle_master("j_dilla");
    ui.studio.agent_nada.masters_query = "hiphop".into();
    click_text(&mut ui, "Meesters (1)");
    ui.studio.switch_main_mode(MainMode::Studio);
    ui.draw(vec![]);
    assert!(!ui.studio.agent_nada.masters_open);
    assert!(!ui.studio.agent_nada.masters_focus);
    assert_eq!(ui.studio.agent_nada.active_masters, ["j_dilla"]);
    assert_eq!(ui.studio.agent_nada.masters_query, "hiphop");
    ui.studio.agent_nada.open = true;
    click_text(&mut ui, "Meesters (1)");
    ui.studio.close_agent_nada(&ui.ctx);
    assert!(!ui.studio.agent_nada.masters_open);
    assert!(!ui.studio.agent_nada.masters_focus);
    assert_eq!(ui.studio.agent_nada.active_masters, ["j_dilla"]);
}

#[test]
fn standalone_percussion_action_creates_and_revises_proef_without_saving() {
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    let mut ui = TestUi::new();
    ui.studio.doc = Some(doc.clone());
    let mut origin = ui.studio.studio_action_origin();
    origin.agent = true;
    for (style, total) in [("western_studio", 2), ("alien_shots", 4)] {
        let action = nada_agent::StudioAction {
            add_perc_ensemble: Some(style.into()),
            ..Default::default()
        };
        ui.studio
            .apply_studio_actions_with_origin(&ui.ctx, &[action], None, false, origin);
        let change = ui.studio.pending_change.as_ref().expect("PROEF");
        assert_eq!(change.original_text, doc.text);
        assert_eq!(
            Project::parse(&change.proposed_text).unwrap().order.len(),
            total
        );
        assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);
    }
    assert!(
        ui.commands
            .try_iter()
            .all(|command| !matches!(command, Command::Edit(..)))
    );
    ui.studio.hear_change(false);
    ui.acknowledge_original();
    assert!(ui.studio.keep_change(false).is_some());
    assert_eq!(nada_core::load(&doc.dir).unwrap().order.len(), 4);
}

#[test]
fn agent_remainder_becomes_a_proposal_with_a_discardable_wav() {
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    let mut ui = TestUi::new();
    let mut worker = project_io::Worker::for_test(ui.studio.audio.clone());
    worker
        .run(Command::Open(doc.dir.clone()), &|event| {
            ui.replies.send(event).unwrap()
        })
        .unwrap();
    ui.draw(vec![]);
    let action = nada_agent::StudioAction {
        capture_remainder: Some(true),
        ..Default::default()
    };
    ui.studio.run_agent_choice(&ui.ctx, action);
    let tag = ui
        .audio
        .try_iter()
        .find_map(|command| match command {
            AudioCommand::CaptureRemainder(tag) => Some(tag),
            _ => None,
        })
        .unwrap();
    ui.audio_events
        .send(AudioEvent::Remainder(tag, vec![[0.1, -0.1]; 480]))
        .unwrap();
    ui.draw(vec![]);
    let command = ui
        .commands
        .try_iter()
        .find(|cmd| matches!(cmd, Command::ProposeRemainder(..)))
        .unwrap();
    worker
        .run(command, &|event| ui.replies.send(event).unwrap())
        .unwrap();
    ui.draw(vec![]);
    let change = ui.studio.pending_change.as_ref().unwrap();
    assert_eq!(
        Project::parse(&change.proposed_text).unwrap().sounds.len(),
        1
    );
    assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);
    let path = change.generated_files[0].clone();
    assert!(path.exists());
    ui.studio.discard_change();
    assert!(!path.exists());
}

#[test]
fn klankreis_actions_open_one_preview_without_writing_the_project() {
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    let mut ui = TestUi::new();
    ui.studio.doc = Some(doc.clone());
    let action = nada_agent::StudioAction::parse_json(
        r#"{"apply_sadhana_arc":true,"set_tuning":"just_5","set_ascent":0.5,"set_raga":"yaman","set_tanpura":true}"#,
    )
    .unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    let change = ui.studio.pending_change.as_ref().unwrap();
    let proposed = Project::parse(&change.proposed_text).unwrap();
    assert_eq!(proposed.tuning.as_deref(), Some("just_5"));
    assert_eq!(proposed.raga.as_deref(), Some("yaman"));
    assert_eq!(proposed.ascent, Some(0.5));
    assert!(proposed.tanpura.as_ref().unwrap().enabled);
    assert_eq!(proposed.order, ["grondtoon"]);
    assert_eq!(change.original_text, doc.text);
    assert_eq!(
        fs::read_to_string(temp.0.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
    assert!(ui.studio.hear_after);
    assert!(matches!(
        ui.commands.try_recv().unwrap(),
        Command::PreviewProposal(..)
    ));
}

#[test]
fn a_follow_up_uses_the_heard_proposal_as_its_working_context() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let mut proposal = doc.project.clone();
    proposal.tuning = Some("22_shruti".into());
    proposal.tempo_bpm += 12.;
    ui.studio
        .stage_master_change(&doc, proposal.clone(), 0.)
        .unwrap();

    let (mock, requests) = std::sync::mpsc::channel();
    ui.studio.agent_nada.mock_worker = Some(mock);
    assert!(
        ui.studio
            .ask_agent_nada(&ui.ctx, "Maak dit voorstel wat ruimtelijker.".into())
    );
    let (request, _reply) = requests.try_recv().unwrap();
    assert_eq!(request.direction.studio.tuning, proposal.tuning);
    let AskProject::Refine(draft) = request.project else {
        panic!("A follow-up should start from the proposal that is playing");
    };
    assert_eq!(Project::parse(&draft.proposed_text).unwrap(), proposal);
    assert_eq!(draft.original_text, doc.text);
    assert_eq!(
        fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
}

#[test]
fn paused_refinement_without_streamed_layers_installs_the_revised_proposal() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let mut proposal = doc.project.clone();
    proposal.tempo_bpm += 8.;
    ui.studio
        .stage_master_change(&doc, proposal.clone(), 4.)
        .unwrap();
    let requests = mock_worker(&mut ui.studio);
    ui.studio
        .ask_agent_nada(&ui.ctx, "Maak dit nog iets sneller".into());
    let (request, reply) = requests.try_recv().unwrap();
    ui.studio.play(false);
    ui.commands.try_iter().for_each(drop);
    proposal.tempo_bpm += 4.;
    let proposed = proposal.to_text().unwrap();
    reply
        .send(cloud::Reply::Done(Ok(cloud::Completed::new(
            request.conversation,
            nada_agent::Outcome {
                answer: "De versnelling staat klaar.".into(),
                committed: false,
                usage: Default::default(),
                studio_actions: vec![],
                pending: Some(Box::new(PendingChange {
                    dir: doc.dir.clone(),
                    original_text: doc.text.clone(),
                    proposed_text: proposed.clone(),
                    diff: nada_agent::ProjectDiff::between(&doc.text, &proposed),
                    generated_files: vec![],
                    wrote_full_project: false,
                })),
            },
        ))))
        .unwrap();
    ui.studio.poll_agent_nada(&ui.ctx);
    assert!(!ui.studio.running);
    assert_eq!(ui.studio.studio_document().unwrap().text, proposed);
    assert!(
        matches!(ui.commands.try_iter().last(), Some(Command::PreviewProposal(text, flag))
        if text == proposed && flag.is_current())
    );
    // A standalone arrangement action can also revise this same paused proposal.
    ui.studio
        .ask_agent_nada(&ui.ctx, "Voeg percussie toe".into());
    let turn = requests.try_recv().unwrap();
    ui.studio.play(true);
    ui.studio.play(false);
    ui.commands.try_iter().for_each(drop);
    finish_with_action(
        turn,
        nada_agent::StudioAction {
            add_perc_ensemble: Some("western_studio".into()),
            ..Default::default()
        },
    );
    ui.studio.poll_agent_nada(&ui.ctx);
    assert!(!ui.studio.running);
    let revised = ui.studio.studio_document().unwrap();
    assert_eq!(revised.project.order.len(), 2);
    assert!(
        matches!(ui.commands.try_iter().last(), Some(Command::PreviewProposal(text, flag))
        if text == revised.text && flag.is_current())
    );
}

#[test]
fn proef_ai_master_requires_listening_to_the_original() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let doc = temp.write_doc(klankbalans_test_piece());
    ui.studio.doc = Some(doc.clone());
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.guide_focus_from_name("opbouw", &doc);

    click_text(&mut ui, "Proef AI Master");
    wait_for_mix_analysis(&mut ui);
    assert!(ui.studio.running && ui.studio.hear_after);
    assert!(ui.studio.pending_change.is_some());
    assert!(!ui.studio.can_keep_proef());
    assert!(ui.studio.keep_change(false).is_none());
    assert_eq!(
        fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
    click_text(&mut ui, "Mijn stuk");
    ui.acknowledge_original();
}

#[test]
fn agent_arranges_the_same_turns_draft_without_restarting_after_stilte() {
    use nada_core::arranger::{VormBoog, arrange_project};

    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(klankbalans_test_piece());
    ui.studio.doc = Some(doc.clone());
    let requests = mock_worker(&mut ui.studio);
    assert!(
        ui.studio
            .ask_agent_nada(&ui.ctx, "Vorm het stuk met een trager tempo.".into())
    );
    let (request, reply) = requests.try_recv().unwrap();
    ui.studio.panic_silence();
    let mut edited = doc.project.clone();
    edited.tempo_bpm = 93.;
    let proposed_text = edited.to_text().unwrap();
    let shape = VormBoog::BandOpPodium;
    reply
        .send(cloud::Reply::Done(Ok(cloud::Completed::new(
            request.conversation,
            nada_agent::Outcome {
                answer: "Proef een tragere spanningsboog.".into(),
                committed: false,
                usage: Default::default(),
                pending: Some(Box::new(PendingChange {
                    dir: doc.dir.clone(),
                    original_text: doc.text.clone(),
                    diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
                    proposed_text,
                    generated_files: vec![],
                    wrote_full_project: false,
                })),
                studio_actions: vec![nada_agent::StudioAction {
                    arrange_shape: Some(shape.slug().into()),
                    ..Default::default()
                }],
            },
        ))))
        .unwrap();

    ui.draw(vec![]);
    let draft = ui.studio.pending_change.as_ref().unwrap();
    arrange_project(&mut edited, shape).unwrap();
    assert_eq!(Project::parse(&draft.proposed_text).unwrap(), edited);
    assert!(!ui.studio.running && !ui.studio.hear_after);
    assert!(!ui.studio.can_keep_proef());
    assert!(
        ui.commands
            .try_iter()
            .all(|command| !matches!(command, Command::ListenChange(..)))
    );
}

#[test]
fn one_agent_turn_balances_and_masters_the_same_proposal() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(klankbalans_test_piece());
    ui.studio.doc = Some(doc.clone());
    let action =
        nada_agent::StudioAction::parse_json(r#"{"mix_breath":true, "ai_master":"streaming"}"#)
            .unwrap();

    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    wait_for_mix_analysis(&mut ui);

    let draft = ui.studio.pending_change.as_ref().unwrap();
    let project = Project::parse(&draft.proposed_text).unwrap();
    assert!(
        project.tracks["koor"]
            .fx
            .iter()
            .any(|fx| fx.name.as_deref() == Some("mix_breath_eq"))
    );
    assert!(
        project
            .master
            .fx
            .iter()
            .any(|fx| fx.name.as_deref() == Some("ai_master_limiter"))
    );
    assert!(!ui.studio.can_keep_proef());
    assert_eq!(draft.original_text, doc.text);
}

#[test]
fn journey_question_and_example_voice_work_in_the_existing_conversation_without_a_provider() {
    use nada_core::journey::{JourneyEdition, JourneyId, build_journey};
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(build_journey(JourneyId::Stem, JourneyEdition::Starter).unwrap());
    ui.studio.loaded(
        doc.clone(),
        true,
        LaunchMode::Journey(JourneyId::Stem.into()),
    );
    ui.studio.tutorial_example_voice();
    let voiced = ui.studio.doc.as_ref().unwrap().project.clone();
    assert!(voiced.tracks.contains_key("voorbeeldstem"));
    let text = voiced.to_text().unwrap();
    nada_core::commit(&doc.dir, &text).unwrap();
    let doc = Arc::new(doc.with_committed(text, voiced));
    assert!(ui.studio.editor == Editor::Notes);
    assert!(ui.studio.running);

    let requests = mock_worker(&mut ui.studio);
    ui.studio.tutorial_reset();
    let key = JourneyId::Stem.into();
    ui.studio
        .prefs
        .tutorial_checkpoints
        .get_mut("5a")
        .unwrap()
        .step_id = crate::tutorial::checkpoint_step_id(key, 3).into();
    ui.studio.open_tutorial_selector();
    let timeout = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        let out = ui.draw(vec![]);
        if let Some(rect) = crate::test_ui::text_rects(&out, "Hervat · stap 4").first() {
            ui.click(rect.center());
            break;
        }
        assert!(
            std::time::Instant::now() < timeout,
            "checkpoint did not load"
        );
    }
    ui.studio.loaded(doc.clone(), true, LaunchMode::Normal);
    ui.studio.tutorial_ask(&ui.ctx, false);
    let (request, channel) = requests.try_recv().unwrap();
    let lesson = request.direction.studio.journey.unwrap();
    assert_eq!(lesson.journey_key, key);
    assert_eq!(lesson.step_id, "reflection");
    assert_eq!(lesson.step, 4);
    assert_eq!(request.prompt, lesson.open_question_nl);
    channel
        .send(cloud::Reply::Done(Err("API-sleutel ontbreekt.".into())))
        .unwrap();
    ui.studio.poll(&ui.ctx);
    let proof = ui.studio.pending_change.as_ref().unwrap();
    let proposed = Project::parse(&proof.proposed_text).unwrap();
    assert_ne!(
        proposed.tracks["voorbeeldstem"].clips,
        doc.project.tracks["voorbeeldstem"].clips
    );
    assert_eq!(
        proposed.tracks["bamboefluit"],
        doc.project.tracks["bamboefluit"]
    );
    assert_eq!(proof.original_text, doc.text);
    assert!(ui.studio.hear_after && ui.studio.agent_drawer_visible());
    let saved = ui.studio.agent_nada.conversation.visible_turns();
    assert!(
        saved
            .last()
            .is_some_and(|(q, a)| q == &lesson.open_question_nl && a.contains("slotlettergreep"))
    );
}

#[test]
fn failed_voice_proof_turn_stages_local_inserts_on_the_recorded_or_example_phrase() {
    use nada_core::{
        journey::{JourneyEdition, JourneyKey, build_journey_key},
        project::{AudioClip, Clip, Sound, Track},
    };
    for recorded in [false, true] {
        let temp = TempProject::new();
        let key: JourneyKey = "5b".parse().unwrap();
        let mut project = build_journey_key(key, JourneyEdition::Starter).unwrap();
        let name = if recorded {
            fs::create_dir_all(temp.0.join("sounds")).unwrap();
            let wav = nada_gen::Audio::from_stereo(vec![[0.15; 2]; 24000])
                .unwrap()
                .to_wav()
                .unwrap();
            fs::write(temp.0.join("sounds/stem.wav"), wav).unwrap();
            project.sounds.insert(
                "stem".into(),
                Sound {
                    file: "sounds/stem.wav".into(),
                    ..Default::default()
                },
            );
            project.order.push("Stemopname".into());
            project.tracks.insert(
                "Stemopname".into(),
                Track {
                    clips: vec![Clip::Audio(AudioClip {
                        sound: "stem".into(),
                        length_beats: 0.6,
                        ..Default::default()
                    })],
                    ..Default::default()
                },
            );
            "Stemopname"
        } else {
            "voorbeeldstem"
        };
        let doc = temp.write_doc(project.clone());
        let mut ui = TestUi::new();
        ui.studio
            .loaded(doc.clone(), true, LaunchMode::Journey(key));
        ui.studio.next_tutorial_step();
        let requests = mock_worker(&mut ui.studio);
        assert!(
            ui.studio
                .ask_agent_nada(&ui.ctx, "Mag mijn stemzin gladder klinken?".into())
        );
        let (_, reply) = requests.try_recv().unwrap();
        reply
            .send(cloud::Reply::Done(Err("Geen verbinding.".into())))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        let change = ui.studio.pending_change.as_ref().unwrap();
        let proposed = Project::parse(&change.proposed_text).unwrap();
        let voice = &proposed.tracks[name];
        assert_eq!(voice.clips, project.tracks[name].clips);
        assert!(voice.fx.iter().any(|d| d.kind == "compressor"));
        assert!(voice.fx.iter().any(|d| d.kind == "eq"));
        assert_eq!(proposed.sounds, project.sounds);
        assert_eq!(nada_core::load(&temp.0).unwrap(), project);
        assert!(ui.studio.hear_after);
    }
}

fn live_bass_layer(before: &Project) -> Project {
    let mut project = before.clone();
    project.tempo_bpm = 124.;
    let mut bass = model::device("sub808", &project.sounds);
    for (param, value) in [("glide_ms", 84.), ("grit", 0.42), ("punch", 0.68)] {
        bass.params
            .insert(param.into(), nada_core::project::Setting::Number(value));
    }
    let track = model::add_track(&mut project, "Sub-808", Some(bass));
    project
        .tracks
        .get_mut(&track)
        .unwrap()
        .clips
        .push(Clip::Notes(NoteClip {
            length_beats: 8.,
            notes: "0 D2 1.5 0.85\n2 A1 0.75 0.79\n3 C2 0.75 0.74\n4 D2 2.5 0.91\n7 F2 0.75 0.83"
                .into(),
            ..Default::default()
        }));
    project
}

fn stream_bass_layer(reply: &std::sync::mpsc::Sender<cloud::Reply>, project: &Project) {
    use nada_agent::{Event, Update};
    for update in [
        Event::ToolStarted("Baslijn leggen".into()).into(),
        Event::ToolFinished("Baslijn klaar".into()).into(),
        Update::LiveDraft {
            proposed_text: project.to_text().unwrap(),
            summary: "Sub-808 speelt een antwoord op de kick".into(),
        },
        Event::ToolStarted("Ruimte rond de bas maken".into()).into(),
    ] {
        reply.send(cloud::Reply::Stream(update)).unwrap();
    }
}

#[test]
fn recording_a_proposed_track_waits_for_keep_before_opening_the_mic() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let layer = live_bass_layer(&doc.project);
    let name = layer.order.last().unwrap().clone();
    let proposed_text = layer.to_text().unwrap();
    ui.studio.pending_change = Some(Box::new(PendingChange {
        dir: doc.dir.clone(),
        diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
        original_text: doc.text.clone(),
        proposed_text: proposed_text.clone(),
        generated_files: vec![],
        wrote_full_project: false,
    }));
    ui.studio.hear_change(true);
    ui.studio.capture_mode = CaptureMode::Audio;
    for live in [false, true] {
        if live {
            ui.studio.show_agent_layer(&ui.ctx, proposed_text.clone());
        }
        // Both the selected track and an explicitly armed one can be proposal-only.
        for armed in [false, true] {
            ui.studio.armed = armed.then(|| name.clone());
            ui.studio.track = Some(if armed {
                Channel::Master
            } else {
                Channel::Track(name.clone())
            });
            ui.studio.record(false);
            assert!(ui.studio.audio_capture.is_none());
            assert_eq!(
                ui.studio.status,
                "Zet het voorstel eerst in je stuk voordat je op dit nieuwe spoor opneemt."
            );
            assert!(
                !ui.audio
                    .try_iter()
                    .any(|cmd| matches!(cmd, AudioCommand::Capture(..)))
            );
        }
    }
}

#[test]
fn blocked_harvest_preserves_the_phrase_for_a_second_attempt() {
    let mut ui = TestUi::new();
    let doc = ui.open_empty_project();
    ui.studio
        .show_agent_layer(&ui.ctx, live_bass_layer(&doc.project).to_text().unwrap());
    for (time, pitch) in [(0.2, 62), (0.6, 65)] {
        ui.studio.live_memory.record_on(time, pitch, 0., 0.8);
        ui.studio.live_memory.record_off(time + 0.2, pitch);
    }
    ui.studio.harvest_live_memory(1.);
    assert_eq!(ui.studio.live_memory.recent_note_count(1.), 2);
    assert_eq!(
        ui.studio.status,
        "Stop Agent Nada om deze laag zelf te bewerken"
    );
    ui.studio.take_live_draft();
    ui.studio.harvest_live_memory(1.);
    assert!(
        ui.commands
            .try_iter()
            .any(|c| matches!(c, Command::Edit(..)))
    );
    assert_eq!(ui.studio.live_memory.recent_note_count(1.), 0);
}

#[test]
fn recalling_a_moment_keeps_the_live_layer_and_selection_intact() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    ui.studio.capture_moment(MomentSlot::A);
    ui.studio.moments.active = None;
    ui.studio.hear_after = true;
    ui.studio
        .show_agent_layer(&ui.ctx, live_bass_layer(&doc.project).to_text().unwrap());
    ui.studio.recall_moment(MomentSlot::A);
    assert!(ui.studio.hear_after && ui.studio.live_agent_draft.is_some());
    assert_eq!(ui.studio.moments.active, None);
    assert_eq!(
        ui.studio.status,
        "Stop Agent Nada om deze laag zelf te bewerken"
    );
}

#[test]
fn studio_draws_streamed_bass_and_stops_without_a_disk_edit() {
    use crate::live_glow::{GlowTarget, TransportControl};
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    ui.studio.editor = Editor::Devices;
    ui.studio.agent_nada.open = true;
    ui.studio.prefs.reduced_motion = true;
    let requests = mock_worker(&mut ui.studio);
    type_in(&mut ui, INPUT_ID, "Maak een heel nummer");
    ui.draw(tap(Key::Enter, Modifiers::NONE));
    let (request, reply) = requests.try_recv().expect("agent turn started");
    let project = live_bass_layer(&doc.project);
    let name = project.order.last().unwrap().clone();
    stream_bass_layer(&reply, &project);
    ui.draw(vec![]);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Agent Nada bouwt live mee…");
    text_rect(&frame, "Sub-808 speelt een antwoord op de kick");
    text_rect(&frame, "Ruimte rond de bas maken");
    for label in ["Glijden", "Korrel", "Klap", "Puls"] {
        text_rect(&frame, label);
    }
    ui.draw(tap(Key::Space, Modifiers::NONE));
    assert!(ui.studio.running);
    assert_eq!(ui.studio.track, Some(Channel::Track(name.clone())));
    assert_eq!(ui.studio.studio_document().unwrap().project, project);
    assert!(ui.studio.pending_change.is_none());
    let targets = [
        GlowTarget::Track(name.clone()),
        GlowTarget::Clip(name.clone(), 0),
        GlowTarget::Transport(TransportControl::Tempo),
        GlowTarget::Knob {
            channel: name,
            path: "instrument".into(),
            param: "glide_ms".into(),
        },
    ];
    for target in &targets {
        assert!(ui.studio.live_glow.strength(target, true) > 0.);
    }
    assert!(
        ui.commands
            .try_iter()
            .any(|c| matches!(c, Command::LiveAgentPreview { .. }))
    );
    assert_eq!(
        fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
    click_text(&mut ui, "Stop");
    assert!(request.cancel.load(Ordering::Acquire));
    assert!(Arc::ptr_eq(&ui.studio.studio_document().unwrap(), &doc));
    assert!(
        ui.commands
            .try_iter()
            .any(|c| matches!(c, Command::Restore))
    );
    assert!(
        targets
            .iter()
            .all(|target| ui.studio.live_glow.strength(target, true) == 0.)
    );
    assert_eq!(
        fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
}

#[test]
fn streamed_proef_compares_both_sides_and_failed_refinement_restores_its_audio() {
    use crate::live_glow::{GlowTarget, TransportControl};
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let temp = TempProject::new();
    let mut original = Project::default();
    model::add_track(&mut original, "Grond", None);
    let doc = temp.write_doc(original);
    ui.studio.doc = Some(doc.clone());
    ui.studio.agent_nada.open = true;
    ui.studio.prefs.reduced_motion = true;
    let requests = mock_worker(&mut ui.studio);
    ui.studio.ask_agent_nada(&ui.ctx, "Leg een baslijn".into());
    let (request, reply) = requests.try_recv().expect("agent turn started");
    let layer = live_bass_layer(&doc.project);
    stream_bass_layer(&reply, &layer);
    ui.draw(vec![]);
    let bass = Channel::Track(layer.order.last().unwrap().clone());
    assert_eq!(ui.studio.track, Some(bass.clone()));
    let clip = ui
        .ctx
        .read_response(Id::unique(("clip", bass.name(), 0_usize)))
        .unwrap();
    ui.click(clip.rect.center());
    assert!(ui.studio.agent_nada.job.as_ref().unwrap().manual_selection);
    let mut final_layer = layer.clone();
    model::add_track(&mut final_layer, "Tegenstem", None);
    final_layer.tempo_bpm = 117.;
    stream_bass_layer(&reply, &final_layer);
    ui.draw(vec![]);
    assert_eq!(ui.studio.track, Some(bass.clone()));

    ui.studio.play(true);
    ui.studio.play(false);
    ui.commands.try_iter().for_each(drop);
    final_layer.tempo_bpm = 116.;
    let proposed = final_layer.to_text().unwrap();
    reply
        .send(cloud::Reply::Done(Ok(cloud::Completed::new(
            request.conversation,
            nada_agent::Outcome {
                answer: "De baslijn ligt klaar.".into(),
                committed: false,
                usage: Default::default(),
                studio_actions: vec![nada_agent::StudioAction {
                    select_track: Some("Tegenstem".into()),
                    ..Default::default()
                }],
                pending: Some(Box::new(PendingChange {
                    dir: doc.dir.clone(),
                    original_text: doc.text.clone(),
                    proposed_text: proposed.clone(),
                    diff: nada_agent::ProjectDiff::between(&doc.text, &proposed),
                    generated_files: vec![],
                    wrote_full_project: false,
                })),
            },
        ))))
        .unwrap();
    ui.draw(vec![]);
    assert!(!ui.studio.running);
    assert_eq!(ui.studio.track, Some(bass));
    assert!(
        ui.commands
            .try_iter()
            .any(|c| matches!(c, Command::PreviewProposal(ref text, _) if text == &proposed))
    );
    assert!(ui.studio.live_agent_draft.is_none());
    assert_eq!(ui.studio.studio_document().unwrap().text, proposed);
    let target = GlowTarget::Transport(TransportControl::Tempo);
    assert!(ui.studio.live_glow.strength(&target, true) > 0.);
    for (button, expected) in [("Mijn stuk", &doc.text), ("Voorstel", &proposed)] {
        let control = text_rect(&ui.draw(vec![]), button);
        ui.studio.live_glow.clear();
        ui.click(control.center());
        assert_eq!(&ui.studio.studio_document().unwrap().text, expected);
        let now = Instant::now();
        let bronze = ui.studio.live_glow.strength_at(&target, true, now);
        assert!(bronze > 0.);
        assert_eq!(
            ui.studio
                .live_glow
                .strength_at(&target, true, now + Duration::from_secs(1)),
            bronze
        );
        assert_eq!(
            ui.studio
                .live_glow
                .strength_at(&target, true, now + Duration::from_secs(2)),
            0.
        );
    }
    ui.studio
        .ask_agent_nada(&ui.ctx, "Maak de bas donkerder".into());
    let (_, reply) = requests.try_recv().expect("agent turn started");
    stream_bass_layer(&reply, &layer);
    ui.draw(vec![]);
    assert_eq!(ui.studio.studio_document().unwrap().project, layer);
    ui.commands.try_iter().for_each(drop);
    reply
        .send(cloud::Reply::Done(Err("Verbinding verbroken".into())))
        .unwrap();
    ui.draw(vec![]);
    assert_eq!(ui.studio.studio_document().unwrap().text, proposed);
    assert!(ui.studio.live_glow.is_empty());
    assert!(
        ui.commands
            .try_iter()
            .any(|c| matches!(c, Command::PreviewProposal(ref text, _) if text == &proposed))
    );
    assert_eq!(
        fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
}

#[test]
fn an_agent_turn_waits_for_the_save_and_its_queued_edit() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let requests = mock_worker(&mut ui.studio);
    let mut first = doc.project.clone();
    first.tempo_bpm = 111.;
    let mut second = first.clone();
    second.tempo_bpm = 123.;
    ui.studio.edit(&doc, first.clone());
    ui.studio
        .edit(&ui.studio.doc.clone().unwrap(), second.clone());
    assert!(ui.studio.ask_agent_nada(&ui.ctx, "Leg een baslijn".into()));
    assert!(requests.try_recv().is_err());

    let saved =
        |project: Project| Arc::new(doc.with_committed(project.to_text().unwrap(), project));
    for project in [first, second.clone()] {
        ui.replies
            .send(Event::Loaded(saved(project), false, LaunchMode::Normal))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        if ui.studio.pending {
            assert!(requests.try_recv().is_err());
        }
    }
    let request = requests
        .try_recv()
        .expect("turn starts after the final save");
    assert_eq!(
        ui.studio
            .agent_nada
            .job
            .as_ref()
            .unwrap()
            .base
            .as_ref()
            .unwrap()
            .project,
        second
    );
    finish(request, "De toon valt goed op de tel.");
    ui.studio.poll(&ui.ctx);
    assert!(!ui.studio.agent_nada.busy());
}

#[test]
fn a_failed_live_layer_preserves_the_paid_turn_and_restores_proef_actions() {
    let mut ui = TestUi::new();
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    ui.studio.doc = Some(doc.clone());
    let mut prior = doc.project.clone();
    prior.tempo_bpm = 110.;
    let prior = prior.to_text().unwrap();
    let pending = |text: String| {
        Box::new(PendingChange {
            dir: doc.dir.clone(),
            diff: nada_agent::ProjectDiff::between(&doc.text, &text),
            original_text: doc.text.clone(),
            proposed_text: text,
            generated_files: vec![],
            wrote_full_project: false,
        })
    };
    ui.studio.pending_change = Some(pending(prior.clone()));
    ui.studio.hear_change(true);
    let requests = mock_worker(&mut ui.studio);
    assert!(ui.studio.ask_agent_nada(&ui.ctx, "Leg een baslijn".into()));
    let (request, reply) = requests.try_recv().unwrap();
    let layer = live_bass_layer(&doc.project);
    stream_bass_layer(&reply, &layer);
    ui.studio.poll(&ui.ctx);
    let live = ui.studio.live_agent_draft.as_ref().unwrap().current.clone();
    assert!(ui.studio.keep_change(false).is_none());
    ui.studio.discard_change();
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        prior
    );
    assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);

    ui.replies
        .send(Event::LiveAgentPreviewFailed(live.clone()))
        .unwrap();
    ui.studio.poll(&ui.ctx);
    assert!(!live.is_current());
    assert!(!request.cancel.load(Ordering::Acquire));
    assert!(ui.studio.live_agent_draft.is_none());
    assert!(ui.studio.can_keep_proef());

    let final_text = layer.to_text().unwrap();
    stream_bass_layer(&reply, &layer);
    reply
        .send(cloud::Reply::Done(Ok(cloud::Completed::new(
            request.conversation,
            nada_agent::Outcome {
                answer: "De bas speelt een tegenzin.".into(),
                committed: false,
                usage: Default::default(),
                pending: Some(pending(final_text.clone())),
                studio_actions: vec![],
            },
        ))))
        .unwrap();
    ui.studio.poll(&ui.ctx);
    assert!(ui.studio.live_agent_draft.is_none());
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        final_text
    );
    assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);
}

#[test]
fn keep_merges_a_finished_agent_turn_with_an_edit_made_during_the_turn() {
    for streamed in [false, true] {
        let temp = TempProject::new();
        let doc = temp.write_doc(Project::default());
        let mut ui = TestUi::new();
        ui.studio.doc = Some(doc.clone());
        let requests = mock_worker(&mut ui.studio);
        ui.studio.ask_agent_nada(&ui.ctx, "Leg een baslijn".into());
        let (request, reply) = requests.try_recv().unwrap();
        let proposed = live_bass_layer(&doc.project);
        if streamed {
            stream_bass_layer(&reply, &proposed);
            ui.studio.poll(&ui.ctx);
            assert!(ui.studio.live_agent_draft.is_some());
        }
        let mut edited = doc.project.clone();
        edited.key = "D minor".into();
        let saved_edit = Arc::new(doc.with_committed(edited.to_text().unwrap(), edited.clone()));
        if streamed {
            nada_core::commit(&doc.dir, &saved_edit.text).unwrap();
            ui.studio
                .loaded(saved_edit.clone(), false, LaunchMode::Normal);
        } else {
            ui.studio.edit(&doc, edited.clone());
        }
        stream_bass_layer(&reply, &proposed);
        ui.studio.poll(&ui.ctx);
        assert!(ui.studio.live_agent_draft.is_none());
        assert!(!request.cancel.load(Ordering::Acquire));

        let text = proposed.to_text().unwrap();
        reply
            .send(cloud::Reply::Done(Ok(cloud::Completed::new(
                request.conversation,
                nada_agent::Outcome {
                    answer: "De bas speelt een tegenzin.".into(),
                    committed: false,
                    usage: Default::default(),
                    pending: Some(Box::new(PendingChange {
                        dir: doc.dir.clone(),
                        original_text: doc.text.clone(),
                        diff: nada_agent::ProjectDiff::between(&doc.text, &text),
                        proposed_text: text.clone(),
                        generated_files: vec![],
                        wrote_full_project: false,
                    })),
                    studio_actions: vec![],
                },
            ))))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert_eq!(
            ui.studio.pending_change.as_ref().unwrap().proposed_text,
            text
        );
        if !streamed {
            assert!(ui.studio.keep_change(false).is_none());
            assert_eq!(nada_core::load(&doc.dir).unwrap(), doc.project);
            nada_core::commit(&doc.dir, &saved_edit.text).unwrap();
            ui.studio.loaded(saved_edit, false, LaunchMode::Normal);
        }
        assert_eq!(nada_core::load(&doc.dir).unwrap(), edited);
        ui.studio.keep_change(false).unwrap();
        let mut expected = proposed;
        expected.key = edited.key;
        assert_eq!(nada_core::load(&doc.dir).unwrap(), expected);
    }
}

fn finish_with_action((request, reply): MockTurn, action: nada_agent::StudioAction) {
    reply
        .send(cloud::Reply::Done(Ok(cloud::Completed::new(
            request.conversation,
            nada_agent::Outcome {
                answer: "Klaar.".into(),
                committed: false,
                usage: Default::default(),
                pending: None,
                studio_actions: vec![action],
            },
        ))))
        .unwrap();
}

#[test]
fn a_turn_started_without_a_proef_preserves_a_proef_made_during_the_turn() {
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    let mut ui = TestUi::new();
    ui.studio.doc = Some(doc.clone());
    let requests = mock_worker(&mut ui.studio);
    assert!(ui.studio.ask_agent_nada(&ui.ctx, "Leg een baslijn".into()));
    let (request, reply) = requests.try_recv().unwrap();
    let manual = Project {
        tempo_bpm: 91.,
        ..doc.project.clone()
    };
    ui.studio
        .stage_project_proef(&doc, manual, 0., None, None)
        .unwrap();
    let proef = ui
        .studio
        .pending_change
        .as_ref()
        .unwrap()
        .proposed_text
        .clone();
    let agent = live_bass_layer(&doc.project);
    let proposed_text = agent.to_text().unwrap();
    reply
        .send(cloud::Reply::Done(Ok(cloud::Completed::new(
            request.conversation,
            nada_agent::Outcome {
                pending: Some(Box::new(PendingChange {
                    dir: doc.dir.clone(),
                    original_text: doc.text.clone(),
                    diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
                    proposed_text,
                    generated_files: vec![],
                    wrote_full_project: false,
                })),
                answer: "De bas speelt een tegenzin.".into(),
                committed: false,
                usage: Default::default(),
                studio_actions: vec![],
            },
        ))))
        .unwrap();
    ui.studio.poll(&ui.ctx);
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        proef
    );
    assert_eq!(ui.studio.guide.proef.as_ref().unwrap().text, proef);
}

#[test]
fn stilte_rejects_late_monitoring_on_and_allows_late_monitoring_off() {
    let temp = TempProject::new();
    let mut ui = TestUi::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    let requests = mock_worker(&mut ui.studio);
    for on in [true, false] {
        assert!(
            ui.studio
                .ask_agent_nada(&ui.ctx, "Regel mijn microfoon".into())
        );
        let turn = requests.try_recv().unwrap();
        ui.studio.panic_silence();
        if !on {
            // The musician can turn monitoring on deliberately after Stilte.
            ui.studio.monitoring = true;
        }
        finish_with_action(
            turn,
            nada_agent::StudioAction {
                monitoring: Some(on),
                ..Default::default()
            },
        );
        ui.studio.poll(&ui.ctx);
        assert!(!ui.studio.monitoring);
        assert_eq!(
            ui.audio
                .try_iter()
                .filter_map(|command| match command {
                    AudioCommand::Monitor(on) => Some(on),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            if on { vec![] } else { vec![false] },
        );
    }
}

fn write_test_wave(sounds: &std::path::Path, name: &str) -> PathBuf {
    let path = sounds.join(format!("{name}.wav"));
    let mut wav = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    wav.write_sample(1_i16).unwrap();
    wav.finalize().unwrap();
    path
}

#[test]
fn keep_removes_only_unused_generated_media_after_commit() {
    for force in [false, true] {
        let temp = TempProject::new();
        let doc = temp.write_doc(Project::default());
        let mut ui = TestUi::new();
        ui.studio.doc = Some(doc.clone());
        let sounds = doc.dir.join("sounds");
        fs::create_dir_all(&sounds).unwrap();
        let used = write_test_wave(&sounds, "kept");
        let unused = write_test_wave(&sounds, "removed");
        let unrelated = write_test_wave(&sounds, "unrelated");
        let mut project = doc.project.clone();
        project.sounds.insert(
            "kept".into(),
            nada_core::project::Sound {
                file: "sounds/kept.wav".into(),
                ..Default::default()
            },
        );
        let proposed_text = project.to_text().unwrap();
        ui.studio.pending_change = Some(Box::new(PendingChange {
            dir: doc.dir.clone(),
            original_text: doc.text.clone(),
            diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
            proposed_text,
            generated_files: vec![used.clone(), unused.clone()],
            wrote_full_project: false,
        }));
        assert!(ui.studio.keep_change(force).is_some());
        assert_eq!(nada_core::load(&doc.dir).unwrap(), project);
        assert!(used.is_file() && unrelated.is_file());
        assert!(!unused.exists());
    }
}

#[test]
fn quick_keep_revokes_the_listen_before_saving_and_stays_paused_on_conflict() {
    for conflict in [false, true] {
        let temp = TempProject::new();
        let base = temp.write_doc(Project::default());
        let mut ui = TestUi::new();
        ui.studio.doc = Some(base.clone());
        let mut proposed = base.project.clone();
        proposed.tempo_bpm += 8.;
        ui.studio
            .stage_master_change(&base, proposed.clone(), 2.)
            .unwrap();
        ui.studio.hear_change(false);
        ui.acknowledge_original();
        ui.studio.hear_change(true);
        let Some(Command::ListenChange(_, _, _, _, token)) = ui.commands.try_iter().last() else {
            panic!("expected listen");
        };
        if conflict {
            let mut external = base.project.clone();
            external.tempo_bpm += 16.;
            nada_core::commit(&base.dir, &external.to_text().unwrap()).unwrap();
        }
        let lock = nada_core::ProjectHistory::read(&base.dir).unwrap();
        std::thread::scope(|scope| {
            let revoked_before_unlock = scope.spawn(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                while token.is_current() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let revoked = !token.is_current();
                drop(lock);
                revoked
            });
            assert_eq!(ui.studio.keep_change(false).is_none(), conflict);
            assert!(revoked_before_unlock.join().unwrap());
        });
        assert!(!ui.studio.running);
        if conflict {
            assert!(ui.studio.keep_conflict.is_some());
            assert!(
                matches!(ui.commands.try_iter().last(), Some(Command::PreviewProposal(_, token)) if token.is_current())
            );
        } else {
            assert_eq!(nada_core::load(&base.dir).unwrap(), proposed);
        }
    }
}

#[test]
fn keep_cleanup_preserves_force_keep_undo_and_reachable_redo_media() {
    for protect_redo in [false, true] {
        let temp = TempProject::new();
        let doc = temp.write_doc(Project::default());
        let sounds = doc.dir.join("sounds");
        fs::create_dir_all(&sounds).unwrap();
        let wave = write_test_wave(&sounds, "echo");
        let mut external = doc.project.clone();
        external.sounds.insert(
            "echo".into(),
            nada_core::project::Sound {
                file: "sounds/echo.wav".into(),
                ..Default::default()
            },
        );
        let external = external.to_text().unwrap();
        if protect_redo {
            nada_core::commit(&doc.dir, &external).unwrap();
            nada_core::undo(&doc.dir).unwrap();
        } else {
            // Force Keep must preserve this direct edit as the next Undo target.
            fs::write(doc.dir.join(nada_core::PROJECT_FILE), &external).unwrap();
        }
        let mut ui = TestUi::new();
        ui.studio.doc = Some(doc.clone());
        ui.studio.pending_change = Some(Box::new(PendingChange {
            dir: doc.dir.clone(),
            original_text: doc.text.clone(),
            diff: nada_agent::ProjectDiff::between(&doc.text, &doc.text),
            proposed_text: doc.text.clone(),
            generated_files: vec![wave.clone()],
            wrote_full_project: false,
        }));
        assert!(ui.studio.keep_change(!protect_redo).is_some());
        if protect_redo {
            nada_core::redo(&doc.dir).unwrap();
        } else {
            nada_core::undo(&doc.dir).unwrap();
        }
        let restored = nada_core::load(&doc.dir).unwrap();
        let path = doc.dir.join(&restored.sounds["echo"].file);
        assert_eq!(path, wave);
        assert_eq!(hound::WavReader::open(path).unwrap().duration(), 1);
    }
}

#[test]
fn a_prompt_queued_for_save_keeps_its_original_playback_authority() {
    let temp = TempProject::new();
    let doc = temp.write_doc(Project::default());
    let mut ui = TestUi::new();
    ui.studio.doc = Some(doc.clone());
    let requests = mock_worker(&mut ui.studio);
    ui.studio.pending = true;
    ui.studio.ask_agent_nada(&ui.ctx, "Speel mijn stuk".into());
    ui.studio.panic_silence();
    ui.studio.loaded(doc.clone(), false, LaunchMode::Normal);
    ui.studio.poll(&ui.ctx);
    let (request, reply) = requests.try_recv().unwrap();
    stream_bass_layer(&reply, &live_bass_layer(&doc.project));
    finish_with_action(
        (request, reply),
        nada_agent::StudioAction {
            transport: Some("play".into()),
            ..Default::default()
        },
    );
    ui.studio.poll(&ui.ctx);
    assert!(ui.studio.live_agent_draft.is_none());
    assert!(!ui.studio.agent_nada.busy());
    assert!(!ui.studio.running);
    assert!(
        ui.audio
            .try_iter()
            .all(|c| !matches!(c, AudioCommand::Play(true)))
    );
}

#[test]
fn stopping_a_queued_prompt_recovers_its_text_in_the_empty_composer() {
    let temp = TempProject::new();
    let mut ui = TestUi::new();
    ui.studio.doc = Some(temp.write_doc(Project::default()));
    ui.studio.agent_nada.open = true;
    let requests = mock_worker(&mut ui.studio);
    ui.studio.pending = true;
    let prompt = "Laat de tweede stem later invallen";
    for typed in ["", "Mijn volgende idee"] {
        ui.studio.ask_agent_nada(&ui.ctx, prompt.into());
        ui.studio.agent_nada.input = typed.into();
        click_text(&mut ui, "Stop");
        assert_eq!(
            ui.studio.agent_nada.input,
            if typed.is_empty() { prompt } else { typed }
        );
        assert!(!ui.studio.agent_nada.busy());
        assert!(requests.try_recv().is_err());
    }
}

#[test]
fn stilte_blocks_recording_from_running_and_deferred_agent_turns_but_allows_stop() {
    for deferred in [false, true] {
        let temp = TempProject::new();
        let mut project = Project::default();
        let name = model::add_track(&mut project, "Mijn_stem", None);
        let doc = temp.write_doc(project);
        let mut ui = TestUi::new();
        ui.studio.doc = Some(doc.clone());
        ui.studio.select(Channel::Track(name), None);
        let requests = mock_worker(&mut ui.studio);
        ui.studio
            .ask_agent_nada(&ui.ctx, "Neem mijn stem op".into());
        let turn = requests.try_recv().unwrap();
        if deferred {
            ui.studio.pending = true;
        } else {
            ui.studio.panic_silence();
        }
        finish_with_action(
            turn,
            nada_agent::StudioAction {
                record: Some("audio".into()),
                ..Default::default()
            },
        );
        ui.studio.poll(&ui.ctx);
        if deferred {
            assert!(ui.studio.pending_record.is_some());
            ui.studio.panic_silence();
            assert!(ui.studio.pending_record.is_none());
            ui.studio.loaded(doc, false, LaunchMode::Normal);
        }
        assert!(ui.studio.audio_capture.is_none());
        assert!(
            ui.audio
                .try_iter()
                .all(|c| !matches!(c, AudioCommand::Capture(..)))
        );

        ui.studio.ask_agent_nada(&ui.ctx, "Stop de opname".into());
        let turn = requests.try_recv().unwrap();
        ui.studio.panic_silence();
        ui.studio.start_record_mode("audio", None);
        assert_eq!(ui.studio.audio_capture, Some(false));
        finish_with_action(
            turn,
            nada_agent::StudioAction {
                record: Some("stop".into()),
                ..Default::default()
            },
        );
        ui.studio.poll(&ui.ctx);
        assert!(
            ui.audio
                .try_iter()
                .any(|c| matches!(c, AudioCommand::FinishCapture))
        );
    }
}
