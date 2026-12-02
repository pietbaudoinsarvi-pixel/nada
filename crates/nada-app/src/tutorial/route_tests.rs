use super::*;
use crate::test_ui::TestUi;
use SpotlightTarget as T;

fn actual_route(app: &mut TestUi, spec: StepSpec) -> (T, Option<Rect>) {
    let mut result = None;
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, app.size)),
        ..Default::default()
    };
    let mut frame = app.ctx.run_ui(input, |ui| {
        eframe::App::ui(&mut app.studio, ui, &mut app.frame);
        let target = app.studio.tutorial_route(ui.ctx(), spec);
        let rect = router::registration(ui.ctx(), target).map(|(_, rect, _)| rect);
        result = Some((target, rect));
    });
    frame.textures_delta.clear();
    result.unwrap()
}

fn actionable(spec: StepSpec, target: T) -> bool {
    use StepGoal as G;
    match spec.check {
        G::LibrarySound => target == T::LibraryApply,
        G::LensHear => target == T::LensEar,
        G::ReineKlank => target == T::ReineKlank,
        G::Ornament => target == T::Fall,
        G::Kamerband => target == T::Forest,
        G::Vormgever => target == T::Unison,
        G::StarGlide => target == T::Strike,
        G::VoiceMemory => target == T::MemoryFx,
        G::ThreeNotes => matches!(target, T::PianoKeys | T::KeyCapture),
        G::Agent => target == T::ProofBefore,
        G::ProofChoice => matches!(target, T::ProofBefore | T::ProofKeep),
        G::KlankveldLink => target == T::FieldNode,
        G::Orbit34 | G::Orbit345 => target == T::OrbitPlay,
        _ => target == spec.target,
    }
}

#[test]
fn fourteen_journeys_reach_the_real_control_after_navigation() {
    let mut failures = Vec::new();
    for key in JourneyKey::ALL_14 {
        for (index, spec) in notes(key).steps.iter().copied().enumerate() {
            let mut app = TestUi::new();
            app.size = vec2(1280., 760.);
            app.studio.agent_nada.force_offline = true;
            let (root, _) = super::curriculum_tests::journey_fixture(&mut app, key);
            for _ in 0..index {
                app.studio.next_tutorial_step();
            }
            app.studio.tutorial.run.as_mut().unwrap().show_hint = true;
            let mut path = Vec::new();
            for _ in 0..14 {
                for _ in 0..5 {
                    app.draw(vec![]);
                }
                if app.studio.stillness {
                    assert!(
                        key.slug() == "7b"
                            && matches!(spec.check, StepGoal::Shesha | StepGoal::FirstEcho)
                    );
                    break;
                }
                let (next, rect) = actual_route(&mut app, spec);
                let Some(rect) = rect else {
                    failures.push(format!(
                        "{} {} {path:?} -> absent {next:?}",
                        key.slug(),
                        spec.step_id
                    ));
                    break;
                };
                if actionable(spec, next) {
                    break;
                }
                if path.contains(&next) {
                    failures.push(format!(
                        "{} {} {path:?} -> repeated {next:?}",
                        key.slug(),
                        spec.step_id
                    ));
                    break;
                }
                path.push(next);
                app.click(rect.center());
                if path.len() == 14 {
                    failures.push(format!("{} {} {path:?}", key.slug(), spec.step_id));
                }
            }
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn rack_scrolls_to_an_offscreen_prism_only_on_entry_and_hint() {
    use crate::{Channel, Editor, test_ui::text_rect};
    use nada_core::project::Device;

    let mut app = TestUi::new();
    app.size = vec2(1280., 760.);
    let key = JourneyKey::new(JourneyId::Licht, JourneyLevel::Diepte);
    let (dir, doc) = super::curriculum_tests::journey_fixture(&mut app, key);
    let mut project = doc.project.clone();
    let track = project.tracks.get_mut("vloeibare_snaar").unwrap();
    assert!(track.fx.iter().any(|fx| fx.kind == "prism"));
    let chain = (0..5).map(|i| Device {
        kind: "eq".into(),
        name: Some(format!("kleur_{i}")),
        ..Default::default()
    });
    track.fx.splice(..0, chain);
    app.studio.doc = Some(Arc::new(doc.with_project(project)));
    app.studio
        .select(Channel::Track("vloeibare_snaar".into()), Some(0));
    app.studio.editor = Editor::Devices;
    app.studio.next_tutorial_step();
    let spec = step_at(key, 1);
    let settle = |app: &mut TestUi| {
        for _ in 0..32 {
            app.draw(vec![]);
        }
        let (target, rect) = actual_route(app, spec);
        assert_eq!(target, T::Prisma);
        rect
    };
    let knob = settle(&mut app).expect("entering the step reveals Waas");
    app.draw(vec![
        egui::Event::PointerMoved(knob.center()),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(10_000., 0.),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    assert!(
        settle(&mut app).is_none(),
        "scrolling back by hand must stick"
    );
    let hint = text_rect(&app.draw(vec![]), "Hint").center();
    app.click(hint);
    assert!(settle(&mut app).is_some(), "Hint reveals Waas again");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_learner_can_finish_a_pending_agent_request_locally() {
    let mut app = TestUi::new();
    app.size = vec2(1280., 760.);
    let key = JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte);
    let (dir, _) = super::curriculum_tests::journey_fixture(&mut app, key);
    app.studio.next_tutorial_step();
    let spec = step_at(key, 1);
    let requests = crate::agent_nada::mock_worker(&mut app.studio);
    let (target, ask) = actual_route(&mut app, spec);
    assert_eq!(target, T::RequestProof);
    app.click(ask.unwrap().center());
    let (_request, _keep_job_pending) = requests.try_recv().unwrap();
    let stop = crate::test_ui::text_rect(&app.draw(vec![]), "Stop en maak de proef hier");
    app.click(stop.center());
    assert!(app.studio.tutorial_voice_proof_matches());
    assert!(!app.studio.agent_nada.busy());
    assert_eq!(actual_route(&mut app, spec).0, T::ProofBefore);
    std::fs::remove_dir_all(dir).unwrap();
}
