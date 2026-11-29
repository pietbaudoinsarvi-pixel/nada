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
