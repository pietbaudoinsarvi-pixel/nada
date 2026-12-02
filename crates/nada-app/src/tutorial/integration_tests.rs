use super::*;
use crate::{
    preferences::Preferences,
    project_io,
    test_ui::{TestUi, text_rect},
};
use egui::{Event, Modifiers, PointerButton, Pos2};
use std::time::{Duration, Instant};

fn click_label(app: &mut TestUi, label: &str) {
    let output = app.draw(vec![]);
    app.click(text_rect(&output, label).center());
}

fn panel_rect(app: &TestUi, name: &str) -> Rect {
    let id = app.ctx.viewport_id().root_ui_id().with(name);
    egui::containers::panel::PanelState::load(&app.ctx, id)
        .unwrap()
        .outer_rect
}

#[test]
fn aarde_listens_for_fresh_studio_actions_and_remembers_completion() {
    let mut app = TestUi::new();
    app.size = vec2(1280., 760.);
    let root =
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-lesson")
            .unwrap();
    let mut worker = project_io::Worker::with_project_root(app.studio.audio.clone(), root.clone());
    click_label(&mut app, "Leer Nada · 7 reizen");
    app.draw(vec![]);
    click_label(&mut app, "Begin reis");
    let launch = app
        .commands
        .try_iter()
        .find(|c| {
            matches!(
                c,
                Command::NewStory(_, LaunchMode::Journey(JourneyId::Aarde), _)
            )
        })
        .unwrap();
    worker
        .run(launch, &|e| app.replies.send(e).unwrap())
        .unwrap();
    app.draw(vec![]);

    app.studio.running = true;
    app.studio.agent_nada.open = true;
    app.studio.info_view = true;
    app.draw(vec![]);
    let out = app.draw(vec![]);
    let play = text_rect(&out, "Stuk").center();
    app.draw(vec![Event::PointerMoved(play)]);
    app.draw(vec![]);
    assert_eq!(app.studio.prefs.tutorial_resume, Some((1, 0)));
    assert!(
        app.studio
            .tutorial
            .run
            .as_ref()
            .unwrap()
            .confirmed
            .is_none()
    );
    let coach = panel_rect(&app, "tutorial_coach");
    let drawer = panel_rect(&app, "agent_nada_drawer");
    let lens = egui::AreaState::load(&app.ctx, Id::unique("nada_info_view"))
        .unwrap()
        .rect();
    assert!((coach.height() - COACH_HEIGHT).abs() < 1. && coach.right() <= drawer.left() + 1.);
    assert!(lens.top() >= coach.bottom() && lens.right() <= drawer.left());
    assert!(lens.bottom() <= panel_rect(&app, "status").top());

    assert!(coach.contains_rect(text_rect(&out, AARDE[0].where_it_goes_nl)));
    click_label(&mut app, "Hint");
    let hint = app.draw(vec![]);
    assert!(coach.contains_rect(text_rect(&hint, AARDE[0].hint_nl)));
    app.draw(vec![Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(!app.studio.tutorial.run.as_ref().unwrap().show_hint);
    app.draw(vec![Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(app.studio.tutorial.run.as_ref().unwrap().show_hint);
    assert!(app.studio.running);
    app.click(play);
    assert!(!app.studio.running);
    app.click(play);
    let gold = app.draw(vec![]);
    assert!(gold.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()==AARDE[0].gold_confirm_nl && t.override_text_color.unwrap_or(t.galley.job.sections[0].format.color) == GOLD)));
    click_label(&mut app, "Verder");
    assert!(!app.studio.tutorial.run.as_ref().unwrap().show_hint);
    click_label(&mut app, "Mixer");
    click_label(&mut app, "Verder");
    app.draw(vec![]);
    let (_, fader, _) = app
        .ctx
        .data(|d| d.get_temp::<(u64, Rect, LayerId)>(spot_id(SpotlightTarget::MixerFader)))
        .unwrap();
    let start = fader.center();
    let end = start + vec2(0., 14.);
    let press = |pos: Pos2, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    app.draw(vec![Event::PointerMoved(start), press(start, true)]);
    app.draw(vec![Event::PointerMoved(end)]);
    app.draw(vec![press(end, false)]);
    let edit = app
        .commands
        .try_iter()
        .find(|c| matches!(c, Command::Edit(..)))
        .unwrap();
    worker.run(edit, &|e| app.replies.send(e).unwrap()).unwrap();
    click_label(&mut app, "Verder");
    click_label(&mut app, "Klankbalans");
    let timeout = Instant::now() + Duration::from_secs(90);
    while app.studio.master_job.is_some() {
        assert!(Instant::now() < timeout, "balance analysis did not finish");
        std::thread::sleep(Duration::from_millis(20));
        app.studio.poll(&app.ctx);
    }
    assert!(app.studio.pending_change.is_some());
    click_label(&mut app, "Verder");
    let question = notes(JourneyId::Aarde).question;
    text_rect(&app.draw(vec![]), question);
    let ctx = app
        .studio
        .studio_project_context(&app.studio.doc.as_ref().unwrap().project);
    let lesson = ctx.journey.as_ref().unwrap();
    assert_eq!(
        (lesson.id, lesson.step, lesson.open_question_nl.as_str()),
        (JourneyId::Aarde, 5, question)
    );
    assert!(ctx.playing);
    let id = app.studio.tutorial_context().unwrap();
    assert_eq!(id, (JourneyId::Aarde, 4, question));
    click_label(&mut app, "Ik probeer iets");
    click_label(&mut app, "Rond reis af");
    let prefs = app
        .commands
        .try_iter()
        .filter_map(|c| match c {
            Command::SavePreferences(p) => Some(p),
            _ => None,
        })
        .last()
        .unwrap();
    let restored: Preferences =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert!(restored.tutorial_completed[0] && restored.tutorial_resume.is_none());
    assert!(!app.studio.tutorial_active());
    std::fs::remove_dir_all(root).unwrap();
}
