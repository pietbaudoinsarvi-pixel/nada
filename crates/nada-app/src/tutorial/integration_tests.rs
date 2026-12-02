use super::*;
use crate::{
    Channel, MomentSlot,
    preferences::Preferences,
    test_ui::{TestUi, text_rect},
};

fn click_label(app: &mut TestUi, label: &str) {
    let frame = app.draw(vec![]);
    app.click(text_rect(&frame, label).center());
}

#[test]
fn gallery_to_first_strike_mixer_timeline_and_completion() {
    let mut app = TestUi::new();
    app.size = vec2(1280., 760.);
    let root =
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-lesson")
            .unwrap();
    let mut worker =
        crate::project_io::Worker::with_project_root(app.studio.audio.clone(), root.clone());
    click_label(&mut app, "Leer Nada · 7 kralen");
    app.draw(vec![]);
    click_label(&mut app, "Begin reis");
    let launch = app
        .commands
        .try_iter()
        .find(|c| matches!(c,Command::NewStory(_,LaunchMode::Journey(key),_) if key.slug()=="1a"))
        .unwrap();
    worker
        .run(launch, &|e| app.replies.send(e).unwrap())
        .unwrap();
    app.draw(vec![]);
    assert!(!app.studio.agent_drawer_visible());
    let first = app.studio.tutorial_entry().unwrap();
    app.studio.play(true);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    app.audio_events
        .send(crate::AudioEvent::JourneyHeard(
            first,
            StepGoal::FirstStrike,
        ))
        .unwrap();
    let gold = app.draw(vec![]);
    text_rect(&gold, AARDE[0].gold_confirm_nl);
    click_label(&mut app, "Verder");
    click_label(&mut app, "Hint");
    text_rect(&app.draw(vec![]), AARDE[1].hint_nl);

    let initial = app.studio.doc.as_ref().unwrap().project.tracks["warme_bas"].gain_db;
    for (delta, done) in [(-2., false), (2., false), (-3., true)] {
        let doc = app.studio.doc.clone().unwrap();
        let mut next = doc.project.clone();
        next.tracks.get_mut("warme_bas").unwrap().gain_db = initial + delta;
        app.studio.edit(&doc, next);
        assert_eq!(
            app.studio
                .tutorial
                .run
                .as_ref()
                .unwrap()
                .confirmed
                .is_some(),
            done
        );
    }
    app.studio.next_tutorial_step();
    let channel = Channel::Track("grondtoon".into());
    app.studio.select(channel, None);
    for muted in [true, false] {
        let doc = app.studio.doc.clone().unwrap();
        let mut next = doc.project.clone();
        next.tracks.get_mut("grondtoon").unwrap().mute = muted;
        app.studio.edit(&doc, next);
        assert_eq!(
            app.studio
                .tutorial
                .run
                .as_ref()
                .unwrap()
                .confirmed
                .is_some(),
            !muted
        );
    }
    click_label(&mut app, "Verder");
    let frame = app.draw(vec![]);
    text_rect(&frame, notes(JourneyId::Aarde).question);
    let ctx = app
        .studio
        .studio_project_context(&app.studio.doc.as_ref().unwrap().project);
    let journey = ctx.journey.unwrap();
    assert_eq!(
        (journey.journey_key.slug(), journey.step_id.as_str()),
        ("1a", "reflection")
    );
    click_label(&mut app, "Rond reis af");
    let restored: Preferences =
        serde_json::from_slice(&serde_json::to_vec(&app.studio.prefs).unwrap()).unwrap();
    assert!(restored.tutorial_completed[0]);
    click_label(&mut app, "Blijf in mijn stuk");
    assert!(!app.studio.tutorial_active());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn every_journey_rejects_foreign_evidence_and_reaches_its_open_question() {
    for key in JourneyKey::ALL_14 {
        let mut tutorial = Tutorial::default();
        tutorial.run = Some(Run::new(key, 0, tutorial.stamp()));
        let mut ids = std::collections::BTreeSet::new();
        for (index, spec) in notes(key).steps.iter().enumerate() {
            assert!(ids.insert(spec.step_id));
            let stamp = tutorial.stamp();
            let run = tutorial.run.as_mut().unwrap();
            run.step = index;
            run.entry = stamp;
            run.confirmed = None;
            tutorial.record(StepGoal::Reflection);
            assert!(tutorial.run.as_ref().unwrap().confirmed.is_none());
            tutorial.record(spec.check);
            assert!(
                tutorial.run.as_ref().unwrap().confirmed.is_some(),
                "{}",
                spec.step_id
            );
        }
        assert_eq!(step_at(key, 3).check, StepGoal::Reflection);
    }
}

#[test]
fn moment_a_is_a_capture_and_recall_requires_a_distinct_saved_b() {
    let mut app = TestUi::new();
    let (root, doc) = super::curriculum_tests::journey_fixture(&mut app, JourneyId::Stilte);
    app.studio.capture_moment(MomentSlot::A);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_some()
    );
    app.studio.next_tutorial_step();
    app.studio.next_tutorial_step();
    app.studio.capture_moment(MomentSlot::B);
    app.studio.recall_moment(MomentSlot::A);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    let mut p = doc.project.clone();
    p.master.gain_db -= 1.;
    app.studio.doc = Some(Arc::new(doc.with_project(p)));
    app.studio.capture_moment(MomentSlot::B);
    app.studio.recall_moment(MomentSlot::A);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_some()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_first_route_out_of_each_studio_step_points_to_a_visible_control() {
    let mut missing = Vec::new();
    for key in JourneyKey::ALL_14 {
        let mut app = TestUi::new();
        app.size = vec2(1280., 760.);
        let (root, _) = super::curriculum_tests::journey_fixture(&mut app, key);
        for spec in notes(key).steps {
            app.draw(vec![]);
            app.draw(vec![]);
            if !app.studio.stillness {
                let target = app.studio.tutorial_route(&app.ctx, *spec);
                let found = app
                    .ctx
                    .data(|d| d.get_temp::<(u64, Rect, LayerId)>(spot_id(target)));
                if found.is_none_or(|(pass, _, _)| pass + 1 != app.ctx.cumulative_pass_nr()) {
                    missing.push(format!("{} {} {target:?}", key.slug(), spec.step_id));
                }
            }
            app.studio.next_tutorial_step();
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn foreign_modal_and_unexpected_proof_take_priority_over_an_unselected_track() {
    let mut app = TestUi::new();
    app.size = vec2(1280., 760.);
    let (root, doc) = super::curriculum_tests::journey_fixture(&mut app, JourneyId::Aarde);
    app.studio.next_tutorial_step();
    let mut p = doc.project.clone();
    p.master.gain_db -= 1.;
    app.studio
        .stage_project_proef(&doc, p, 0., None, None)
        .unwrap();
    let step = AARDE[1];
    app.studio.shortcuts_open = true;
    app.draw(vec![]);
    app.draw(vec![]);
    assert_eq!(
        app.studio.tutorial_route(&app.ctx, step),
        SpotlightTarget::CloseModal
    );
    click_label(&mut app, "Sluiten (Esc)");
    app.draw(vec![]);
    app.draw(vec![]);
    assert_eq!(
        app.studio.tutorial_route(&app.ctx, step),
        SpotlightTarget::ProofChoice
    );
    click_label(&mut app, "Verwerp");
    assert_eq!(
        app.studio.tutorial_route(&app.ctx, step),
        SpotlightTarget::Mixer
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_drag_belongs_to_the_step_visible_on_pointer_down() {
    let mut app = TestUi::new();
    let (root, doc) = super::curriculum_tests::journey_fixture(&mut app, JourneyId::Aarde);
    let at = pos2(1., 1.);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    app.draw(vec![press(true)]);
    app.studio.next_tutorial_step();
    let mut p = doc.project.clone();
    p.tracks.get_mut("warme_bas").unwrap().gain_db -= 4.;
    app.studio.edit(&doc, p.clone());
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    app.draw(vec![press(false)]);
    app.draw(vec![press(true)]);
    app.studio.edit(&doc, p);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_some()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_water_comparison_requires_both_versions_of_the_sounding_third() {
    use crate::audio::Position;
    let mut app = TestUi::new();
    let (dir, doc) = super::curriculum_tests::journey_fixture(&mut app, JourneyId::Water);
    app.studio.running = true;
    let mut position = Position {
        beat: 2.,
        rms: vec![[0.3; 2]],
        track_names: vec!["bamboefluit".into(), "vloeibare_snaar".into()].into(),
        tracks: vec![[0.3; 2], [0.2; 2]],
        ..Default::default()
    };
    let mut equal = doc.project.clone();
    equal.tuning = None;
    app.studio.edit(&doc, equal);
    app.studio.pending = false;
    app.studio.tutorial_position(&position);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    let current = app.studio.doc.clone().unwrap();
    app.studio.edit(&current, doc.project.clone());
    app.studio.pending = false;
    position.tracks[0] = [0.; 2];
    app.studio.tutorial_position(&position);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    position.tracks[0] = [0.2; 2];
    app.studio.tutorial_position(&position);
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_some()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn discarded_unison_returns_to_vormgever_and_only_the_kept_unison_confirms() {
    use nada_core::arranger::VormBoog;
    let mut app = TestUi::new();
    let (dir, _) = super::curriculum_tests::journey_fixture(&mut app, JourneyId::Stilte);
    app.studio.next_tutorial_step();
    app.studio.offer_vormgever(&app.ctx, VormBoog::SamavedaKoor);
    assert!(app.studio.tutorial_vorm_proof_matches());
    app.studio.discard_change();
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    assert_eq!(
        app.studio.tutorial_route(&app.ctx, STILTE[1]),
        SpotlightTarget::Vormgever
    );
    app.studio.offer_vormgever(&app.ctx, VormBoog::SamavedaKoor);
    app.studio.hear_change(false);
    app.acknowledge_original();
    assert!(app.studio.keep_change(false).is_some());
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_some()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn replacing_unison_with_a_different_vormgever_shape_cannot_confirm_seven_a() {
    use nada_core::arranger::VormBoog;
    let mut app = TestUi::new();
    let (dir, _) = super::curriculum_tests::journey_fixture(&mut app, JourneyId::Stilte);
    app.studio.next_tutorial_step();
    app.studio.offer_vormgever(&app.ctx, VormBoog::SamavedaKoor);
    app.studio
        .offer_vormgever(&app.ctx, VormBoog::SpiraalNaarStilte);
    app.studio.hear_change(false);
    app.acknowledge_original();
    assert!(app.studio.keep_change(false).is_some());
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stem_requires_the_heard_after_version_and_the_musicians_own_proof() {
    let mut app = TestUi::new();
    app.studio.agent_nada.force_offline = true;
    let key = JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte);
    let (dir, doc) = super::curriculum_tests::journey_fixture(&mut app, key);
    app.studio.next_tutorial_step();
    app.studio.tutorial_ask(&app.ctx, true);
    assert!(app.studio.tutorial_voice_proof_matches());
    assert!(!app.studio.can_keep_proef());
    app.studio.hear_change(false);
    app.acknowledge_original();
    app.studio.hear_change(true);
    let (text, beat, receipt) = app
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::ListenChange(Some(text), beat, _, Some(receipt)) => {
                Some((text, beat, receipt))
            }
            _ => None,
        })
        .unwrap();
    assert!(matches!(
        receipt,
        nada_core::live::ListenReceipt::Audible(_)
    ));
    let tag = receipt.tag();
    let confirmed = |app: &TestUi| {
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_some()
    };
    assert!(!confirmed(&app));
    app.audio_events
        .send(crate::AudioEvent::OriginalHeard(tag.wrapping_add(1)))
        .unwrap();
    app.studio.poll(&app.ctx);
    assert!(!confirmed(&app));
    let proof = Project::parse(&text).unwrap();
    let prepare = |project: &Project| Engine::prepare(project, &dir, None).unwrap();
    let mut silent = proof.clone();
    silent.master.mute = true;
    let (mut live, mut output) = nada_core::live::Live::null(prepare(&silent));
    let start = (beat * 60. / proof.tempo_bpm * f64::from(nada_core::SAMPLE_RATE)) as u64;
    let mut block = vec![[0.; 2]; nada_core::SAMPLE_RATE as usize * 2];
    live.listen_from(start, Some(receipt)).unwrap();
    output.render(&mut block);
    assert_eq!(live.take_rendered_listen(), None);
    assert!(!confirmed(&app));
    live.swap(prepare(&proof)).unwrap();
    live.listen_from(start, Some(receipt)).unwrap();
    output.render(&mut block);
    let receipt = live.take_rendered_listen().unwrap();
    app.audio_events
        .send(crate::AudioEvent::OriginalHeard(receipt))
        .unwrap();
    app.studio.poll(&app.ctx);
    assert!(confirmed(&app));
    app.studio.next_tutorial_step();
    assert!(app.studio.tutorial_voice_proof_matches());
    app.studio.pending_change.take().unwrap().discard();
    let mut unrelated = doc.project.clone();
    unrelated.tempo_bpm += 1.;
    app.studio
        .stage_project_proef(&doc, unrelated, 0., None, None)
        .unwrap();
    app.studio.discard_change();
    assert!(!confirmed(&app));
    app.studio.tutorial_ask(&app.ctx, true);
    assert!(app.studio.tutorial_voice_proof_matches());
    app.studio.discard_change();
    assert!(confirmed(&app));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn three_water_notes_survive_harvest_bending_and_lengthening() {
    use crate::{AudioEvent, organism_keys::Pitch};
    use nada_core::project::{Clip, parse_tuned_notes};
    let mut app = TestUi::new();
    let key = JourneyKey::new(JourneyId::Water, JourneyLevel::Diepte);
    let (dir, doc) = super::curriculum_tests::journey_fixture(&mut app, key);
    let name = "bamboefluit";
    app.studio.select(Channel::Track(name.into()), Some(0));
    let initial_clips = doc.project.tracks[name].clips.clone();
    app.studio.organism_keys = true;
    let epoch = Instant::now() - Duration::from_secs(2);
    app.studio.live_memory_epoch = epoch;
    for (i, note) in [62, 65, 67].into_iter().enumerate() {
        let start = epoch + Duration::from_millis(240 + i as u64 * 390);
        let pitch = Pitch { note, cents: 0. };
        for (at, velocity) in [
            (start, Some(0.7)),
            (start + Duration::from_millis(150), None),
        ] {
            app.audio_events
                .send(AudioEvent::LiveNote(at, pitch, velocity, i as u64 + 1))
                .unwrap();
        }
    }
    app.studio.poll(&app.ctx);
    app.studio.harvest_live_memory(app.studio.live_memory_now());
    let last = initial_clips.len();
    assert_eq!(app.studio.clip, Some(last));
    for action in [StepGoal::ThreeNotes, StepGoal::BendNote, StepGoal::LongNote] {
        assert_eq!(app.studio.tutorial_goal(), Some(action));
        if action != StepGoal::ThreeNotes {
            let doc = app.studio.doc.clone().unwrap();
            let mut project = doc.project.clone();
            let Clip::Notes(line) = &mut project.tracks.get_mut(name).unwrap().clips[last] else {
                panic!("saved line");
            };
            let mut notes = parse_tuned_notes(&line.notes).unwrap();
            assert_eq!(notes.len(), 3);
            if action == StepGoal::BendNote {
                notes[1].pitch = 67;
            } else {
                notes[2].length_beats += 0.5;
            }
            line.notes = notes
                .iter()
                .map(|n| n.to_line())
                .collect::<Vec<_>>()
                .join("\n");
            app.studio.edit(&doc, project);
        }
        assert!(
            app.studio
                .tutorial
                .run
                .as_ref()
                .unwrap()
                .confirmed
                .is_some(),
            "{action:?}"
        );
        app.studio.next_tutorial_step();
    }
    assert_eq!(
        app.studio.doc.as_ref().unwrap().project.tracks[name].clips[..last],
        initial_clips
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn finishing_an_open_proof_waits_for_the_original_then_saves_the_chosen_version() {
    let mut app = TestUi::new();
    let (dir, doc) = super::curriculum_tests::journey_fixture(&mut app, JourneyId::Aarde);
    for _ in 0..3 {
        app.studio.next_tutorial_step();
    }
    let mut draft = doc.project.clone();
    draft.tempo_bpm += 1.;
    app.studio
        .stage_project_proef(&doc, draft.clone(), 0., None, None)
        .unwrap();
    click_label(&mut app, "Bewaar mijn versie & rond af");
    assert!(!app.studio.prefs.tutorial_completed[0]);
    app.acknowledge_original();
    assert!(app.studio.prefs.tutorial_completed[0]);
    assert!(app.studio.pending_change.is_none());
    let saved = std::fs::read_to_string(dir.join(nada_core::PROJECT_FILE)).unwrap();
    assert_eq!(Project::parse(&saved).unwrap(), draft);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_choir_morph_wire_and_move_follow_three_distinct_project_changes() {
    use nada_core::project::{Setting, WarpLink};
    let mut app = TestUi::new();
    let key = JourneyKey::new(JourneyId::Lucht, JourneyLevel::Diepte);
    let (dir, _) = super::curriculum_tests::journey_fixture(&mut app, key);
    let source = "vloeibare_snaar";
    let choir = "tegenkoor";
    for goal in [
        StepGoal::ChoirMorph,
        StepGoal::KlankveldLink,
        StepGoal::FieldMove,
    ] {
        assert_eq!(app.studio.tutorial_goal(), Some(goal));
        let doc = app.studio.doc.clone().unwrap();
        let mut project = doc.project.clone();
        let body = project.tracks.get_mut(choir).unwrap();
        match goal {
            StepGoal::ChoirMorph => {
                let synth = body.instrument.as_mut().unwrap();
                synth.params.insert("morph_x".into(), Setting::Number(0.73));
            }
            StepGoal::KlankveldLink => project.links.push(WarpLink {
                from: source.into(),
                to: choir.into(),
                sound_warp: 0.6,
                ..Default::default()
            }),
            StepGoal::FieldMove => {
                body.field_x = Some(0.34);
                body.field_y = Some(0.72);
            }
            _ => unreachable!(),
        }
        project.validate().unwrap();
        app.studio.edit(&doc, project);
        assert!(
            app.studio
                .tutorial
                .run
                .as_ref()
                .unwrap()
                .confirmed
                .is_some(),
            "{goal:?}"
        );
        app.studio.next_tutorial_step();
    }
    assert_eq!(app.studio.tutorial_goal(), Some(StepGoal::Reflection));
    std::fs::remove_dir_all(dir).unwrap();
}
