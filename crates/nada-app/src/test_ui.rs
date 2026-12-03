use super::*;
use egui::{Color32, Event as UiEvent, FullOutput, PointerButton, Pos2, RawInput, Rect, Shape};
use std::sync::mpsc;

pub(crate) struct TestUi {
    pub ctx: Context,
    pub studio: Studio,
    pub commands: Receiver<Command>,
    pub replies: mpsc::Sender<Event>,
    pub audio: Receiver<AudioCommand>,
    pub audio_events: mpsc::Sender<AudioEvent>,
    pub size: Vec2,
    pub(crate) frame: eframe::Frame,
}

impl TestUi {
    pub fn new() -> Self {
        let ctx = Context::default();
        theme::install(&ctx);
        let icon = ctx.load_texture(
            "test mark",
            egui::ColorImage::filled([1, 1], Color32::WHITE),
            egui::TextureOptions::NEAREST,
        );
        let (send, commands) = mpsc::channel();
        let (replies, incoming) = mpsc::channel();
        let (audio_send, audio) = mpsc::channel();
        let (audio_events, playback) = mpsc::channel();
        let mut studio = Studio::with_workers(icon, send, incoming, audio_send, playback);
        studio.prefs.provider.clear();
        Self {
            ctx,
            studio,
            commands,
            replies,
            audio,
            audio_events,
            size: vec2(1080., 620.),
            frame: eframe::Frame::_new_kittest(),
        }
    }

    pub fn open_empty_project(&mut self) -> Arc<Document> {
        let project = Project::default();
        let dir = PathBuf::from(".");
        let doc = Arc::new(Document {
            assets: nada_core::Assets::load(&project, &dir).unwrap(),
            dir,
            text: project.to_text().unwrap(),
            project,
            notes: Default::default(),
            clip_layers: Default::default(),
            clip_layer_count: Default::default(),
            end: 0.,
        });
        self.studio.doc = Some(doc.clone());
        doc
    }

    pub fn draw(&mut self, events: Vec<UiEvent>) -> FullOutput {
        self.draw_at(events, None)
    }

    pub fn acknowledge_original(&mut self) {
        let tag = self
            .commands
            .try_iter()
            .find_map(|command| match command {
                Command::ListenChange(None, _, _, Some(receipt), _) => Some(receipt.tag()),
                _ => None,
            })
            .expect("original playback requested");
        assert!(!self.studio.can_keep_proef());
        self.audio_events
            .send(AudioEvent::OriginalHeard(tag))
            .unwrap();
        self.draw(vec![]);
        assert!(self.studio.can_keep_proef());
    }

    pub(crate) fn draw_at(&mut self, events: Vec<UiEvent>, time: Option<f64>) -> FullOutput {
        let mut output = self.draw_with_textures(events, time);
        output.textures_delta.clear();
        output
    }

    pub(crate) fn draw_with_textures(
        &mut self,
        events: Vec<UiEvent>,
        time: Option<f64>,
    ) -> FullOutput {
        self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                time,
                ..Default::default()
            },
            |ui| eframe::App::ui(&mut self.studio, ui, &mut self.frame),
        )
    }

    pub fn scroll(&mut self, pos: Pos2, points: f32) -> FullOutput {
        self.draw(vec![
            UiEvent::PointerMoved(pos),
            UiEvent::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., points),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: Modifiers::NONE,
            },
        ]);
        self.draw(vec![])
    }

    pub fn click(&mut self, pos: Pos2) -> FullOutput {
        self.click_with(pos, PointerButton::Primary, Modifiers::NONE)
    }

    fn click_with(&mut self, pos: Pos2, button: PointerButton, modifiers: Modifiers) -> FullOutput {
        let event = |pressed| UiEvent::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        };
        self.draw(vec![
            UiEvent::ModifiersChanged(modifiers),
            UiEvent::PointerMoved(pos),
        ]);
        self.draw(vec![event(true)]);
        let frame = self.draw(vec![event(false)]);
        if modifiers.any() {
            self.draw(vec![UiEvent::ModifiersChanged(Modifiers::NONE)]);
        }
        frame
    }
}

fn key_event(key: Key, pressed: bool) -> UiEvent {
    UiEvent::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn atlas_keycap_and_f1_open_and_escape_keeps_the_music_playing() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.open_empty_project();
    ui.studio.agent_nada.open = false;
    ui.studio.play(true);
    let frame = ui.draw(vec![]);
    let info = text_rect(&frame, "Info");
    let atlas = text_rect(&frame, "?");
    assert!(atlas.left() > info.right() && atlas.center().y > 732.);
    ui.click(atlas.center());
    let frame = ui.draw(vec![]);
    let title = text_rect(&frame, "Sneltoetsen");
    assert!(title.top() > 0. && title.bottom() < 380.);
    let close = text_rect(&frame, "Sluiten (Esc)");
    assert!(close.left() > 640. && close.y_range().intersects(title.y_range()));
    let [play, capture, space, refine] = [
        "Spelen & luisteren",
        "Vastleggen",
        "Ruimte & stilte",
        "Verfijnen",
    ]
    .map(|group| text_rect(&frame, group));
    assert!(play.right() < capture.left() && space.right() < refine.left());
    assert!((play.top() - capture.top()).abs() < 2. && (space.top() - refine.top()).abs() < 2.);
    assert!(play.bottom() < space.top());
    let first = text_rect(&frame, "Speel of pauzeer");
    let last = text_rect(&frame, "Open of sluit Agent Nada");
    assert!((first.left() - last.left()).abs() < 2.);

    ui.audio.try_iter().for_each(drop);
    for pressed in [true, true, false] {
        let frame = ui.draw(vec![key_event(Key::Escape, pressed)]);
        assert!(text_rects(&frame, "Sneltoetsen").is_empty());
        assert!(ui.studio.running);
    }
    assert!(
        !ui.audio
            .try_iter()
            .any(|command| matches!(command, AudioCommand::Panic(_) | AudioCommand::Play(false)))
    );

    let info_view = ui.studio.info_view;
    ui.draw(vec![key_event(Key::F1, true)]);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Sneltoetsen");
    assert_eq!(ui.studio.info_view, info_view);
    ui.draw(vec![key_event(Key::F1, false)]);
    let frame = ui.draw(vec![key_event(Key::F1, true)]);
    assert!(text_rects(&frame, "Sneltoetsen").is_empty());

    ui.draw(vec![key_event(Key::F1, false)]);
    ui.draw(vec![key_event(Key::F1, true)]);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Sluiten (Esc)").center());
    assert!(!ui.studio.shortcuts_open);
}

#[test]
fn atlas_question_mark_accepts_key_and_text_once() {
    let mut ui = TestUi::new();
    let question = || UiEvent::Text("?".into());
    ui.draw(vec![question()]);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Sneltoetsen");
    let frame = ui.draw(vec![key_event(Key::Questionmark, true), question()]);
    assert!(text_rects(&frame, "Sneltoetsen").is_empty());
    let frame = ui.draw(vec![key_event(Key::Questionmark, true), question()]);
    assert!(text_rects(&frame, "Sneltoetsen").is_empty());
}

#[test]
fn stillness_ademritme_toggles_by_key_and_pill_and_follows_wall_time() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.open_empty_project();
    ui.studio.agent_nada.open = false;
    ui.studio.enter_stillness();
    let frame = ui.draw_at(vec![], Some(1.));
    let ground = text_rect(&frame, "Grondtoon");
    let breath = text_rect(&frame, "Ademritme");
    assert!(ground.right() < breath.left() && ground.y_range().intersects(breath.y_range()));
    assert!(text_rects(&frame, "adem in").is_empty());

    ui.draw_at(vec![key_event(Key::B, true)], Some(1.9));
    let frame = ui.draw_at(vec![], Some(2.));
    let inhale = text_rect(&frame, "adem in");
    assert!((inhale.center().x - 640.).abs() < 2. && inhale.bottom() < breath.top());
    assert!(text_rects(&frame, "laat los").is_empty());
    let frame = ui.draw_at(vec![key_event(Key::B, true)], Some(7.));
    text_rect(&frame, "laat los");
    assert!(text_rects(&frame, "adem in").is_empty());

    ui.draw(vec![key_event(Key::B, false)]);
    ui.draw(vec![key_event(Key::F1, true)]);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Sneltoetsen");
    let frame = ui.draw(vec![key_event(Key::Escape, true)]);
    assert!(text_rects(&frame, "Sneltoetsen").is_empty());
    assert!(ui.studio.stillness);
    text_rect(&frame, "laat los");

    ui.click(breath.center());
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "laat los").is_empty());
    ui.click(breath.center());
    let frame = ui.draw(vec![]);
    text_rect(&frame, "laat los");
    ui.draw(vec![key_event(Key::B, true)]);
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "laat los").is_empty());
    assert!(ui.studio.stillness);
}

fn moment_test_studio() -> (TestUi, project_io::Worker, PathBuf) {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let dir = nada_core::export::create_exclusive_staging_dir(
        &std::env::temp_dir(),
        "nada-app-moments-test",
    )
    .unwrap();
    let project = Project {
        tempo_bpm: 92.,
        key: "D minor".into(),
        ..Project::default()
    };
    nada_core::new_project_from_text(&dir, &project.to_text().unwrap()).unwrap();
    let mut worker = project_io::Worker::for_test(ui.studio.audio.clone());
    ui.studio.open_document(dir.clone());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Open(_)));
    (ui, worker, dir)
}

fn run_worker_command(
    ui: &mut TestUi,
    worker: &mut project_io::Worker,
    predicate: impl FnMut(&Command) -> bool,
) {
    let command = ui
        .commands
        .try_iter()
        .find(predicate)
        .expect("worker command");
    worker
        .run(command, &|event| ui.replies.send(event).unwrap())
        .unwrap();
    ui.draw(vec![]);
}

#[test]
fn shesha_seals_only_the_remainder_the_project_worker_kept() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    ui.studio.enter_stillness();
    ui.studio.agent_nada.open = false;
    let capture =
        |ui: &mut TestUi, worker: &mut project_io::Worker, samples: Vec<nada_core::Frame>, now| {
            ui.draw_at(vec![key_event(Key::R, true)], Some(now));
            let id = ui
                .audio
                .try_iter()
                .find_map(|cmd| match cmd {
                    AudioCommand::CaptureRemainder(id) => Some(id),
                    _ => None,
                })
                .expect("R takes one copy of the master tail");
            ui.audio_events
                .send(AudioEvent::Remainder(id, samples))
                .unwrap();
            ui.draw_at(vec![key_event(Key::R, false)], Some(now + 0.1));
            let pending = ui.draw_at(vec![], Some(now + 0.8));
            assert!(text_rects(&pending, "Bewaard. Een zaadje voor later.").is_empty());
            let command = ui
                .commands
                .try_iter()
                .find(|c| matches!(c, Command::SaveRemainder(..)))
                .unwrap();
            worker
                .run(command, &|e| ui.replies.send(e).unwrap())
                .unwrap();
            ui.draw_at(vec![], Some(now + 1.));
            ui.draw_at(vec![], Some(now + 1.4))
        };
    let silent = capture(&mut ui, &mut worker, vec![], 10.);
    assert_eq!(ui.studio.status, "De laatste 4 seconden waren stil.");
    assert!(text_rects(&silent, "Bewaard. Een zaadje voor later.").is_empty());
    assert!(ui.studio.doc.as_ref().unwrap().project.sounds.is_empty());

    let saved = capture(&mut ui, &mut worker, vec![[0.12, -0.07]; 4_800], 14.);
    text_rect(&saved, "Bewaard. Een zaadje voor later.");
    let doc = ui.studio.doc.as_ref().unwrap();
    let sound = &doc.project.sounds["remainder"];
    assert!(dir.join(&sound.file).is_file());
    assert_eq!(
        Project::parse(&std::fs::read_to_string(dir.join(nada_core::PROJECT_FILE)).unwrap())
            .unwrap()
            .sounds["remainder"],
        *sound
    );
    assert!(ui.studio.stillness && !ui.studio.sounds_open);
    let elapsed = ui.draw_at(vec![], Some(18.));
    assert!(text_rects(&elapsed, "Bewaard. Een zaadje voor later.").is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

fn moment_key(frame: &FullOutput, label: &str) -> Rect {
    let strip = text_rect(frame, "Momenten");
    frame
        .shapes
        .iter()
        .find_map(|shape| {
            let Shape::Text(text) = &shape.shape else {
                return None;
            };
            let rect = text.visual_bounding_rect();
            (text.galley.text() == label
                && rect.left() > strip.right()
                && (rect.center().y - strip.center().y).abs() < 7.
                && shape.clip_rect.contains_rect(rect))
            .then_some(rect)
        })
        .unwrap_or_else(|| panic!("Moment {label} is missing or clipped"))
}

#[test]
fn moments_capture_recall_undo_overwrite_and_clear_across_workspaces() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    ui.studio.agent_nada.open = true;
    let frame = ui.draw(vec![]);
    let studio = ["A", "B", "C", "D"].map(|slot| moment_key(&frame, slot));
    assert!((1230. ..1280.).contains(&studio[3].right()));
    assert!(
        text_rect(&frame, "Studio")
            .y_range()
            .intersects(studio[0].y_range())
    );
    ui.click(studio[0].center());
    assert_eq!(
        ui.studio.status,
        "Moment A · 0 sporen · D mineur · 92 BPM vastgelegd"
    );

    let base = ui.studio.doc.clone().unwrap();
    let mut version_b = base.project.clone();
    version_b.tempo_bpm = 118.;
    version_b.key = "E dorian".into();
    ui.studio.edit(&base, version_b.clone());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    ui.studio.switch_main_mode(MainMode::Guide);
    let frame = ui.draw(vec![]);
    let guide = ["A", "B", "C", "D"].map(|slot| moment_key(&frame, slot));
    let module = text_rect(&frame, "Opbouw");
    let strip = text_rect(&frame, "Momenten");
    assert!(guide[0].y_range().intersects(studio[0].y_range()));
    assert!(module.top() > strip.bottom());
    assert!((1230. ..1280.).contains(&guide[3].right()));
    ui.studio.info_view = true;
    ui.draw(vec![UiEvent::PointerMoved(guide[0].center())]);
    let hover = ui.studio.hover_info.as_ref().unwrap();
    assert_eq!(hover.title, "Moment A · 0 sporen · D mineur · 92 BPM");
    assert_eq!(
        hover.body,
        "Klik om direct live te laden · Shift+klik om te overschrijven"
    );
    ui.draw(vec![UiEvent::PointerMoved(guide[1].center())]);
    let hover = ui.studio.hover_info.as_ref().unwrap();
    assert_eq!(hover.title, "Moment B (leeg)");
    assert_eq!(
        hover.body,
        "Klik om je hele stuk zoals het nu is vast te leggen."
    );
    ui.studio.info_view = false;
    ui.click(guide[1].center());
    assert_eq!(
        ui.studio.status,
        "Moment B · 0 sporen · E dorisch · 118 BPM vastgelegd"
    );
    ui.studio.running = true;
    ui.studio.cue = 2.5;
    for _ in ui.audio.try_iter() {}

    ui.click(guide[0].center());
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, base.project);
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    assert_eq!(ui.studio.status, "Moment A geladen");
    assert!(ui.studio.running);
    assert_eq!(ui.studio.cue, 2.5);
    assert!(
        ui.audio
            .try_iter()
            .any(|c| matches!(c, AudioCommand::Engine(_, false)))
    );
    ui.draw(vec![UiEvent::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::CTRL | Modifiers::COMMAND,
    }]);
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Undo(false)));
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, version_b);

    ui.click_with(guide[0].center(), PointerButton::Primary, Modifiers::SHIFT);
    assert_eq!(
        ui.studio.status,
        "Moment A · 0 sporen · E dorisch · 118 BPM vastgelegd"
    );
    ui.click_with(guide[0].center(), PointerButton::Secondary, Modifiers::NONE);
    let popup = ui.draw(vec![]);
    text_rect(&popup, "Overschrijf moment");
    ui.click(text_rect(&popup, "Wis moment").center());
    assert_eq!(ui.studio.status, "Moment A gewist");
    assert!(!dir.join(".nada/moments/moment_a.toml").exists());
    assert!(dir.join(".nada/moments/moment_b.toml").is_file());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn moments_reopen_from_the_project_directory() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    let frame = ui.draw(vec![]);
    ui.click(moment_key(&frame, "A").center());
    let base = ui.studio.doc.clone().unwrap();
    let mut edited = base.project.clone();
    edited.tempo_bpm = 110.;
    edited.key = "F major".into();
    ui.studio.edit(&base, edited.clone());
    ui.click(moment_key(&frame, "B").center());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    ui.studio.return_to_start(&ui.ctx.clone());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Close));
    assert!(ui.studio.on_start());
    assert_eq!(ui.studio.moments.filled_count(), 0);
    ui.studio.open_document(dir.clone());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Open(_)));
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, edited);
    assert!(ui.studio.moments.get(MomentSlot::B).is_none());
    let frame = ui.draw(vec![]);
    ui.click(moment_key(&frame, "A").center());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, base.project);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn live_memory_click_and_shortcut_save_microtonal_notes_in_one_undo() {
    let key_event = |key, modifiers, pressed| UiEvent::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    for (with_track, by_click, pure) in [
        (true, true, false),
        (false, false, false),
        (true, true, true),
    ] {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-live-memory-test",
        )
        .unwrap();
        let mut original = Project::default();
        if pure {
            original.tuning = Some("22_shruti".into());
            original.raga = Some("yaman".into());
            original.key = "D minor".into();
        }
        let track = if with_track {
            let instrument = model::device("bansuri", &original.sounds);
            model::add_track(&mut original, "fluit", Some(instrument))
        } else {
            "bamboefluit".into()
        };
        nada_core::new_project_from_text(&dir, &original.to_text().unwrap()).unwrap();
        let (send, _audio) = mpsc::channel();
        let mut worker = project_io::Worker::for_test(send);
        let run = |worker: &mut project_io::Worker, ui: &mut TestUi, command| {
            worker
                .run(command, &|event| ui.replies.send(event).unwrap())
                .unwrap();
            ui.studio.poll(&ui.ctx);
        };
        run(&mut worker, &mut ui, Command::Open(dir.clone()));
        ui.studio.cue = 2.75;
        assert!(text_rects(&ui.draw(vec![]), "Bewaar spel").is_empty());

        let epoch = Instant::now() - Duration::from_secs(2);
        ui.studio.live_memory_epoch = epoch;
        let cents = [-13.686_286, 1.955_000_9];
        for (index, (pitch, cents)) in [66, 69].into_iter().zip(cents).enumerate() {
            let at = epoch + Duration::from_millis(1000 + index as u64 * 400);
            let pitch = organism_keys::Pitch { note: pitch, cents };
            ui.audio_events
                .send(AudioEvent::LiveNote(at, pitch, Some(0.8), index as u64 + 1))
                .unwrap();
            ui.audio_events
                .send(AudioEvent::LiveNote(
                    at + Duration::from_millis(250),
                    pitch,
                    None,
                    index as u64 + 1,
                ))
                .unwrap();
        }
        let frame = ui.draw(vec![]);
        let button = text_rect(&frame, "Bewaar spel");
        if by_click {
            ui.click(button.center());
        } else {
            ui.studio.agent_nada.open = true;
            ui.draw(vec![]);
            let composer = egui::Id::unique("agent_nada_input");
            ui.ctx.memory_mut(|memory| memory.request_focus(composer));
            ui.draw(vec![]);
            assert!(ui.ctx.text_edit_focused());
            ui.draw(vec![key_event(Key::R, Modifiers::SHIFT, true)]);
            assert_eq!(
                ui.studio
                    .live_memory
                    .recent_note_count(ui.studio.live_memory_now()),
                2
            );
            ui.draw(vec![key_event(Key::R, Modifiers::SHIFT, false)]);
            ui.ctx.memory_mut(|memory| memory.surrender_focus(composer));
            ui.draw(vec![key_event(Key::R, Modifiers::SHIFT, true)]);
        }
        assert_eq!(
            ui.studio.status,
            format!("Laatste spel (2 noten) bewaard op {track}")
        );
        assert!(ui.studio.take.is_none());
        assert!(text_rects(&ui.draw(vec![]), "Bewaar spel").is_empty());
        let mut edits = ui
            .commands
            .try_iter()
            .filter(|cmd| matches!(cmd, Command::Edit(..)));
        let edit = edits.next().expect("expected an edit");
        assert!(edits.next().is_none());
        run(&mut worker, &mut ui, edit);
        let project = &ui.studio.doc.as_ref().unwrap().project;
        let [Clip::Notes(clip)] = &project.tracks[&track].clips[..] else {
            panic!("expected one saved note clip");
        };
        assert_eq!(clip.start_beats, 2.75);
        let notes = nada_core::project::parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), [66, 69]);
        let expected = if pure { [0., 0.] } else { cents };
        assert_eq!(notes.iter().map(|n| n.cents).collect::<Vec<_>>(), expected);
        assert_eq!(
            project.tracks[&track].instrument.as_ref().unwrap().kind,
            "bansuri"
        );

        ui.draw(vec![key_event(Key::Z, Modifiers::COMMAND, true)]);
        let undo = ui
            .commands
            .try_iter()
            .find(|cmd| matches!(cmd, Command::Undo(false)))
            .unwrap();
        run(&mut worker, &mut ui, undo);
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, original);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

const COMPASS_FLUTE: &str = r#"
tempo_bpm = 92
key = "D minor"
order = ["bamboefluit"]
[tracks.bamboefluit]
gain_db = -6
instrument = { kind = "bansuri" }
[[tracks.bamboefluit.clips]]
kind = "notes"
start_beats = 0
length_beats = 8
notes = "0 D4 1.8 0.76\n2 F4 1.8 0.78\n4 A4 2.0 0.80\n6 G4 1.8 0.74"
"#;

#[test]
fn guide_compass_auditions_a_flute_hint_before_advancing() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let dir = nada_core::export::create_exclusive_staging_dir(
        &std::env::temp_dir(),
        "nada-guide-compass-test",
    )
    .unwrap();
    nada_core::new_project_from_text(&dir, COMPASS_FLUTE).unwrap();
    let path = dir.join(nada_core::PROJECT_FILE);
    let base = ui.open_empty_project();
    let project = Project::parse(COMPASS_FLUTE).unwrap();
    let mut flute = base.with_committed(COMPASS_FLUTE.into(), project);
    flute.dir.clone_from(&dir);
    ui.studio.doc = Some(Arc::new(flute));
    ui.studio.switch_main_mode(MainMode::Guide);

    let heading = "Luisterkompas · Wat helpt je stuk nu het meest?";
    let frame = ui.draw(vec![]);
    let key = text_rect(&frame, "Kompas");
    for neighbor in ["Reine klank", "Grondtoon"] {
        assert!(
            key.y_range()
                .intersects(text_rect(&frame, neighbor).y_range())
        );
    }
    assert!(text_rects(&frame, heading).is_empty());
    ui.studio.info_view = true;
    ui.draw(vec![UiEvent::PointerMoved(key.center())]);
    let hover = ui.studio.hover_info.as_ref().unwrap();
    assert_eq!(hover.title, "Luisterkompas");
    assert_eq!(
        hover.body,
        "Luistert zonder cloud naar je stuk en geeft hoogstens drie directe vervolgstappen via PROEF."
    );
    ui.studio.info_view = false;
    ui.click(key.center());
    let frame = ui.draw(vec![]);
    assert!(text_rect(&frame, heading).top() > text_rect(&frame, "Resonantie-boog").bottom());
    for title in [
        "Warme grond onder je stuk",
        "Laat intervallen stil inklappen",
        "Van lus naar heel stuk",
    ] {
        text_rect(&frame, title);
    }

    ui.click(text_rect(&frame, "Leg grondtoon onder").center());
    let pending = ui.studio.pending_change.as_ref().expect("compass PROEF");
    assert_eq!(pending.original_text, COMPASS_FLUTE);
    assert_eq!(pending.diff.tracks_added, ["grondtoon"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), COMPASS_FLUTE);
    let proposed = pending.proposed_text.clone();
    Project::parse(&proposed).unwrap();
    assert!(ui.studio.hear_after);
    assert!(ui.commands.try_iter().any(|command| {
        matches!(command, Command::ListenChange(Some(text), 0., _, None, _) if text == proposed)
    }));
    assert!(!ui.studio.can_keep_proef());

    let frame = ui.draw(vec![]);
    text_rect(&frame, "PROEF");
    text_rect(&frame, "Warme grondtoon (grondtoon) onder je stuk gelegd.");
    ui.click(text_rect(&frame, "Zet Reine klank aan").center());
    assert_eq!(
        ui.studio.pending_change.as_ref().unwrap().proposed_text,
        proposed
    );
    ui.click(text_rect(&frame, "Mijn stuk").center());
    ui.acknowledge_original();
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Voorstel").center());
    assert!(ui.studio.hear_after);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Zet in mijn stuk").center());
    assert!(ui.studio.pending_change.is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), proposed);

    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "Leg grondtoon onder").is_empty());
    text_rect(&frame, "Zet Reine klank aan");
    text_rect(&frame, "Zet in één ruimte");
    ui.click(text_rect(&frame, "Kompas").center());
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, heading).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

const KAMERBAND_TRIO: &str = r#"
tempo_bpm = 94
key = "D minor"
order = ["bamboefluit", "koor", "warme_bas"]
[tracks.bamboefluit]
gain_db = -6
instrument = { kind = "bansuri" }
[[tracks.bamboefluit.clips]]
kind = "notes"
start_beats = 0
length_beats = 16
loop_beats = 8
notes = "0 D4 1.8 0.78\n4 A4 2.0 0.80"
[tracks.koor]
gain_db = -10
instrument = { kind = "synth" }
[[tracks.koor.clips]]
kind = "notes"
start_beats = 0
length_beats = 16
loop_beats = 8
notes = "0 D3 7.5 0.75"
[tracks.warme_bas]
gain_db = -8
instrument = { kind = "synth" }
[[tracks.warme_bas.clips]]
kind = "notes"
start_beats = 0
length_beats = 16
loop_beats = 8
notes = "0 D2 3.8 0.82\n4 A1 3.8 0.80"
"#;

fn kamerband_ui() -> TestUi {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.studio.info_view = false;
    let base = ui.open_empty_project();
    let project = Project::parse(KAMERBAND_TRIO).unwrap();
    ui.studio.doc = Some(Arc::new(
        base.with_committed(KAMERBAND_TRIO.into(), project),
    ));
    ui
}

fn open_bandstand(ui: &mut TestUi) {
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.open_guide_module(nada_agent::GuideModule {
        workform: nada_core::PlanWorkform::Arrangement,
        role: None,
        offer: None,
    });
}

fn assert_kamerband_proef(ui: &TestUi, feel: nada_core::room_band::RoomFeel) -> String {
    use nada_core::room_band::{DEFAULT_AMOUNT, KAMERBAND_RETURN, apply_kamerband};
    let change = ui.studio.pending_change.as_ref().expect("Kamerband staged");
    let proef = ui
        .studio
        .guide
        .proef
        .as_ref()
        .expect("Kamerband is a PROEF");
    assert_eq!(change.original_text, KAMERBAND_TRIO);
    assert_eq!(ui.studio.doc.as_ref().unwrap().text, KAMERBAND_TRIO);
    assert!(!ui.studio.can_keep_proef());
    assert_eq!(proef.text, change.proposed_text);
    let project = Project::parse(&change.proposed_text).unwrap();
    let mut expected = Project::parse(KAMERBAND_TRIO).unwrap();
    let report = apply_kamerband(&mut expected, feel, DEFAULT_AMOUNT).unwrap();
    let summary = proef.summary.as_ref().unwrap();
    assert_eq!(summary.title, "Kamerband");
    assert_eq!(summary.text, report.summary_nl);
    assert_eq!(project, expected);
    let room = &project.returns[KAMERBAND_RETURN];
    assert_eq!(
        room.fx.last().unwrap().sidechain.as_deref(),
        Some("bamboefluit")
    );
    let choir = &project.tracks["koor"];
    assert_eq!(choir.fx[0].name.as_deref(), Some("kamerband_adem"));
    assert_eq!(choir.fx[0].sidechain.as_deref(), Some("bamboefluit"));
    assert!(choir.sends[KAMERBAND_RETURN] > project.tracks["bamboefluit"].sends[KAMERBAND_RETURN]);
    assert!(
        !project.tracks["warme_bas"]
            .sends
            .contains_key(KAMERBAND_RETURN)
    );
    change.proposed_text.clone()
}

#[test]
fn guide_bandstand_kamerband_compares_and_keeps_in_one_undo() {
    use nada_core::room_band::RoomFeel;
    let mut ui = kamerband_ui();
    let dir = nada_core::export::create_exclusive_staging_dir(
        &std::env::temp_dir(),
        "nada-bandstand-kamerband",
    )
    .unwrap();
    nada_core::new_project_from_text(&dir, KAMERBAND_TRIO).unwrap();
    Arc::get_mut(ui.studio.doc.as_mut().unwrap())
        .unwrap()
        .dir
        .clone_from(&dir);
    ui.studio.agent_nada.open = true;
    open_bandstand(&mut ui);

    let frame = ui.draw(vec![]);
    let pick = text_rect(&frame, "Open kapel");
    ui.click(pick.center());
    assert!(ui.studio.pending_change.is_none());
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Zet samen in ruimte").center());
    let proposed = assert_kamerband_proef(&ui, RoomFeel::OpenKapel);
    let path = dir.join(nada_core::PROJECT_FILE);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), KAMERBAND_TRIO);

    let frame = ui.draw(vec![]);
    let before = text_rects(&frame, "Mijn stuk")
        .into_iter()
        .max_by(|a, b| a.center().y.total_cmp(&b.center().y))
        .unwrap();
    ui.click(before.center());
    assert!(!ui.studio.hear_after);
    ui.acknowledge_original();
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Voorstel").center());
    assert!(ui.studio.hear_after);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Zet in mijn stuk").center());
    assert!(ui.studio.pending_change.is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), proposed);
    nada_core::undo(&dir).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), KAMERBAND_TRIO);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn studio_mixer_kamerband_stages_the_same_proef() {
    use nada_core::room_band::RoomFeel;
    let mut ui = kamerband_ui();
    ui.studio.view = View::Mixer;
    ui.studio.cue = 4.;
    let frame = ui.draw(vec![]);
    let menu = text_rect(&frame, "Kamerband");
    let balance = text_rect(&frame, "Klankbalans");
    assert!(menu.left() > balance.right() && (menu.center().y - balance.center().y).abs() < 5.);
    ui.click(menu.center());
    let frame = ui.draw(vec![]);
    for feel in RoomFeel::ALL {
        text_rect(&frame, feel.label_nl());
    }
    ui.click(text_rect(&frame, "Nachtmist").center());
    assert_kamerband_proef(&ui, RoomFeel::Nachtmist);
    assert_eq!(ui.studio.guide.proef.as_ref().unwrap().beat, 4.);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Weggooien").center());
    assert!(ui.studio.pending_change.is_none());
    assert_eq!(ui.studio.doc.as_ref().unwrap().text, KAMERBAND_TRIO);
}

#[test]
fn agent_kamerband_and_plan_preserve_the_existing_draft() {
    use nada_core::room_band::KAMERBAND_RETURN;

    let mut ui = kamerband_ui();
    let proposed = KAMERBAND_TRIO.replace("D minor", "F major");
    ui.studio.pending_change = Some(Box::new(PendingChange {
        dir: PathBuf::from("."),
        original_text: KAMERBAND_TRIO.into(),
        diff: nada_agent::ProjectDiff::between(KAMERBAND_TRIO, &proposed),
        proposed_text: proposed,
        generated_files: vec![],
        wrote_full_project: false,
    }));
    let action = nada_agent::StudioAction::parse_json(
        r#"{"room_band":"mist","plan":{
            "understood":"De fluit blijft vooraan.",
            "summary":"Laat het koor uitademen rond de fluit.",
            "tempo_bpm":100,
            "steps":[{"id":"ruimte","title":"Ruimte","task":"Luister naar de staart van het koor.","workform":"arrangement"}]
        }}"#,
    )
    .unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    let draft = ui.studio.pending_change.as_ref().unwrap();
    let project = Project::parse(&draft.proposed_text).unwrap();
    assert_eq!(project.key, "F major");
    assert_eq!(project.tempo_bpm, 100.);
    assert!(project.plan.is_some());
    assert!(
        project.returns[KAMERBAND_RETURN]
            .fx
            .iter()
            .any(|fx| fx.kind == "memory")
    );
    assert!(!ui.studio.can_keep_proef());
    assert_eq!(ui.studio.doc.as_ref().unwrap().text, KAMERBAND_TRIO);
}

#[test]
fn studio_noten_levend_spel_draws_a_phrase_arc_and_undo_restores_the_clip() {
    let (mut ui, mut worker, dir) = feel_ui();
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Noten").center());
    let frame = ui.draw(vec![]);
    let grid_button = text_rect(&frame, "Zet op de tel");
    let feel_button = text_rect(&frame, "Levend spel");
    let compare_bars = |frame: &FullOutput| {
        let lane = text_rect(frame, "Aanslag").center().y;
        let mut bars: Vec<_> = frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::LineSegment {
                    points: [base, top],
                    stroke,
                } if stroke.color == GOLD.gamma_multiply(0.78)
                    && base.x == top.x
                    && top.y < base.y
                    && lane < base.y =>
                {
                    Some((base.x, base.y - top.y))
                }
                _ => None,
            })
            .collect();
        bars.sort_by(|a, b| a.0.total_cmp(&b.0));
        bars.into_iter()
            .map(|(_, height)| height)
            .collect::<Vec<_>>()
    };
    let flat = compare_bars(&frame);
    assert_eq!(flat.len(), 7);
    assert!(flat.windows(2).all(|pair| pair[0] == pair[1]));
    assert!(feel_button.left() > grid_button.right());
    assert!(feel_button.y_range().intersects(grid_button.y_range()));

    ui.studio.info_view = true;
    ui.draw(vec![UiEvent::PointerMoved(feel_button.center())]);
    let info = ui.studio.last_hover_info.as_ref().unwrap();
    assert_eq!(info.title, "Levend spel");
    assert_eq!(
        info.body,
        "Geeft vlakke noten direct een natuurlijke frase-boog in aanslag en timing, met behoud van zuivere stemming en een vaste eerste tel."
    );
    ui.click(feel_button.center());
    let frame = ui.draw(vec![]);
    let shaped = compare_bars(&frame);
    assert_eq!(shaped.len(), 7);
    assert!(shaped[..=3].windows(2).all(|pair| pair[0] < pair[1]));
    assert!(shaped[3..].windows(2).all(|pair| pair[0] > pair[1]));

    let original = Project::parse(FLAT_PHRASE).unwrap();
    let after = feel_notes(&ui.studio.doc.as_ref().unwrap().project);
    let before = feel_notes(&original);
    assert_eq!(
        after.iter().map(|n| n.cents).collect::<Vec<_>>(),
        before.iter().map(|n| n.cents).collect::<Vec<_>>()
    );
    assert_eq!(after[0].start_beats, before[0].start_beats);
    assert_eq!(after[1].start_beats, before[1].start_beats);
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    assert!(
        !ui.commands
            .try_iter()
            .any(|c| matches!(c, Command::Edit(..)))
    );
    assert_eq!(feel_notes(&nada_core::load(&dir).unwrap()), after);
    ui.draw(vec![UiEvent::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::CTRL | Modifiers::COMMAND,
    }]);
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Undo(false)));
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, original);
    assert_eq!(compare_bars(&ui.draw(vec![])), flat);
    assert!(nada_core::undo(&dir).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn studio_noten_vorm_lijn_transforms_microtones_and_undo_restores_the_exact_clip() {
    let (mut ui, mut worker, dir) = feel_ui();
    let path = dir.join(nada_core::PROJECT_FILE);
    let original = Project::parse(FLAT_PHRASE).unwrap();
    let before = feel_notes(&original);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Noten").center());
    let frame = ui.draw(vec![]);
    let vorm = text_rect(&frame, "Vorm lijn");
    let levend = text_rect(&frame, "Levend spel");
    let reine = text_rect(&frame, "Reine klank");
    assert!(levend.right() < vorm.left() && vorm.right() < reine.left());
    assert!(vorm.y_range().intersects(levend.y_range()));
    assert!(vorm.y_range().intersects(reine.y_range()));

    ui.studio.info_view = true;
    ui.draw(vec![UiEvent::PointerMoved(vorm.center())]);
    let info = ui.studio.last_hover_info.as_ref().unwrap();
    assert_eq!(info.title, "Vorm lijn");
    assert_eq!(
        info.body,
        "Spiegel, keer om of rek je melodie uit met één klik. Behoudt exacte microtonen en is met Ctrl+Z direct omkeerbaar."
    );
    ui.studio.info_view = false;

    for (label, operation, expected) in [
        (
            "Spiegel toonhoogte",
            nada_core::motif_mirror::MotifOp::Mirror,
            {
                let anchor = before[0].pitch;
                before
                    .iter()
                    .map(|&note| nada_core::project::TunedNote {
                        pitch: 2 * anchor - note.pitch,
                        cents: -note.cents,
                        ..note
                    })
                    .collect::<Vec<_>>()
            },
        ),
        (
            "Speel achterstevoren",
            nada_core::motif_mirror::MotifOp::Reverse,
            {
                before
                    .iter()
                    .rev()
                    .map(|&note| nada_core::project::TunedNote {
                        start_beats: 8. - (note.start_beats + note.length_beats),
                        ..note
                    })
                    .collect::<Vec<_>>()
            },
        ),
    ] {
        ui.click(vorm.center());
        let frame = ui.draw(vec![]);
        for choice in [
            "Spiegel toonhoogte",
            "Speel achterstevoren",
            "Dubbele adem",
            "Dubbele vaart",
        ] {
            text_rect(&frame, choice);
        }
        ui.click(text_rect(&frame, label).center());
        assert!(text_rects(&ui.draw(vec![]), label).is_empty());
        assert_eq!(
            ui.studio.status,
            format!("{}: 7 noten omgevormd.", operation.label_nl())
        );
        assert_eq!(
            feel_notes(&ui.studio.doc.as_ref().unwrap().project),
            expected
        );
        run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
        assert!(
            !ui.commands
                .try_iter()
                .any(|c| matches!(c, Command::Edit(..)))
        );
        assert_eq!(feel_notes(&nada_core::load(&dir).unwrap()), expected);

        for pressed in [true, false] {
            ui.draw(vec![UiEvent::Key {
                key: Key::Z,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::CTRL | Modifiers::COMMAND,
            }]);
        }
        run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Undo(false)));
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, original);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), FLAT_PHRASE);
        assert!(nada_core::undo(&dir).is_err());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn guide_groove_melodie_adem_compares_in_proef_and_keeps_in_one_undo() {
    use nada_core::human_feel::{FeelPreset, humanize_project_melodies};

    let (mut ui, _worker, dir) = feel_ui();
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.open_guide_module(nada_agent::GuideModule {
        workform: nada_core::PlanWorkform::Groove,
        role: None,
        offer: None,
    });
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Levend spel · Melodie adem geven");
    for preset in FeelPreset::ALL {
        text_rect(&frame, preset.label_nl());
    }
    ui.click(text_rect(&frame, "Vrije zang").center());
    assert!(ui.studio.pending_change.is_none());
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Geef melodie adem").center());

    let path = dir.join(nada_core::PROJECT_FILE);
    let change = ui
        .studio
        .pending_change
        .as_ref()
        .expect("melodie staat klaar");
    let proposed = change.proposed_text.clone();
    let proef = ui
        .studio
        .guide
        .proef
        .as_ref()
        .expect("melodie staat in PROEF");
    let mut expected = Project::parse(FLAT_PHRASE).unwrap();
    let report = humanize_project_melodies(&mut expected, FeelPreset::VrijeZang).unwrap();
    assert_eq!(proef.text, proposed);
    assert_eq!(proef.summary.as_ref().unwrap().text, report.summary_nl);
    assert_eq!(Project::parse(&proposed).unwrap(), expected);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), FLAT_PHRASE);
    assert!(ui.studio.hear_after && !ui.studio.can_keep_proef());

    let frame = ui.draw(vec![]);
    let after = text_rect(&frame, "Voorstel");
    let in_proef = |frame: &FullOutput, label| {
        text_rects(frame, label)
            .into_iter()
            .find(|rect| rect.y_range().intersects(after.y_range()))
            .unwrap()
    };
    text_rect(&frame, "PROEF");
    ui.click(in_proef(&frame, "Mijn stuk").center());
    assert!(!ui.studio.hear_after);
    ui.acknowledge_original();
    ui.click(after.center());
    assert!(ui.studio.hear_after);
    let frame = ui.draw(vec![]);
    ui.click(in_proef(&frame, "Zet in mijn stuk").center());
    assert!(ui.studio.pending_change.is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), proposed);
    nada_core::undo(&dir).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), FLAT_PHRASE);
    assert!(nada_core::undo(&dir).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn studio_voice_keys_keep_one_note_selected_and_undo_restores_the_original() {
    use nada_core::samaveda::PitchOrnament;
    let (mut ui, mut worker, dir) = feel_ui();
    let original = ui.studio.doc.as_ref().unwrap().project.clone();
    ui.studio.editor = Editor::Notes;
    ui.studio.piano.select_for_test(1);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Tril en laat los").center());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    let notes = feel_notes(&ui.studio.doc.as_ref().unwrap().project);
    assert!(matches!(notes[1].ornament, PitchOrnament::Kampa { .. }));
    assert!(
        notes
            .iter()
            .enumerate()
            .all(|(i, n)| i == 1 || n.ornament.is_none())
    );
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Ongedaan").center());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Undo(false)));
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, original);
    std::fs::remove_dir_all(dir).unwrap();
}

const FLAT_PHRASE: &str = r#"
tempo_bpm = 96
key = "D minor"
order = ["bamboefluit"]
[tracks.bamboefluit]
instrument = { kind = "bansuri" }
[[tracks.bamboefluit.clips]]
kind = "notes"
start_beats = 0.0
length_beats = 8.0
notes = "0 D4 0.9 0.80\n1.1 F4-13.686286c 0.9 0.80\n2.2 G4+0.022c 0.9 0.80\n3.3 A4+1.955001c 0.9 0.80\n4.4 G4 0.9 0.80\n5.5 F4 0.9 0.80\n6.6 D4 0.9 0.80"
"#;

fn feel_ui() -> (TestUi, project_io::Worker, PathBuf) {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let dir =
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-feel-ui")
            .unwrap();
    nada_core::new_project_from_text(&dir, FLAT_PHRASE).unwrap();
    let mut worker = project_io::Worker::for_test(ui.studio.audio.clone());
    ui.studio.open_document(dir.clone());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Open(_)));
    ui.studio.info_view = false;
    ui.studio.agent_nada.open = true;
    (ui, worker, dir)
}

#[test]
fn drum_toolbar_commits_each_roll_or_pocket_as_one_undoable_edit() {
    use nada_core::nada_yoga::ShowcaseKind;
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let root =
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-drum-edits")
            .unwrap();
    let mut worker = project_io::Worker::with_project_root(ui.studio.audio.clone(), root.clone());
    worker
        .run(Command::Showcase(ShowcaseKind::Nachtbrons), &|e| {
            ui.replies.send(e).unwrap()
        })
        .unwrap();
    ui.draw(vec![]);
    let original = ui.studio.doc.as_ref().unwrap().project.clone();

    let click = |ui: &mut TestUi, name| {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, name).center());
    };
    click(&mut ui, "Zak");
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    let pocket = ui.studio.doc.as_ref().unwrap().project.clone();
    assert_eq!(
        pocket.tracks["Sub-808"].clips,
        original.tracks["Sub-808"].clips
    );
    assert_ne!(
        pocket.tracks["Nacht-808"].clips,
        original.tracks["Nacht-808"].clips
    );
    click(&mut ui, "Rol");
    click(&mut ui, "−3 st");
    click(&mut ui, "1/48");
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    let edited = ui.studio.doc.as_ref().unwrap();
    assert_eq!(edited.project.tracks["Sub-808"], pocket.tracks["Sub-808"]);
    let hats: Vec<_> = edited.notes["Nacht-808"][0]
        .notes
        .iter()
        .filter(|n| n.pitch == 42 && n.start_beats < 1.)
        .collect();
    assert_eq!(hats.len(), 12);
    assert!(
        hats.windows(2)
            .all(|pair| pair[0].velocity < pair[1].velocity)
    );
    for before in [&pocket, &original] {
        ui.studio.history(false);
        run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Undo(false)));
        assert_eq!(&ui.studio.doc.as_ref().unwrap().project, before);
    }
    std::fs::remove_dir_all(root).unwrap();
}

fn feel_notes(project: &Project) -> Vec<nada_core::project::TunedNote> {
    let Clip::Notes(clip) = &project.tracks["bamboefluit"].clips[0] else {
        panic!("expected a note clip");
    };
    nada_core::project::parse_tuned_notes(&clip.notes).unwrap()
}

#[test]
fn mixer_readout_and_three_send_labels_fit_with_the_rack_open_at_1280() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let base = ui.open_empty_project();
    let mut project = base.project.clone();
    let instrument = model::device("bansuri", &project.sounds);
    let track = model::add_track(&mut project, "bamboefluit", Some(instrument));
    project.tracks.get_mut(&track).unwrap().gain_db = -11.;
    for name in ["Echo", "Ruimte", "Glans"] {
        project.returns.insert(name.into(), Default::default());
        project.return_order.push(name.into());
    }
    ui.studio.doc = Some(Arc::new(base.with_project(project)));
    ui.studio.select(Channel::Track(track), None);
    ui.studio.view = View::Mixer;
    ui.studio.editor = Editor::Devices;
    ui.draw(vec![]);
    let frame = ui.draw(vec![]);
    for label in ["−11.0 dB", "Ruimte"] {
        let visible = frame.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Text(text)
                if text.galley.text() == label && !text.galley.elided
                && shape.clip_rect.contains_rect(text.visual_bounding_rect())
                // Check the send label inside the first track, not the return strip's name.
                && text.visual_bounding_rect().center().x < mixer::STRIP_WIDTH)
        });
        assert!(visible, "{label} is clipped");
    }
}

#[test]
fn studio_presets_pure_notes_rack_and_agent_share_project_state() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.studio.info_view = false;
    let base = ui.open_empty_project();
    let mut project = Project {
        key: "D minor".into(),
        ..Default::default()
    };
    let track = nada_core::nada_yoga::add_tanpura_track(&mut project);
    ui.studio.doc = Some(Arc::new(base.with_project(project)));
    ui.studio.select(Channel::Track(track.clone()), Some(0));
    ui.studio.show_tide = true;
    ui.studio.editor = Editor::Devices;
    ui.studio.agent_nada.open = true;
    let click = |ui: &mut TestUi, title| {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, title).center());
    };
    click(&mut ui, "Stille piek");
    let project = &ui.studio.doc.as_ref().unwrap().project;
    assert_eq!(project.ascent, Some(1.));
    assert_eq!(project.tide.len(), 5);
    assert!(project.tide[3].snap && project.tide[2].value - project.tide[3].value > 0.8);
    let frame = ui.draw(vec![]);
    for label in [
        "Meeklinkende snaar",
        "Snaarglans",
        "Afstand tot snaar",
        "Tijd tussen rondes",
        "Meetrillen",
        "Adembeweging",
    ] {
        assert!(text_rect(&frame, label).bottom() < ui.size.y);
    }
    click(&mut ui, "Klankreis");
    assert!(ui.studio.agent_nada.klankreis);
    ui.studio.editor = Editor::Notes;
    click(&mut ui, "Reine klank");
    let project = &ui.studio.doc.as_ref().unwrap().project;
    assert_eq!(project.tuning.as_deref(), Some("22_shruti"));
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Reine klank");
    let grid = ui
        .ctx
        .read_response(egui::Id::unique("piano_grid"))
        .unwrap()
        .rect;
    ui.studio.draw_tool = true;
    // Click a row away from the ground note already on the clip.
    ui.click(grid.left_top() + vec2(28., 24.));
    let project = &ui.studio.doc.as_ref().unwrap().project;
    let Clip::Notes(clip) = &project.tracks[&track].clips[0] else {
        panic!("expected note clip")
    };
    let notes = nada_core::project::parse_tuned_notes(&clip.notes).unwrap();
    assert_eq!(notes.len(), 2);
    let steps = AscentLevel::StilleRuimte.profile().arohana_semis;
    assert!(
        notes
            .iter()
            .all(|note| steps.contains(&((note.pitch + 10) % 12)))
    );
    assert!(notes.iter().all(|note| note.cents == 0.));
    ui.studio.switch_main_mode(MainMode::Guide);
    assert!(ui.studio.agent_nada.klankreis);
    click(&mut ui, "Klankreis");
    assert!(!ui.studio.agent_nada.klankreis);
}

#[test]
fn studio_rack_klanklab_updates_the_selected_spoor_in_place() {
    use nada_core::rigs::{CraftEngine, SoundCraftSpec, build_crafted_track};
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.studio.info_view = false;
    let base = ui.open_empty_project();
    let mut project = base.project.clone();
    let name = build_crafted_track(
        &mut project,
        &SoundCraftSpec {
            engine: CraftEngine::Synth,
            ..Default::default()
        },
    );
    let original = project.tracks[&name].clips.clone();
    ui.studio.doc = Some(Arc::new(base.with_project(project)));
    ui.studio.select(Channel::Track(name.clone()), None);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Klanklab").center());
    let frame = ui.draw(vec![]);
    assert!(ui.studio.studio_sound_lab);
    ui.click(text_rect(&frame, "Analoge dubbelklank").center());
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Bamboefluit").center());
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, &format!("Gebruik op {name}")).center());
    let project = &ui.studio.doc.as_ref().unwrap().project;
    assert_eq!(project.order.as_slice(), std::slice::from_ref(&name));
    assert_eq!(project.tracks[&name].clips, original);
    assert_eq!(
        project.tracks[&name].instrument.as_ref().unwrap().kind,
        "bansuri"
    );
    assert!(project.validate().is_ok());
}

#[test]
fn guide_chat_input_stays_docked_while_reading_earlier_turns() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    for index in 0..10 {
        let mut turn = agent_nada::AgentTurn::default();
        turn.prompt = format!("Proef {index}");
        turn.answer = "Laat de bas over de laatste achtste van de maat hangen. ".repeat(7);
        ui.studio.agent_nada.messages.push(turn);
    }
    ui.draw(vec![]);
    let initial = ui
        .ctx
        .read_response(egui::Id::unique("agent_nada_input"))
        .unwrap()
        .rect;
    ui.scroll(Pos2::new(450., 340.), 1550.);
    let after = ui
        .ctx
        .read_response(egui::Id::unique("agent_nada_input"))
        .unwrap()
        .rect;
    assert!(initial.min.distance(after.min) < 1.);
    assert!(initial.max.distance(after.max) < 1.);
    assert!(after.bottom() > ui.size.y - 104. && after.bottom() < ui.size.y - 26.);
}

#[test]
fn returning_to_start_queues_the_captured_audio_before_closing_the_file() {
    let mut ui = TestUi::new();
    let base = ui.open_empty_project();
    ui.studio.audio_capture = Some(false);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Start").center());
    assert!(ui.studio.start_requested && ui.studio.doc.is_some());
    assert!(
        ui.audio
            .try_iter()
            .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
    );
    ui.audio_events.send(AudioEvent::CaptureEnded).unwrap();
    ui.draw(vec![]);
    assert!(ui.studio.doc.is_some());
    assert!(ui.commands.try_recv().is_err());
    ui.audio_events
        .send(AudioEvent::Captured(project_io::Capture {
            base: Some(base),
            track: None,
            beat: 0.,
            rate: 48_000,
            channels: 2,
            frames: vec![[0.2; 2]; 240],
        }))
        .unwrap();
    ui.draw(vec![]);
    assert!(ui.studio.start_requested);
    let Command::Barrier(tag, command) = ui.commands.try_recv().unwrap() else {
        panic!("expected a recording save");
    };
    assert!(matches!(*command, Command::Record(_)));
    ui.replies.send(Event::Barrier(tag, Ok(()))).unwrap();
    ui.draw(vec![]);
    assert!(ui.studio.on_start());
    assert!(matches!(
        ui.commands.try_iter().last(),
        Some(Command::Close)
    ));
}

#[test]
fn timeline_delete_cannot_remove_the_recording_target() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    let doc = ui.studio.doc.clone().unwrap();
    let mut project = doc.project.clone();
    let name = model::add_track(&mut project, "Mijnstem", None);
    ui.studio.edit(&doc, project);
    run_worker_command(&mut ui, &mut worker, |cmd| matches!(cmd, Command::Edit(..)));
    ui.studio.select(Channel::Track(name.clone()), None);
    ui.studio.start_record_mode("audio", None);
    ui.draw(vec![]);
    let header = ui
        .ctx
        .read_response(egui::Id::unique((
            "track_header",
            &Channel::Track(name.clone()),
        )))
        .unwrap()
        .rect;
    ui.click_with(
        egui::pos2(header.left() + 4., header.center().y),
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    let menu = ui.draw(vec![]);
    ui.click(text_rect(&menu, "Verwijder spoor").center());
    assert!(
        ui.studio
            .doc
            .as_ref()
            .unwrap()
            .project
            .tracks
            .contains_key(&name)
    );
    assert!(
        ui.commands
            .try_iter()
            .all(|cmd| !matches!(cmd, Command::Edit(..)))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn returning_to_start_waits_for_recorded_midi_to_save() {
    let mut ui = TestUi::new();
    let base = ui.open_empty_project();
    let mut project = base.project.clone();
    let instrument = model::device("synth", &project.sounds);
    let name = model::add_track(&mut project, "Keys", Some(instrument));
    let base = Arc::new(base.with_project(project));
    ui.studio.doc = Some(base);
    ui.studio.take = Some(CaptureNotes {
        channel: name,
        start: 0.,
        held: Default::default(),
        notes: vec![nada_core::TunedNote {
            ornament: Default::default(),
            start_beats: 0.,
            pitch: 57,
            cents: 0.,
            length_beats: 1.,
            velocity: 0.8,
        }],
        count: None,
        lesson: None,
        clip: None,
    });
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Start").center());
    assert!(ui.studio.start_requested && ui.studio.pending && ui.studio.doc.is_some());
    let Command::RecordNotes(base, project, _) = ui.commands.try_recv().unwrap() else {
        panic!("expected the recorded MIDI edit first");
    };
    let saved = Arc::new(base.with_committed(project.to_text().unwrap(), *project));
    ui.replies
        .send(Event::Loaded(saved, false, LaunchMode::Normal))
        .unwrap();
    ui.draw(vec![]);
    assert!(ui.studio.on_start() && !ui.studio.pending);
    assert!(
        ui.commands
            .try_iter()
            .any(|cmd| matches!(cmd, Command::Close))
    );
}

#[test]
fn quick_edits_keep_both_changes_through_worker_reloads() {
    let mut ui = TestUi::new();
    let base = ui.open_empty_project();
    let mut first = base.project.clone();
    first.tempo_bpm = 97.0;
    ui.studio.edit(&base, first);
    let next_base = ui.studio.doc.clone().unwrap();
    let mut second = next_base.project.clone();
    second.field_gravity = 0.65;
    ui.studio.edit(&next_base, second);

    for expected_gravity in [0.0, 0.65] {
        let Command::Edit(base, project) = ui.commands.try_recv().unwrap() else {
            panic!("expected an edit to save");
        };
        assert_eq!(project.tempo_bpm, 97.0);
        assert_eq!(project.field_gravity, expected_gravity);
        let saved = Arc::new(base.with_committed(project.to_text().unwrap(), *project));
        ui.replies
            .send(Event::Loaded(saved, false, LaunchMode::Normal))
            .unwrap();
        ui.studio.poll(&ui.ctx);
    }
    let saved = ui.studio.saved.as_ref().unwrap();
    assert_eq!(saved.project.tempo_bpm, 97.0);
    assert_eq!(saved.project.field_gravity, 0.65);
    assert!(!ui.studio.pending);
}

#[test]
fn window_close_while_hidden_waits_for_an_unflagged_file_write() {
    use egui::{ViewportCommand, ViewportId};
    let (mut ui, mut worker, dir) = moment_test_studio();
    ui.commands.try_iter().for_each(drop);
    let doc = ui.studio.doc.clone().unwrap();
    ui.studio
        .send(Command::SaveRemainder(42, doc, vec![[0.2; 2]; 480]));
    assert!(!ui.studio.close_work_pending());

    let mut hidden_tick = |close| {
        let mut input = RawInput::default();
        let viewport = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        viewport.minimized = Some(true);
        if close {
            viewport.events.push(egui::ViewportEvent::Close);
        }
        let output = ui.ctx.run_logic(&input, |ctx| {
            eframe::App::logic(&mut ui.studio, ctx, &mut ui.frame)
        });
        output
            .viewport_commands
            .get(&ViewportId::ROOT)
            .cloned()
            .unwrap_or_default()
    };
    let commands = hidden_tick(true);
    assert!(commands.contains(&ViewportCommand::CancelClose));
    assert!(commands.contains(&ViewportCommand::RequestPaintWhileHidden));
    assert!(!hidden_tick(true).contains(&ViewportCommand::Close));
    let write = ui.commands.try_recv().unwrap();
    assert!(matches!(write, Command::SaveRemainder(..)));
    worker.run(write, &|e| ui.replies.send(e).unwrap()).unwrap();
    assert!(!hidden_tick(false).contains(&ViewportCommand::Close));
    let barrier = ui.commands.try_recv().unwrap();
    assert!(matches!(barrier, Command::CloseBarrier(_)));
    assert!(ui.commands.try_recv().is_err());
    worker
        .run(barrier, &|e| ui.replies.send(e).unwrap())
        .unwrap();
    assert!(hidden_tick(false).contains(&ViewportCommand::Close));
    assert_eq!(nada_core::load(&dir).unwrap().sounds.len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn window_close_stops_and_flushes_a_recording_before_closing() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    ui.commands.try_iter().for_each(drop);
    let base = ui.studio.doc.clone().unwrap();
    ui.studio.audio_capture = Some(false);
    let frame = window_frame(&mut ui, true);
    assert!(window_has(&frame, egui::ViewportCommand::CancelClose));
    assert!(!window_has(&frame, egui::ViewportCommand::Close));
    text_rect(&frame, "Opname en wijzigingen worden veilig bewaard...");
    assert!(
        ui.audio
            .try_iter()
            .any(|cmd| matches!(cmd, AudioCommand::FinishCapture))
    );
    assert!(ui.commands.try_recv().is_err());
    ui.audio_events.send(AudioEvent::CaptureEnded).unwrap();
    assert!(!window_has(
        &window_frame(&mut ui, true),
        egui::ViewportCommand::Close
    ));
    assert!(ui.commands.try_recv().is_err());
    ui.audio_events
        .send(AudioEvent::Captured(project_io::Capture {
            base: Some(base),
            track: None,
            beat: 0.,
            rate: 48_000,
            channels: 2,
            frames: vec![[0.2; 2]; 240],
        }))
        .unwrap();
    assert!(!window_has(
        &window_frame(&mut ui, false),
        egui::ViewportCommand::Close
    ));
    let record = ui.commands.try_recv().unwrap();
    worker
        .run(record, &|event| ui.replies.send(event).unwrap())
        .unwrap();
    assert!(dir.join("sounds/take-01.wav").is_file());
    assert!(!window_has(
        &window_frame(&mut ui, false),
        egui::ViewportCommand::Close
    ));
    let flush = ui.commands.try_recv().unwrap();
    worker
        .run(flush, &|event| ui.replies.send(event).unwrap())
        .unwrap();
    assert!(window_has(
        &window_frame(&mut ui, false),
        egui::ViewportCommand::Close
    ));
    assert!(
        nada_core::load(&dir)
            .unwrap()
            .sounds
            .contains_key("take-01")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn window_close_saves_held_midi_notes_before_closing() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    let doc = ui.studio.doc.clone().unwrap();
    let mut project = doc.project.clone();
    let track = model::add_track(
        &mut project,
        "Toetsen",
        Some(nada_core::project::Device {
            kind: "synth".into(),
            ..Default::default()
        }),
    );
    ui.studio.edit(&doc, project);
    run_worker_command(&mut ui, &mut worker, |cmd| matches!(cmd, Command::Edit(..)));
    ui.studio.prefs.count_in = false;
    ui.studio.select(Channel::Track(track.clone()), None);
    ui.studio.start_record_mode("notes", None);
    ui.audio_events
        .send(AudioEvent::Note(
            track.clone(),
            organism_keys::Pitch {
                note: 69,
                cents: 0.,
            },
            Some(0.8),
            0.,
        ))
        .unwrap();
    ui.audio_events
        .send(AudioEvent::Position(Position {
            beat: 1.,
            ..Default::default()
        }))
        .unwrap();
    assert!(window_has(
        &window_frame(&mut ui, true),
        egui::ViewportCommand::CancelClose
    ));
    assert!(ui.studio.take.is_none());
    run_worker_command(&mut ui, &mut worker, |cmd| {
        matches!(cmd, Command::RecordNotes(..))
    });
    let saved = nada_core::load(&dir).unwrap();
    let Clip::Notes(notes) = &saved.tracks[&track].clips[0] else {
        panic!("expected MIDI notes")
    };
    let recorded = nada_core::project::parse_tuned_notes(&notes.notes).unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].pitch, 69);
    assert_eq!(recorded[0].length_beats, 1.);
    let barrier = ui.commands.try_recv().unwrap();
    assert!(matches!(barrier, Command::CloseBarrier(_)));
    worker
        .run(barrier, &|event| ui.replies.send(event).unwrap())
        .unwrap();
    assert!(window_has(
        &window_frame(&mut ui, false),
        egui::ViewportCommand::Close
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn window_close_stays_open_when_a_pending_save_fails() {
    for event in [
        Event::Failed("Opslaan mislukt".into()),
        Event::Barrier(1, Err("Opslaan mislukt".into())),
    ] {
        let mut ui = TestUi::new();
        let saved = ui.open_empty_project();
        ui.studio.saved = Some(saved.clone());
        let mut edited = saved.project.clone();
        edited.tempo_bpm += 1.;
        ui.studio.edit(&saved, edited);
        ui.replies.send(event).unwrap();
        let requested = window_frame(&mut ui, true);
        assert!(window_has(&requested, egui::ViewportCommand::CancelClose));
        assert!(!window_has(&requested, egui::ViewportCommand::Close));
        assert!(!window_has(
            &window_frame(&mut ui, false),
            egui::ViewportCommand::Close
        ));
        assert!(ui.studio.fault);
        assert_eq!(ui.studio.status, "Opslaan mislukt");
        assert_eq!(ui.studio.doc.as_ref().unwrap().project, saved.project);
        assert!(matches!(ui.commands.try_recv(), Ok(Command::Edit(..))));
        assert!(ui.commands.try_recv().is_err());
    }
}

pub(crate) fn window_frame(ui: &mut TestUi, close: bool) -> FullOutput {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, ui.size)),
        ..Default::default()
    };
    if close {
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
    }
    let mut output = ui.ctx.run_ui(input, |root| {
        eframe::App::logic(&mut ui.studio, root.ctx(), &mut ui.frame);
        eframe::App::ui(&mut ui.studio, root, &mut ui.frame);
    });
    output.textures_delta.clear();
    output
}

pub(crate) fn window_has(output: &FullOutput, command: egui::ViewportCommand) -> bool {
    output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&command)
}

#[test]
fn a_voice_proof_preserves_queued_ui_edits_alongside_external_toml_changes() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    ui.commands.try_iter().for_each(drop);
    let original = ui.studio.doc.clone().unwrap();
    ui.studio.pending = true;
    let mut edit = original.project.clone();
    edit.field_gravity = 0.65;
    ui.studio.edit(&original, edit);
    let mut external = original.project.clone();
    external.tempo_bpm = 113.;
    std::fs::write(
        dir.join(nada_core::PROJECT_FILE),
        external.to_text().unwrap(),
    )
    .unwrap();
    worker
        .run(
            Command::RecordVoice(
                original,
                voice_mic::VoiceTarget::GuideStem,
                voice_mic::VoiceTake {
                    rate: 48_000,
                    channels: 2,
                    frames: vec![[0.2; 2]; 4800].into(),
                },
                0.,
                ui.studio.panic_generation,
            ),
            &|event| ui.replies.send(event).unwrap(),
        )
        .unwrap();
    ui.draw(vec![]);
    let next = ui
        .commands
        .try_iter()
        .find(|cmd| matches!(cmd, Command::Edit(..)))
        .expect("queued edit should reach the file worker");
    worker
        .run(next, &|event| ui.replies.send(event).unwrap())
        .unwrap();
    ui.draw(vec![]);
    let saved = nada_core::load(&dir).unwrap();
    assert_eq!(saved.tempo_bpm, 113.);
    assert_eq!(saved.field_gravity, 0.65);
    let pending = ui
        .studio
        .pending_change
        .as_ref()
        .expect("voice proof should still be available");
    let proposed = Project::parse(&pending.proposed_text).unwrap();
    assert_eq!(proposed.tempo_bpm, 113.);
    assert_eq!(proposed.field_gravity, 0.65);
    assert!(proposed.sounds.contains_key("stem"));
    assert!(dir.join("sounds/stem.wav").is_file());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_saves_restore_the_committed_document_with_or_without_a_queued_edit() {
    for barrier in [false, true] {
        for queued in [false, true] {
            let mut ui = TestUi::new();
            let saved = ui.open_empty_project();
            ui.studio.saved = Some(saved.clone());
            ui.studio.pending = queued;
            let mut project = saved.project.clone();
            project.tempo_bpm = 95.0;
            ui.studio.edit(&saved, project);
            assert_eq!(ui.studio.doc.as_ref().unwrap().project.tempo_bpm, 95.0);
            let event = if barrier {
                Event::Barrier(1, Err("save failed".into()))
            } else {
                Event::Failed("save failed".into())
            };
            ui.replies.send(event).unwrap();
            ui.studio.poll(&ui.ctx);
            assert!(Arc::ptr_eq(ui.studio.doc.as_ref().unwrap(), &saved));
            assert!(!ui.studio.queued);
        }
    }
}

pub(crate) fn text_rect(output: &FullOutput, label: &str) -> Rect {
    text_rects(output, label)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("expected visible text {label:?}"))
}

pub(crate) fn text_rects(output: &FullOutput, label: &str) -> Vec<Rect> {
    fn collect(shape: &Shape, label: &str, rects: &mut Vec<Rect>) {
        match shape {
            Shape::Text(text) if text.galley.text() == label => {
                rects.push(text.visual_bounding_rect())
            }
            Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, label, rects);
                }
            }
            _ => {}
        }
    }
    let mut rects = Vec::new();
    for shape in &output.shapes {
        collect(&shape.shape, label, &mut rects);
    }
    rects
}

#[test]
fn shift_tab_changes_the_editor_without_entering_stillness() {
    let mut ui = TestUi::new();
    ui.open_empty_project();
    ui.draw(vec![]);
    ui.draw(vec![
        UiEvent::ModifiersChanged(Modifiers::SHIFT),
        UiEvent::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        },
    ]);
    assert!(!ui.studio.stillness);
    assert!(ui.studio.editor == Editor::Notes);
}

#[test]
fn undo_dismisses_the_proposal_without_moving_project_history() {
    let (mut ui, _, dir) = moment_test_studio();
    let doc = ui.studio.doc.clone().unwrap();
    let mut proposal = doc.project.clone();
    proposal.tempo_bpm += 6.;
    ui.studio.stage_master_change(&doc, proposal, 0.).unwrap();
    ui.commands.try_iter().for_each(drop);
    let modifiers = Modifiers::COMMAND | Modifiers::CTRL;
    ui.draw(vec![
        UiEvent::ModifiersChanged(modifiers),
        UiEvent::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
    ]);
    assert_eq!(ui.studio.status, "Voorstel weggegooid");
    assert!(ui.studio.pending_change.is_none());
    assert!(
        !ui.commands
            .try_iter()
            .any(|cmd| matches!(cmd, Command::Undo(_)))
    );
    assert_eq!(
        std::fs::read_to_string(dir.join(nada_core::PROJECT_FILE)).unwrap(),
        doc.text
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reloading_a_heard_proposal_keeps_stopped_transport_stopped() {
    let (mut ui, _, dir) = moment_test_studio();
    let doc = ui.studio.doc.clone().unwrap();
    let mut proposal = doc.project.clone();
    proposal.tempo_bpm += 6.;
    ui.studio.stage_master_change(&doc, proposal, 4.).unwrap();
    ui.studio.set_transport(false);
    ui.commands.try_iter().for_each(drop);
    ui.studio.loaded(doc, false, LaunchMode::Normal);
    assert!(!ui.studio.running);
    assert!(
        ui.commands
            .try_iter()
            .all(|command| !matches!(command, Command::ListenChange(..)))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn opening_another_project_waits_for_the_current_audio_take_to_save() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    ui.commands.try_iter().for_each(drop);
    let base = ui.studio.doc.clone().unwrap();
    ui.studio.audio_capture = Some(false);
    let next = dir.join("next");
    nada_core::new_project_from_text(&next, &Project::default().to_text().unwrap()).unwrap();
    ui.studio.open_document(next.clone());
    assert!(
        ui.audio
            .try_iter()
            .any(|command| matches!(command, AudioCommand::FinishCapture))
    );
    assert!(ui.commands.try_recv().is_err());
    ui.audio_events.send(AudioEvent::CaptureEnded).unwrap();
    ui.draw(vec![]);
    assert!(ui.commands.try_recv().is_err());
    ui.audio_events
        .send(AudioEvent::Captured(project_io::Capture {
            base: Some(base),
            track: None,
            beat: 0.,
            rate: 48_000,
            channels: 2,
            frames: vec![[0.2; 2]; 240],
        }))
        .unwrap();
    ui.draw(vec![]);
    run_worker_command(
        &mut ui,
        &mut worker,
        |command| matches!(command, Command::Barrier(_, inner) if matches!(**inner, Command::Record(_))),
    );
    assert!(dir.join("sounds/take-01.wav").is_file());
    run_worker_command(
        &mut ui,
        &mut worker,
        |command| matches!(command, Command::Open(path) if path == &next),
    );
    assert_eq!(
        ui.studio.doc.as_ref().unwrap().dir,
        next.canonicalize().unwrap()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_second_vormgever_shape_uses_the_committed_piece() {
    use nada_core::arranger::{VormBoog, arrange_project};
    let mut ui = kamerband_ui();
    let doc = ui.studio.doc.clone().unwrap();
    ui.studio.offer_vormgever(&ui.ctx, VormBoog::BandOpPodium);
    let first = ui
        .studio
        .pending_change
        .as_ref()
        .unwrap()
        .proposed_text
        .clone();
    assert!(ui.studio.can_offer_vormgever(&doc));
    ui.studio
        .offer_vormgever(&ui.ctx, VormBoog::SpiraalNaarStilte);
    let change = ui.studio.pending_change.as_ref().unwrap();
    let mut expected = doc.project.clone();
    arrange_project(&mut expected, VormBoog::SpiraalNaarStilte).unwrap();
    assert_ne!(change.proposed_text, first);
    assert_eq!(change.original_text, doc.text);
    assert_eq!(Project::parse(&change.proposed_text).unwrap(), expected);
}

#[test]
fn a_master_result_after_panic_is_ready_to_compare_without_starting_playback() {
    let (mut ui, _, dir) = moment_test_studio();
    let doc = ui.studio.doc.clone().unwrap();
    let mut mastered = doc.project.clone();
    mastered.master.gain_db = -2.;
    let (send, rx) = mpsc::channel();
    ui.studio.master_job = Some(MasterJob {
        origin: ui.studio.studio_action_origin(),
        rx,
        dir: doc.dir.clone(),
        source_text: doc.text.clone(),
        source_project: doc.project.clone(),
        from_pending: false,
        title: "Je eindmix",
        beat: 0.,
        vorm: None,
    });
    ui.studio.panic_silence();
    send.send(Ok((
        Some(mastered.to_text().unwrap()),
        "Je eindmix staat klaar.".into(),
        None,
    )))
    .unwrap();
    ui.draw(vec![]);
    assert!(!ui.studio.running && !ui.studio.hear_after);
    assert!(!ui.studio.can_keep_proef());
    assert!(ui.studio.pending_change.is_some());
    assert!(
        ui.commands
            .try_iter()
            .all(|command| !matches!(command, Command::ListenChange(..)))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn notes_double_breath_grows_only_to_the_next_clip() {
    let (mut ui, _, dir) = feel_ui();
    let doc = ui.studio.doc.clone().unwrap();
    let mut project = doc.project.clone();
    let clips = &mut project.tracks.get_mut("bamboefluit").unwrap().clips;
    let mut following = clips[0].clone();
    model::set_start(&mut following, 11.);
    clips.push(following);
    ui.studio.doc = Some(Arc::new(doc.with_project(project)));
    ui.studio.editor = Editor::Notes;
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Vorm lijn").center());
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Dubbele adem").center());
    let clips = &ui.studio.doc.as_ref().unwrap().project.tracks["bamboefluit"].clips;
    assert_eq!(model::clip_range(&clips[0]), (0., 11.));
    assert_eq!(model::clip_range(&clips[1]), (11., 8.));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn playing_grounds_the_switch_until_transport_pauses_in_guide_and_stilte() {
    use crate::voice_mic::GROUND_PAUSE_HINT;

    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let doc = ui.open_empty_project();
    ui.studio.switch_main_mode(MainMode::Guide);
    ui.studio.guide_focus_from_name("opbouw", &doc);
    ui.studio.play(true);
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Grondtoon").center());
    assert_eq!(ui.studio.status, GROUND_PAUSE_HINT);
    assert!(ui.studio.running && !ui.studio.grondtoon_active());

    ui.studio.enter_stillness();
    ui.studio.status.clear();
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Grondtoon").center());
    assert_eq!(ui.studio.status, GROUND_PAUSE_HINT);
    assert!(ui.studio.running && !ui.studio.grondtoon_active());

    ui.studio.status.clear();
    ui.draw(vec![key_event(Key::D, true)]);
    ui.draw(vec![key_event(Key::D, false)]);
    assert_eq!(ui.studio.status, GROUND_PAUSE_HINT);
    assert!(ui.studio.running && !ui.studio.grondtoon_active());

    ui.studio.play(false);
    ui.draw(vec![key_event(Key::D, true)]);
    assert!(ui.studio.grondtoon_active());
}

#[test]
fn listening_whisper_opens_the_corresponding_lens_and_waits_during_live_play() {
    let mut ui = kamerband_ui();
    ui.studio.switch_main_mode(MainMode::Studio);
    ui.studio
        .select(Channel::Track("bamboefluit".into()), Some(0));
    ui.studio.running = true;
    ui.studio.position.field.predictability = 0.8;
    ui.studio.position.track_names = ["warme_bas".into(), "bamboefluit".into()].into();
    ui.studio.position.rms = vec![[0.08; 2], [0.08; 2], [0.; 2]];
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "Herinnering").is_empty());
    ui.studio.position.rms[2] = [0.08; 2];
    let frame = ui.draw(vec![]);
    let hint = text_rect(&frame, "Herinnering");
    assert!(hint.width() <= 96. && hint.height() <= 24.);
    ui.click(hint.center());
    let frame = ui.draw(vec![]);
    assert!(!text_rects(&frame, "Hoor het verschil").is_empty());
    ui.studio.info_view = false;
    ui.studio
        .live_memory
        .record_on_id(ui.studio.live_memory_now(), 60, 0., 0.8, 1);
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "Herinnering").is_empty());
    ui.studio.running = false;
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "Herinnering").is_empty());
}

#[test]
fn richting_puck_places_a_track_and_listen_rocker_stays_in_the_status_corner() {
    use nada_core::{ListenMode, SpacePreset};
    let mut ui = kamerband_ui();
    ui.studio.switch_main_mode(MainMode::Studio);
    ui.studio.view = View::Mixer;
    ui.studio.agent_nada.open = false;
    ui.draw(vec![]);
    let rect = |ui: &TestUi, id| ui.ctx.read_response(id).expect("visible control").rect;
    let channel = Channel::Track("bamboefluit".into());
    let puck = rect(&ui, egui::Id::unique(("mixer", &channel)).with("richting"));
    let rocker = egui::Id::unique("richting_listen_rocker");
    let corner = rect(&ui, rocker);
    assert_eq!(puck.size(), vec2(24., 24.));
    assert!(corner.right() > 1260. && corner.center().y > 732.);
    ui.click(puck.center());
    assert!(ui.studio.spatial_open);
    for preset in [SpacePreset::BehindShoulder, SpacePreset::LeftEar] {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, preset.label_nl()).center());
        assert_eq!(
            ui.studio.doc.as_ref().unwrap().project.tracks["bamboefluit"].space,
            Some(preset.space())
        );
    }
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Sluiten").center());
    ui.studio
        .notice("De laatste opname staat klaar om terug te luisteren. ".repeat(9));
    for mode in [ListenMode::Speakers, ListenMode::Koptelefoon] {
        ui.draw(vec![]);
        assert_eq!(rect(&ui, rocker), corner);
        ui.click(corner.center());
        assert_eq!(ui.studio.doc.as_ref().unwrap().project.listen_mode, mode);
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::SetListenMode(m) if m == mode))
        );
    }
}

#[test]
fn richting_rocker_rolls_back_the_live_mode_when_the_edit_fails() {
    let mut ui = kamerband_ui();
    let saved = ui.studio.doc.clone().unwrap();
    ui.studio.saved = Some(saved.clone());
    ui.draw(vec![]);
    let rocker = egui::Id::unique("richting_listen_rocker");
    let pos = ui.ctx.read_response(rocker).unwrap().rect.center();
    ui.click(pos);
    assert_eq!(
        ui.studio.heard_listen_mode(ui.studio.doc.as_ref().unwrap()),
        nada_core::ListenMode::Speakers
    );
    assert!(ui.audio.try_iter().any(|cmd| matches!(
        cmd,
        AudioCommand::SetListenMode(nada_core::ListenMode::Speakers)
    )));
    ui.replies
        .send(Event::Failed("Opslagconflict".into()))
        .unwrap();
    ui.draw(vec![]);
    assert_eq!(
        ui.studio.heard_listen_mode(ui.studio.doc.as_ref().unwrap()),
        saved.project.listen_mode
    );
    assert!(ui.audio.try_iter().any(|cmd| matches!(
        cmd,
        AudioCommand::SetListenMode(nada_core::ListenMode::Koptelefoon)
    )));
}

#[test]
fn richting_lens_draws_the_measured_leading_ear_and_hollow_rear_source() {
    use nada_core::{
        Engine, SpacePreset,
        live::{DeviceIdentity, Live, ProbeFamily, ProbeOwner},
    };
    let mut project = Project::parse(KAMERBAND_TRIO).unwrap();
    project.tracks.get_mut("bamboefluit").unwrap().space =
        Some(SpacePreset::BehindShoulder.space());
    let (mut live, mut stream) =
        Live::null(Engine::prepare(&project, std::path::Path::new("."), None).unwrap());
    let owner = ProbeOwner::Track(0);
    let slot = live
        .resolve_device(owner, &DeviceIdentity::Spatial)
        .unwrap();
    let tag = live.watch_probe(Some(owner), slot);
    live.play().unwrap();
    stream.render(&mut [[0.; 2]; 2048]);
    let probe = live.visual_telemetry().probe;
    assert_eq!(probe.tag, tag);
    assert_eq!(probe.family, ProbeFamily::Spatial as u8);
    assert!(probe.spatial.rear_amount > 0. && probe.spatial.ear_lead_dir < 0.);
    let ctx = Context::default();
    let mut frame = ctx.run_ui(Default::default(), |ui| {
        let housing = Rect::from_min_size(egui::pos2(16., 16.), vec2(146., 60.));
        info_view::glass::paint(ui.painter(), housing, "space", Some(&probe), true);
    });
    frame.textures_delta.clear();
    let field: Vec<_> = frame
        .shapes
        .iter()
        .filter(|s| s.clip_rect.size() == vec2(134., 37.))
        .collect();
    let pane = field.first().expect("134 by 37 spatial glass").clip_rect;
    assert!(
        field
            .iter()
            .any(|s| matches!(&s.shape, Shape::Circle(circle)
        if circle.stroke.color == NEON && circle.fill == Color32::TRANSPARENT
        && circle.center.y > pane.center().y && circle.center.x < pane.left()+37.))
    );
    assert!(field.iter().any(|s| matches!(&s.shape, Shape::Path(path)
        if path.stroke.color == egui::epaint::ColorMode::Solid(GOLD)
        && path.points.iter().all(|p| p.y < pane.center().y && p.x > pane.left()+37.))));
}

#[test]
fn agent_richting_stages_placement_and_listening_mode_together() {
    let mut ui = kamerband_ui();
    let action = nada_agent::StudioAction::parse_json(
        r#"{"space":{"track":"koor","preset":"rondom"},"listen_mode":"speakers"}"#,
    )
    .unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    let draft = ui
        .studio
        .pending_change
        .as_ref()
        .expect("Richting audition");
    let p = Project::parse(&draft.proposed_text).unwrap();
    assert_eq!(
        p.tracks["koor"].space,
        Some(nada_core::SpacePreset::AroundYou.space())
    );
    assert_eq!(p.listen_mode, nada_core::ListenMode::Speakers);
    assert_eq!(draft.original_text, KAMERBAND_TRIO);
    let rocker = egui::Id::unique("richting_listen_rocker");
    ui.studio.hear_change(false);
    ui.acknowledge_original();
    let summary = ui
        .studio
        .guide
        .proef
        .as_ref()
        .unwrap()
        .summary
        .as_ref()
        .unwrap()
        .text
        .clone();
    for (after, mode) in [
        (true, nada_core::ListenMode::Koptelefoon),
        (false, nada_core::ListenMode::Speakers),
    ] {
        ui.studio.hear_change(after);
        ui.draw(vec![]);
        let rect = ui.ctx.read_response(rocker).unwrap().rect;
        ui.click(rect.center());
        let draft = ui.studio.pending_change.as_ref().unwrap();
        let revised = Project::parse(&draft.proposed_text).unwrap();
        assert_eq!(revised.listen_mode, mode);
        assert_eq!(p.tracks["koor"].space, revised.tracks["koor"].space);
        let proof = ui.studio.guide.proef.as_ref().unwrap();
        assert!(proof.heard_before);
        assert_eq!(proof.text, draft.proposed_text);
        assert_eq!(proof.summary.as_ref().unwrap().text, summary);
        assert_eq!(ui.studio.doc.as_ref().unwrap().project.listen_mode, mode);
        ui.studio.hear_change(!after);
        assert_eq!(
            ui.studio.heard_listen_mode(ui.studio.doc.as_ref().unwrap()),
            mode
        );
    }
    ui.studio.discard_change();
    assert_eq!(
        ui.studio.doc.as_ref().unwrap().project.listen_mode,
        nada_core::ListenMode::Speakers
    );
    assert!(
        ui.studio.doc.as_ref().unwrap().project.tracks["koor"]
            .space
            .is_none()
    );
}

#[test]
fn proef_monitor_save_survives_immediate_discard_and_rolls_back_on_conflict() {
    use nada_core::{ListenMode, PROJECT_FILE};
    for conflict in [false, true] {
        let (mut ui, mut worker, dir) = moment_test_studio();
        let base = ui.studio.doc.clone().unwrap();
        let mut candidate = base.project.clone();
        candidate.tempo_bpm += 10.;
        ui.studio
            .stage_project_proef(&base, candidate, 0., None, None)
            .unwrap();
        ui.draw(vec![]);
        let rocker = ui
            .ctx
            .read_response(egui::Id::unique("richting_listen_rocker"))
            .unwrap()
            .rect;
        ui.click(rocker.center());
        let command = ui
            .commands
            .try_iter()
            .find(|c| matches!(c, Command::Edit(..)))
            .unwrap();
        if conflict {
            std::fs::write(
                dir.join(PROJECT_FILE),
                format!("{}\n# external edit\n", base.text),
            )
            .unwrap();
            let error = worker.run(command, &|_| {}).unwrap_err();
            ui.replies.send(Event::Failed(error)).unwrap();
            ui.draw(vec![]);
            assert_eq!(
                ui.studio.heard_listen_mode(ui.studio.doc.as_ref().unwrap()),
                ListenMode::Koptelefoon
            );
            assert_eq!(
                ui.studio
                    .pending_change
                    .as_ref()
                    .unwrap()
                    .diff
                    .proposed_listen_mode,
                ListenMode::Koptelefoon
            );
        } else {
            ui.studio.discard_change();
            worker
                .run(command, &|event| ui.replies.send(event).unwrap())
                .unwrap();
            ui.draw(vec![]);
            let disk =
                Project::parse(&std::fs::read_to_string(dir.join(PROJECT_FILE)).unwrap()).unwrap();
            assert_eq!(disk.listen_mode, ListenMode::Speakers);
            assert_eq!(disk.tempo_bpm, base.project.tempo_bpm);
            assert_eq!(ui.studio.doc.as_ref().unwrap().project, disk);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn keep_merges_the_musical_change_against_the_saved_monitor_setting() {
    let (mut ui, mut worker, dir) = moment_test_studio();
    let base = ui.studio.doc.clone().unwrap();
    let mut candidate = base.project.clone();
    candidate.tempo_bpm += 10.;
    ui.studio
        .stage_project_proef(&base, candidate.clone(), 0., None, None)
        .unwrap();
    ui.studio.hear_change(false);
    ui.acknowledge_original();
    ui.studio.hear_change(true);
    ui.draw(vec![]);
    let rocker = ui
        .ctx
        .read_response(egui::Id::unique("richting_listen_rocker"))
        .unwrap()
        .rect;
    ui.click(rocker.center());
    run_worker_command(&mut ui, &mut worker, |c| matches!(c, Command::Edit(..)));
    let draft = ui.studio.pending_change.as_ref().unwrap();
    assert_eq!(
        draft.original_text,
        std::fs::read_to_string(dir.join(nada_core::PROJECT_FILE)).unwrap()
    );
    assert!(
        draft
            .diff
            .summary_lines
            .iter()
            .all(|line| !line.contains("Luister via"))
    );
    ui.studio
        .keep_change(false)
        .expect("musical proposal is kept");
    candidate.listen_mode = nada_core::ListenMode::Speakers;
    assert_eq!(ui.studio.doc.as_ref().unwrap().project, candidate);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn richting_puck_and_dome_edit_the_audible_proposal() {
    use nada_core::SpacePreset;
    let mut ui = kamerband_ui();
    ui.studio.switch_main_mode(MainMode::Studio);
    ui.studio.view = View::Mixer;
    let action =
        nada_agent::StudioAction::parse_json(r#"{"space":{"track":"koor","preset":"rondom"}}"#)
            .unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    let puck = egui::Id::unique(("mixer", &Channel::Track("koor".into()))).with("richting");
    ui.draw(vec![]);
    let placed = ui.ctx.read_response(puck).unwrap();
    assert!(!placed.sense.senses_drag());
    ui.click(placed.rect.center());
    ui.draw(vec![]);
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Om je heen · 1.80 m");
    ui.click(text_rect(&frame, SpacePreset::LeftEar.label_nl()).center());
    let draft = ui.studio.pending_change.as_ref().unwrap();
    assert_eq!(
        Project::parse(&draft.proposed_text).unwrap().tracks["koor"].space,
        Some(SpacePreset::LeftEar.space())
    );
    assert!(
        ui.studio.doc.as_ref().unwrap().project.tracks["koor"]
            .space
            .is_none()
    );
    let frame = ui.draw(vec![]);
    text_rect(&frame, "Bij je linkeroor · 0.35 m");
    ui.studio.discard_change();
    let frame = ui.draw(vec![]);
    assert!(text_rects(&frame, "Bij je linkeroor · 0.35 m").is_empty());
    ui.click(text_rect(&frame, "Sluiten").center());
    ui.draw(vec![]);
    assert!(ui.ctx.read_response(puck).unwrap().sense.senses_drag());
}

#[test]
fn agent_listen_mode_alone_switches_live_without_starting_transport() {
    let mut ui = kamerband_ui();
    let action = nada_agent::StudioAction::parse_json(r#"{"listen_mode":"speakers"}"#).unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    assert!(!ui.studio.running && ui.studio.pending_change.is_none());
    assert_eq!(
        ui.studio.doc.as_ref().unwrap().project.listen_mode,
        nada_core::ListenMode::Speakers
    );
    assert!(ui.audio.try_iter().any(|cmd| matches!(
        cmd,
        AudioCommand::SetListenMode(nada_core::ListenMode::Speakers)
    )));
}

#[test]
fn agent_tijdskristal_cues_the_first_clip_it_transforms() {
    let mut ui = TestUi::new();
    let base = ui.open_empty_project();
    let text = "order=['first','chosen']\n[tracks.first.instrument]\nkind='synth'\n\
                [[tracks.first.clips]]\nkind='notes'\nstart_beats=2\nlength_beats=4\n\
                notes='1 C4 0.25 0.8'\n[tracks.chosen.instrument]\nkind='synth'\n\
                [[tracks.chosen.clips]]\nkind='notes'\nstart_beats=16\nlength_beats=4\n\
                notes='1 E4 0.25 0.8'\n\
                [[tracks.chosen.clips]]\nkind='notes'\nstart_beats=8\nlength_beats=4\n\
                notes='1 G4 0.25 0.8'";
    let doc = base.with_committed(text.into(), Project::parse(text).unwrap());
    ui.studio.doc = Some(Arc::new(doc));
    ui.studio.select(Channel::Track("first".into()), Some(0));
    let action =
        nada_agent::StudioAction::parse_json(r#"{"select_track":"chosen","orbit_rhythm":{}}"#)
            .unwrap();
    ui.studio
        .apply_studio_actions_inner(&ui.ctx, &[action], None);
    assert_eq!(ui.studio.guide.proef.as_ref().unwrap().beat, 8.);
}

#[test]
fn string_and_prism_show_their_controls_and_listening_lens_in_the_rack() {
    let mut ui = TestUi::new();
    ui.size = vec2(1280., 760.);
    let base = ui.open_empty_project();
    let project = Project::parse("order=['Snaren']\n[tracks.Snaren.instrument]\nkind='scanned'\n[[tracks.Snaren.fx]]\nname='prism'\nkind='prism'").unwrap();
    ui.studio.doc = Some(Arc::new(base.with_project(project)));
    ui.studio.switch_main_mode(MainMode::Studio);
    ui.studio.agent_nada.open = false;
    ui.studio.select(Channel::Track("Snaren".into()), None);
    ui.studio.editor = Editor::Devices;
    ui.studio.info_view = true;
    let out = ui.draw(vec![]);
    for label in [
        "Vloeibare snaar",
        "Spanning",
        "Demping",
        "Strijk",
        "Zwaarte",
        "Klankprisma",
        "Filter",
        "Waas",
        "Spreiding",
        "Mix",
    ] {
        text_rect(&out, label);
    }
    let pos = text_rect(&out, "Klankprisma").center();
    for _ in 0..3 {
        ui.draw(vec![UiEvent::PointerMoved(pos)]);
    }
    let out = ui.draw(vec![]);
    text_rect(
        &out,
        "Eén klank valt uiteen in kleuren. Ze waaieren open. Je hoort wat er altijd al in zat.",
    );
}
