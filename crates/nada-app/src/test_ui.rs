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
    frame: eframe::Frame,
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
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            },
            |ui| eframe::App::ui(&mut self.studio, ui, &mut self.frame),
        );
        output.textures_delta.clear();
        output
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
        let button = |pressed| UiEvent::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.draw(vec![UiEvent::PointerMoved(pos)]);
        self.draw(vec![button(true)]);
        self.draw(vec![button(false)])
    }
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
    for (with_track, by_click) in [(true, true), (false, false)] {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-live-memory-test",
        )
        .unwrap();
        let mut original = Project::default();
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
                .send(AudioEvent::LiveNote(at, pitch, Some(0.8)))
                .unwrap();
            ui.audio_events
                .send(AudioEvent::LiveNote(
                    at + Duration::from_millis(250),
                    pitch,
                    None,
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
        assert_eq!(notes.iter().map(|n| n.cents).collect::<Vec<_>>(), cents);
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
        "Stemming",
        "Brug-glans",
        "Draad-grens",
        "Cyclus",
        "Meetrillen",
        "Adem",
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
    ui.click(text_rect(&frame, "Analoge Dual-Synth").center());
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Bamboefluit · Bansuri / Shakuhachi").center());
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
    assert!(ui.studio.on_start());
    let commands: Vec<_> = ui.commands.try_iter().collect();
    assert!(matches!(commands.first(), Some(Command::Record(_))));
    assert!(matches!(commands.last(), Some(Command::Close)));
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
            start_beats: 0.,
            pitch: 57,
            cents: 0.,
            length_beats: 1.,
            velocity: 0.8,
        }],
        count: None,
        clip: None,
    });
    let frame = ui.draw(vec![]);
    ui.click(text_rect(&frame, "Start").center());
    assert!(ui.studio.start_requested && ui.studio.pending && ui.studio.doc.is_some());
    let Command::Edit(base, project) = ui.commands.try_recv().unwrap() else {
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
