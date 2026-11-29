use super::*;
use egui::{Color32, Event as UiEvent, FullOutput, PointerButton, Pos2, RawInput, Rect, Shape};
use std::sync::mpsc;

pub(crate) struct TestUi {
    pub ctx: Context,
    pub studio: Studio,
    pub commands: Receiver<Command>,
    pub audio: Receiver<AudioCommand>,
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
        let (audio_send, audio) = mpsc::channel();
        let mut studio =
            Studio::with_workers(icon, send, mpsc::channel().1, audio_send, mpsc::channel().1);
        studio.prefs.provider.clear();
        Self {
            ctx,
            studio,
            commands,
            audio,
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
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080., 620.))),
                events,
                ..Default::default()
            },
            |ui| eframe::App::ui(&mut self.studio, ui, &mut self.frame),
        );
        output.textures_delta.clear();
        output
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

pub(crate) fn text_rect(output: &FullOutput, label: &str) -> Rect {
    fn find(shape: &Shape, label: &str) -> Option<Rect> {
        match shape {
            Shape::Text(text) if text.galley.text() == label => Some(text.visual_bounding_rect()),
            Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|shape| find(&shape.shape, label))
        .unwrap_or_else(|| panic!("expected visible text {label:?}"))
}
