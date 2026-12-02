//! The Paint tab: draw sound as light, or drop a picture and hear it.
//!
//! The canvas lives here; the sound comes from `nada_core::spectral`. Painting is drawn at
//! once, and the sound follows on a worker thread a moment after the hand lets go.

use super::*;
use crate::dialogs::{self, LoadedImage};
use eframe::egui::{
    Align, Align2, Color32, ColorImage, CursorIcon, FontId, Layout, PointerButton, Pos2, Rect,
    Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, pos2,
};
use nada_core::{
    Frame,
    project::AudioClip,
    spectral::{
        self, BrushParams, BrushTool, EmotionalMode, ImageImportOptions, SpectralCanvas,
        SpectralHistory, SpectralPalette, SynthSettings,
    },
};
use std::{sync::mpsc, thread};

const OBSIDIAN: Color32 = Color32::from_rgb(0x11, 0x0e, 0x0b);
const MOLTEN: Color32 = Color32::from_rgb(0xd6, 0xa6, 0x56);
const CREAM: Color32 = Color32::from_rgb(0xf5, 0xef, 0xe6);
const DURATIONS: [f32; 4] = [4., 8., 16., 30.];
/// How long the sound waits after the last change before it is made again.
const SETTLE: Duration = Duration::from_millis(150);
const BOW_EVERY: Duration = Duration::from_millis(50);
const BOW_FRAMES: usize = 3072;
/// The longest stretch of a sound that opens in Paint.
const LONGEST_SOUND: f32 = 60.;
const IMAGE_SECONDS: f32 = 16.;
const REIMAGINE_HINT: &str = "Vorm deze streek om tot gestreken cello en glas…";

/// What to do with the sound as soon as the painting has been made into one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    JourneyStroke(crate::StepSnapshot),
    Play,
    Save,
    Place,
    Chimera,
    Reimagine,
}

/// A canvas opened from an image, a sound or nothing, made off the UI thread.
pub struct Opened {
    name: String,
    canvas: SpectralCanvas,
    image: Option<Arc<LoadedImage>>,
}

struct Job {
    version: u64,
    reply: mpsc::Receiver<Arc<[Frame]>>,
}

pub struct Paint {
    canvas: Option<SpectralCanvas>,
    history: SpectralHistory,
    name: String,
    image: Option<Arc<LoadedImage>>,
    duration: f32,
    contrast: f32,
    palette: SpectralPalette,
    brush: BrushParams,
    size: f32,
    synth: SynthSettings,
    texture: Option<TextureHandle>,
    dirty_texture: bool,
    /// Counts every change to what the sound is made from.
    version: u64,
    rendered: Option<(u64, Arc<[Frame]>)>,
    job: Option<Job>,
    due: Option<Instant>,
    then: Option<Then>,
    playing: bool,
    looping: bool,
    stroke: Option<(f32, f32)>,
    bowed: Option<Instant>,
    bow_blocked: bool,
    pub expanded: bool,
    opening: Option<mpsc::Receiver<Result<Opened, String>>>,
    picker: Option<dialogs::FileDialogJob>,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            canvas: None,
            history: SpectralHistory::new(),
            name: String::new(),
            image: None,
            duration: 8.,
            contrast: ImageImportOptions::default().contrast_gamma,
            palette: SpectralPalette::MoltenGold,
            brush: BrushParams::default(),
            size: 0.25,
            synth: SynthSettings::default(),
            texture: None,
            dirty_texture: false,
            version: 0,
            rendered: None,
            job: None,
            due: None,
            then: None,
            playing: false,
            looping: false,
            stroke: None,
            bowed: None,
            bow_blocked: false,
            expanded: false,
            opening: None,
            picker: None,
        }
    }
}

impl Paint {
    #[cfg(test)]
    pub(crate) fn canvas(&self) -> Option<&SpectralCanvas> {
        self.canvas.as_ref()
    }

    fn open(&mut self, opened: Opened) {
        self.duration = opened.canvas.num_frames() as f32 / spectral::RATE;
        self.name = opened.name;
        self.image = opened.image;
        if self.image.is_some() {
            self.palette = SpectralPalette::TrueColor;
        }
        self.canvas = Some(opened.canvas);
        self.history = SpectralHistory::new();
        self.playing = false;
        self.changed();
        self.due = Some(Instant::now());
    }

    pub(crate) fn blank(&mut self, seconds: f32) {
        self.open(Opened {
            name: "painting".into(),
            canvas: SpectralCanvas::blank(seconds),
            image: None,
        });
    }

    fn image_options(&self) -> ImageImportOptions {
        ImageImportOptions {
            contrast_gamma: self.contrast,
            ..ImageImportOptions::default()
        }
    }

    /// Paint the loaded picture again at the current duration and contrast, as one undo step.
    fn reimport(&mut self) {
        let options = self.image_options();
        let (Some(image), Some(canvas)) = (&self.image, &mut self.canvas) else {
            return;
        };
        self.history.snapshot(canvas);
        *canvas = from_image(image, self.duration, &options);
        self.changed();
        self.settle(Instant::now());
    }

    fn changed(&mut self) {
        self.version += 1;
        self.dirty_texture = true;
    }

    fn settle(&mut self, now: Instant) {
        self.due = Some(now + SETTLE);
    }

    fn begin_stroke(&mut self, at: (f32, f32)) {
        if let Some(canvas) = &self.canvas {
            self.history.snapshot(canvas);
            self.stroke = Some(at);
            self.paint_to(at);
        }
    }

    fn paint_to(&mut self, at: (f32, f32)) {
        let (Some(canvas), Some(from)) = (&mut self.canvas, self.stroke) else {
            return;
        };
        canvas.apply_stroke(from, at, &self.brush);
        self.stroke = Some(at);
        self.changed();
    }

    fn end_stroke(&mut self) {
        if self.stroke.take().is_some() {
            self.settle(Instant::now());
        }
    }

    fn history_step(&mut self, redo: bool) {
        let Some(canvas) = &mut self.canvas else {
            return;
        };
        let moved = if redo {
            self.history.redo(canvas)
        } else {
            self.history.undo(canvas)
        };
        if moved {
            self.duration = canvas.num_frames() as f32 / spectral::RATE;
            self.changed();
            self.settle(Instant::now());
        }
    }

    fn set_palette(&mut self, palette: SpectralPalette) {
        if self.palette != palette {
            self.palette = palette;
            self.dirty_texture = true;
        }
    }

    /// The synth settings changed: the canvas looks the same but sounds different.
    fn retune(&mut self) {
        self.version += 1;
        self.settle(Instant::now());
    }

    /// The sound of the canvas as it is now, if it has been made.
    fn ready(&self) -> Option<&Arc<[Frame]>> {
        self.rendered
            .as_ref()
            .filter(|(version, _)| *version == self.version)
            .map(|(_, frames)| frames)
    }

    fn synthesizing(&self) -> bool {
        self.job.is_some() || self.due.is_some()
    }

    fn seconds(&self) -> f32 {
        self.canvas
            .as_ref()
            .map_or(0., |c| c.num_frames() as f32 / spectral::RATE)
    }

    /// Take a finished sound if it is still current, and start the next one when due. One job
    /// runs at a time, so quick edits never pile up; a result made from an older canvas is
    /// dropped and the newest canvas is made next.
    fn poll_synthesis(&mut self, now: Instant) {
        if let Some(job) = &self.job {
            match job.reply.try_recv() {
                Ok(frames) => {
                    if job.version == self.version {
                        self.rendered = Some((job.version, frames));
                    }
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.job = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.then.is_some() && self.ready().is_none() && self.due.is_none() {
            self.due = Some(now);
        }
        if self.job.is_none() && self.due.is_some_and(|due| now >= due) {
            self.due = None;
            if self.ready().is_none()
                && let Some(canvas) = &self.canvas
            {
                let (send, reply) = mpsc::channel();
                let (canvas, settings) = (canvas.clone(), self.synth);
                thread::spawn(move || {
                    let _ = send.send(canvas.synthesize(&settings).into());
                });
                self.job = Some(Job {
                    version: self.version,
                    reply,
                });
            }
        }
    }

    /// Reupload the canvas only when it changed; an idle canvas costs nothing per frame.
    fn texture(&mut self, ctx: &Context) -> Option<egui::TextureId> {
        let canvas = self.canvas.as_ref()?;
        if self.dirty_texture || self.texture.is_none() {
            let (width, height, rgba) = canvas.render_rgba(self.palette);
            let image = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
            match &mut self.texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture =
                        Some(ctx.load_texture("paint-canvas", image, TextureOptions::LINEAR));
                }
            }
            self.dirty_texture = false;
        }
        self.texture.as_ref().map(TextureHandle::id)
    }

    /// The brush radii for a canvas drawn in `rect`: `size` sets the height, and the width
    /// follows so the brush is round on screen.
    fn fit_brush(&mut self, rect: Rect) {
        let radius_y = 0.008 + self.size * self.size * 0.2;
        self.brush.radius_y = radius_y;
        self.brush.radius_x = (radius_y * rect.height() / rect.width().max(1.)).clamp(0.002, 0.15);
    }
}

fn from_image(image: &LoadedImage, seconds: f32, options: &ImageImportOptions) -> SpectralCanvas {
    SpectralCanvas::from_rgba_image(image.width, image.height, &image.rgba, seconds, options)
}

/// Where `at` lies on the canvas drawn in `rect`: x is time from 0 to 1, y is 0 at the
/// highest frequency and 1 at the lowest. Points outside are held to the edge.
pub fn to_norm(rect: Rect, at: Pos2) -> (f32, f32) {
    let x = (at.x - rect.left()) / rect.width().max(1.);
    let y = (at.y - rect.top()) / rect.height().max(1.);
    (x.clamp(0., 1.), y.clamp(0., 1.))
}

pub fn from_norm(rect: Rect, (x, y): (f32, f32)) -> Pos2 {
    pos2(
        rect.left() + x * rect.width(),
        rect.top() + y * rect.height(),
    )
}

fn hz_text(hz: f32) -> String {
    if hz >= 1000. {
        format!("{:.1} kHz", hz / 1000.)
    } else {
        format!("{hz:.0} Hz")
    }
}

fn pan_text(pan: f32) -> String {
    let percent = (pan.abs() * 100.).round();
    if percent < 5. {
        "C".into()
    } else if pan < 0. {
        format!("L {percent:.0}%")
    } else {
        format!("R {percent:.0}%")
    }
}

/// Seconds between time labels, so a canvas shows about eight of them.
fn time_step(seconds: f32) -> f32 {
    [1., 2., 5., 10., 15.]
        .into_iter()
        .find(|step| seconds / step <= 8.)
        .unwrap_or(30.)
}

fn color(rgb: [f32; 3]) -> Color32 {
    let [r, g, b] = rgb.map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// Colours to paint with: where they sit in the stereo field, how pure, and their light.
const SWATCHES: [(&str, f32, f32, [f32; 3]); 4] = [
    ("Warm links", -0.7, 0.9, [0.93, 0.52, 0.27]),
    ("Goud midden", 0.0, 1.0, [0.84, 0.65, 0.34]),
    ("Koel rechts", 0.7, 0.9, [0.45, 0.62, 0.86]),
    ("Mist", 0.0, 0.3, [0.96, 0.94, 0.9]),
];

const TOOLS: [(&str, BrushTool, &str); 6] = [
    ("Schilder", BrushTool::Paint, "Schilder tonen"),
    (
        "Boventonen",
        BrushTool::Harmonic,
        "Schilder een toon met zijn boventonen",
    ),
    (
        "Schittering",
        BrushTool::Shimmer,
        "Voeg luchtige, glinsterende boventonen toe",
    ),
    ("Wis", BrushTool::Erase, "Haal licht en klank weg"),
    ("Veeg", BrushTool::Smear, "Veeg klank mee met je streek"),
    (
        "Buig",
        BrushTool::Warp,
        "Buig de toonhoogte langs je streek",
    ),
];

const MODES: [(&str, EmotionalMode); 4] = [
    ("Vol", EmotionalMode::Lush),
    ("Organisch", EmotionalMode::Organic),
    ("Ruimtelijk", EmotionalMode::Atmospheric),
    ("Kristalhelder", EmotionalMode::Crystalline),
];

const PALETTES: [(&str, SpectralPalette); 3] = [
    ("Goud", SpectralPalette::MoltenGold),
    ("Kleur", SpectralPalette::TrueColor),
    ("Aurora", SpectralPalette::Aurora),
];

fn pill(ui: &mut Ui, text: &str, active: bool) -> egui::Response {
    ui.add(
        Keycap::new(strong(text, 11.5).color(if active { GOLD } else { MUTED }))
            .corner_radius(10)
            .min_size(vec2(0., 22.))
            .selected(active),
    )
}

/// ⤢, drawn: the font has no such arrow.
fn expand_button(ui: &mut Ui, expanded: bool) -> egui::Response {
    let response = pill(ui, "    ", expanded);
    let (c, ink) = (
        response.rect.center(),
        if expanded { OBSIDIAN } else { CREAM },
    );
    let stroke = Stroke::new(1.4, ink);
    let (a, b) = (c + vec2(-5., 5.), c + vec2(5., -5.));
    let p = ui.painter();
    p.line_segment([a, b], stroke);
    for (tip, dx, dy) in [(a, 4., -4.), (b, -4., 4.)] {
        p.line_segment([tip, tip + vec2(dx, 0.)], stroke);
        p.line_segment([tip, tip + vec2(0., dy)], stroke);
    }
    response
}

fn slider(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> egui::Response {
    ui.label(small(name));
    ui.spacing_mut().slider_width = 64.;
    ui.add(egui::Slider::new(value, range).show_value(false))
}

impl Studio {
    /// Called every frame: brings in opened canvases, finished sounds and loop restarts.
    pub fn paint_tick(&mut self, ctx: &Context) {
        let now = Instant::now();
        if let Some(choice) = self.paint.picker.as_ref().and_then(|job| job.poll()) {
            self.paint.picker = None;
            if let Some(path) = choice {
                self.paint_image(path);
            }
        }
        if let Some(result) = self.paint.opening.as_ref().and_then(|r| r.try_recv().ok()) {
            self.paint.opening = None;
            match result {
                Ok(opened) => {
                    self.notice(format!("{} staat klaar in Paint", opened.name));
                    self.paint.open(opened);
                }
                Err(error) => {
                    self.release_audition(&AuditionOwner::Paint);
                    self.error(error);
                }
            }
        }
        self.paint.poll_synthesis(now);
        if self.paint.opening.is_none()
            && self.paint.ready().is_some()
            && let Some(then) = self.paint.then.take()
        {
            match then {
                Then::Play => self.paint_play(),
                _ => self.paint_deliver(then),
            }
        }
        if self.paint.playing
            && self.paint.looping
            && self.audition.deadline().is_some_and(|end| now >= end)
        {
            self.finish_audition(ctx);
            self.paint_play();
        }
        if self.paint.playing || self.paint.stroke.is_some() {
            ctx.request_repaint();
        } else if self.paint.synthesizing()
            || self.paint.opening.is_some()
            || self.paint.picker.is_some()
            || self.paint.then.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn paint_play(&mut self) {
        self.claim_audition(AuditionOwner::Paint);
        let Some(frames) = self
            .paint
            .ready()
            .cloned()
            .filter(|_| self.paint.opening.is_none())
        else {
            self.paint.playing = false;
            self.paint.then = Some(Then::Play);
            return;
        };
        self.audition_oneshot(AuditionOwner::Paint, frames);
        self.paint.playing = true;
    }

    pub(crate) fn clear_paint_preview(&mut self) {
        if self.paint.then == Some(Then::Play) {
            self.paint.then = None;
        }
        self.paint.playing = false;
    }

    pub(crate) fn suspend_paint_bow(&mut self) {
        self.paint.bow_blocked = true;
    }

    /// Open a PNG or JPEG in Paint; it is read and painted on a worker thread.
    pub fn paint_image(&mut self, path: std::path::PathBuf) {
        let (seconds, options) = (IMAGE_SECONDS, self.paint.image_options());
        self.release_audition(&AuditionOwner::Paint);
        self.claim_audition(AuditionOwner::Paint);
        self.paint.then = Some(Then::Play);
        self.paint_opening(move || {
            let image = dialogs::load_image_rgba(&path)?;
            Ok(Opened {
                name: image.name.clone(),
                canvas: from_image(&image, seconds, &options),
                image: Some(Arc::new(image)),
            })
        });
        self.notice("Beeld openen in Paint…");
    }

    /// Open a sound of the project in Paint, analysed on a worker thread.
    pub fn paint_sound(&mut self, doc: &Document, name: &str) {
        let Some(frames) = doc.assets.sound_frames(name) else {
            self.error(format!("{name} heeft geen audio om te bewerken."));
            return;
        };
        self.release_audition(&AuditionOwner::Paint);
        let name = name.to_owned();
        self.notice(format!("{name} openen in Paint…"));
        self.paint_opening(move || {
            let end = frames.len().min((LONGEST_SOUND * spectral::RATE) as usize);
            Ok(Opened {
                canvas: SpectralCanvas::from_audio(&frames[..end]),
                name: format!("{name}-painted"),
                image: None,
            })
        });
    }

    fn paint_opening(&mut self, open: impl FnOnce() -> Result<Opened, String> + Send + 'static) {
        let (send, reply) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(open());
        });
        self.paint.opening = Some(reply);
        self.editor = Editor::Paint;
        self.piano_focus = false;
    }

    /// Save the painted sound into the project, and place it or hand it to the sound maker.
    fn paint_deliver(&mut self, then: Then) {
        let (Some(doc), Some(frames)) = (self.doc.clone(), self.paint.ready().cloned()) else {
            return;
        };
        if let Then::JourneyStroke(stamp) = then
            && self.tutorial_entry() != Some(stamp)
        {
            return;
        }
        let note = if self.paint.image.is_some() {
            format!("Painted in Nada from the picture {}", self.paint.name)
        } else {
            "Painted in Nada".to_owned()
        };
        let saved = match dialogs::save_painted_wav_into_project(
            &doc.dir,
            &doc.project,
            &self.paint.name,
            &frames,
            Some(&note),
        ) {
            Ok(saved) => saved,
            Err(error) => return self.error(error),
        };
        let name = saved.name.clone();
        let mut project = doc.project.clone();
        project.sounds.insert(name.clone(), saved.sound);
        match then {
            Then::Place | Then::JourneyStroke(_) => {
                let track = match &self.track {
                    _ if matches!(then, Then::JourneyStroke(_))
                        && project.tracks.contains_key("vloeibare_snaar") =>
                    {
                        "vloeibare_snaar".to_owned()
                    }
                    Some(Channel::Track(track))
                        if project
                            .tracks
                            .get(track)
                            .is_some_and(|t| t.instrument.is_none()) =>
                    {
                        track.clone()
                    }
                    _ => model::add_track(&mut project, "paint", None),
                };
                let length = saved.seconds * project.tempo_bpm / 60.;
                let clips = &mut project.tracks.get_mut(&track).unwrap().clips;
                clips.push(Clip::Audio(AudioClip {
                    start_beats: self.position.beat.max(0.),
                    length_beats: length,
                    sound: name.clone(),
                    ..AudioClip::default()
                }));
                let index = clips.len() - 1;
                self.edit(&doc, project);
                self.select(Channel::Track(track.clone()), Some(index));
                if let Then::JourneyStroke(stamp) = then {
                    self.tutorial_confirm_from(Some(stamp), crate::StepGoal::PaintStroke);
                    self.paint_play();
                }
                self.notice(format!(
                    "{name} op {track} geplaatst · één stap voor Ongedaan maken"
                ));
            }
            Then::Chimera => {
                self.assign_to_chimera(&doc, project, &name);
            }
            Then::Reimagine => {
                self.edit(&doc, project);
                self.alchemy(panels::Mode::Transform, [name.clone(), String::new()]);
                self.sound.hint = Some(REIMAGINE_HINT.into());
                self.edit_sound_prompt();
                self.notice(format!(
                    "{name} bewaard · beschrijf hoe de klank mag worden"
                ));
            }
            Then::Save | Then::Play => {
                self.edit(&doc, project);
                self.notice(format!(
                    "{name} bij de klanken bewaard · één stap voor Ongedaan maken"
                ));
            }
        }
    }

    pub fn paint_panel(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        if self.editor_keys(ui.ctx()) && self.paint.canvas.is_some() {
            let redo =
                ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z));
            let undo = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
            if redo || undo {
                self.paint.history_step(redo);
            }
        }
        frame(OBSIDIAN, 12, 6).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(5., 5.);
            self.paint_actions(ui);
            if self.paint.canvas.is_some() {
                self.paint_feel(ui);
                ui.add_space(2.);
                self.paint_canvas(ui);
            } else {
                self.paint_welcome(ui, doc);
            }
        });
    }

    fn paint_actions(&mut self, ui: &mut Ui) {
        let has_canvas = self.paint.canvas.is_some();
        ui.horizontal(|ui| {
            ui.keycap_menu(strong("Nieuw", 12.).color(BONE), |ui| {
                for seconds in DURATIONS {
                    if ui.keycap(format!("Leeg canvas van {seconds:.0} s")).clicked() {
                        self.release_audition(&AuditionOwner::Paint);
                        self.paint.blank(seconds);
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Begin op een stil canvas");
            if ui
                .add_enabled(self.paint.picker.is_none(), Keycap::new("Laad beeld…"))
                .on_hover_text("Hoor een PNG of JPEG · je kunt het beeld ook hierheen slepen")
                .clicked()
            {
                self.paint_pick_image(ui.ctx());
            }
            self.voice_mic_button(
                ui, crate::voice_mic::VoiceTarget::PaintCanvas, "Zing op het canvas", "Je stem op het canvas",
                "Neem je stem op. Je hoort de opname en ziet haar spectrogram om direct te bewerken.",
            );
            if !has_canvas {
                return;
            }
            ui.separator();
            let playing = self.paint.playing || self.paint.then == Some(Then::Play);
            if crate::glyphs::icon_button(
                ui,
                if playing { crate::glyphs::Glyph::Stop } else { crate::glyphs::Glyph::Play },
                playing,
                if playing { "Stop" } else { "Speel het canvas af" },
            0.0,
)
            .clicked()
            {
                if playing {
                    self.release_audition(&AuditionOwner::Paint);
                } else {
                    self.paint_play();
                }
            }
            if pill(ui, "Loop", self.paint.looping)
                .on_hover_text(
                    "Herhaal het canvas. Je hoort bewerkingen in de volgende ronde.",
                )
                .clicked()
            {
                self.paint.looping = !self.paint.looping;
            }
            ui.separator();
            for (text, palette) in PALETTES {
                if pill(ui, text, self.paint.palette == palette).clicked() {
                    self.paint.set_palette(palette);
                }
            }
            ui.separator();
            if ui
                .add_enabled(self.paint.history.can_undo(), Keycap::new("Ongedaan"))
                .on_hover_text("Maak de laatste streek ongedaan · Ctrl+Z")
                .clicked()
            {
                self.paint.history_step(false);
            }
            if ui
                .add_enabled(self.paint.history.can_redo(), Keycap::new("Opnieuw"))
                .on_hover_text("Herstel de streek · Ctrl+Shift+Z")
                .clicked()
            {
                self.paint.history_step(true);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if expand_button(ui, self.paint.expanded)
                    .on_hover_text(if self.paint.expanded {
                        "Verklein het canvas"
                    } else {
                        "Vergroot het canvas"
                    })
                    .clicked()
                {
                    self.paint.expanded = !self.paint.expanded;
                }
                let busy = self.paint.then.is_some_and(|then| then != Then::Play);
                ui.add_enabled_ui(!busy, |ui| {
                    if ui
                        .keycap("Vorm om met AI")
                        .on_hover_text("Bewaar de klank en vorm die om in de klankmaker")
                        .clicked()
                    {
                        self.paint.then = Some(Then::Reimagine);
                    }
                    if ui
                        .add(
                            Keycap::new(strong("→ Kruisklank", 12.).color(GOLD)).accent(GOLD).selected(true),
                        )
                        .on_hover_text(
                            "Bewaar de klank en laad die in een hoek van Kruisklank om te spelen en te vervormen",
                        )
                        .clicked()
                    {
                        self.paint.then = Some(Then::Chimera);
                    }
                    if ui
                        .keycap("Zet op spoor")
                        .on_hover_text(
                            "Bewaar de klank en plaats die bij de afspeelkop op het gekozen audiospoor",
                        )
                        .clicked()
                    {
                        self.paint.then = Some(Then::Place);
                    }
                    if action(ui, "Bewaar klank", false)
                        .on_hover_text("Voeg als één stap toe aan de klanken van dit stuk")
                        .clicked()
                    {
                        self.paint.then = Some(Then::Save);
                    }
                });
                if self.paint.synthesizing() || self.paint.opening.is_some() {
                    let t = ui.input(|i| i.time) as f32;
                    let glow = 0.55 + 0.45 * (t * 4.).sin();
                    ui.label(small("Maakt klank…").color(MOLTEN.gamma_multiply(glow)));
                } else if let Some(name) = Some(&self.paint.name).filter(|n| !n.is_empty()) {
                    ui.label(label(name.to_uppercase()));
                }
            });
        });
    }

    fn paint_pick_image(&mut self, ctx: &Context) {
        let start = self.doc.as_ref().map(|doc| doc.dir.clone());
        match dialogs::pick_image_file(ctx, "Kies een beeld om te horen", start.as_deref()) {
            Ok(job) => self.paint.picker = Some(job),
            Err(_) => self.notice("Sleep een PNG of JPEG naar Nada om die te openen"),
        }
    }

    fn paint_feel(&mut self, ui: &mut Ui) {
        let paint = &mut self.paint;
        let mut retune = false;
        ui.horizontal_wrapped(|ui| {
            for (text, tool, hint) in TOOLS {
                if pill(ui, text, paint.brush.tool == tool)
                    .on_hover_text(hint)
                    .clicked()
                {
                    paint.brush.tool = tool;
                }
            }
            ui.separator();
            slider(ui, "Grootte", &mut paint.size, 0.0..=1.0);
            slider(ui, "Sterkte", &mut paint.brush.strength, 0.05..=1.0);
            for (text, pan, purity, tint) in SWATCHES {
                let active = paint.brush.tint == tint && paint.brush.pan == pan;
                let (rect, response) = ui.allocate_exact_size(vec2(16., 16.), Sense::click());
                ui.painter().circle_filled(rect.center(), 6., color(tint));
                if active {
                    ui.painter()
                        .circle_stroke(rect.center(), 8., Stroke::new(1.5, CREAM));
                }
                if response.on_hover_text(text).clicked() {
                    paint.brush.pan = pan;
                    paint.brush.purity = purity;
                    paint.brush.tint = tint;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (text, mode) in MODES {
                if pill(ui, text, paint.synth.mode == mode).clicked() && paint.synth.mode != mode {
                    paint.synth.mode = mode;
                    retune = true;
                }
            }
            ui.separator();
            retune |= slider(ui, "Warmte", &mut paint.synth.warmth, 0.0..=1.0).changed();
            retune |= slider(ui, "Schittering", &mut paint.synth.shimmer, 0.0..=1.0).changed();
            retune |= slider(ui, "Breedte", &mut paint.synth.stereo_width, 0.0..=1.5).changed();
            if paint.image.is_some() {
                ui.separator();
                let mut reimport = false;
                for seconds in DURATIONS {
                    if pill(ui, &format!("{seconds:.0}s"), paint.duration == seconds).clicked()
                        && paint.duration != seconds
                    {
                        paint.duration = seconds;
                        reimport = true;
                    }
                }
                let contrast = slider(ui, "Contrast", &mut paint.contrast, 0.6..=4.0)
                    .on_hover_text("Hoe donkerdere delen van het beeld wegsterven");
                if contrast.drag_stopped() || contrast.changed() && !contrast.dragged() {
                    reimport = true;
                }
                if reimport {
                    paint.reimport();
                }
            }
        });
        if retune {
            paint.retune();
        }
    }

    fn paint_canvas(&mut self, ui: &mut Ui) {
        let Some(texture) = self.paint.texture(ui.ctx()) else {
            return;
        };
        let size = ui.available_size() - vec2(0., 2.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(rect.expand(1.));
        painter.rect_filled(rect, 4., OBSIDIAN);
        painter.image(
            texture,
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        painter.rect_stroke(rect, 4., Stroke::new(1., SOFT_LINE), StrokeKind::Outside);
        self.paint.fit_brush(rect);
        crate::spotlight(ui, crate::SpotlightTarget::PaintCanvas, rect);

        let hover = response.hover_pos().map(|p| to_norm(rect, p));
        if response.drag_started_by(PointerButton::Primary) || response.clicked() {
            if let Some(at) = response.interact_pointer_pos() {
                self.paint.begin_stroke(to_norm(rect, at));
            }
        } else if response.dragged_by(PointerButton::Primary)
            && let Some(at) = response.interact_pointer_pos()
        {
            self.paint.paint_to(to_norm(rect, at));
        }
        if self.paint.stroke.is_some()
            && (response.drag_stopped()
                || response.clicked()
                || !ui.input(|i| i.pointer.primary_down()))
        {
            self.paint.end_stroke();
            if self.tutorial_goal() == Some(crate::StepGoal::PaintStroke)
                && let Some(stamp) = self.tutorial_input_stamp()
            {
                self.paint.then = Some(Then::JourneyStroke(stamp));
            }
        }
        let bowing = response.dragged_by(PointerButton::Secondary)
            || ui.input(|i| i.pointer.secondary_down() || i.modifiers.alt);
        if !bowing {
            self.paint.bow_blocked = false;
        }
        if bowing
            && !self.paint.bow_blocked
            && let Some((x, _)) = hover
        {
            self.paint_bow(x);
            ui.ctx().request_repaint_after(BOW_EVERY);
        }

        let (canvas, seconds) = (self.paint.canvas.as_ref().unwrap(), self.paint.seconds());
        let (min_hz, max_hz) = (canvas.min_hz(), canvas.max_hz());
        let faint = CREAM.gamma_multiply(0.38);
        let font = FontId::proportional(10.);
        for hz in [50., 150., 440., 1200., 4000., 12000.] {
            if hz < min_hz || hz > max_hz {
                continue;
            }
            let y = from_norm(rect, (0., spectral::hz_to_y_norm(hz, min_hz, max_hz))).y;
            painter.line_segment(
                [pos2(rect.left(), y), pos2(rect.left() + 5., y)],
                Stroke::new(1., faint),
            );
            painter.text(
                pos2(rect.left() + 8., y),
                Align2::LEFT_CENTER,
                hz_text(hz),
                font.clone(),
                faint,
            );
        }
        let step = time_step(seconds);
        let mut t = 0.;
        while t < seconds - step * 0.25 {
            let x = from_norm(rect, (t / seconds, 1.)).x;
            painter.line_segment(
                [pos2(x, rect.bottom() - 4.), pos2(x, rect.bottom())],
                Stroke::new(1., faint),
            );
            if t > 0. {
                painter.text(
                    pos2(x, rect.bottom() - 6.),
                    Align2::CENTER_BOTTOM,
                    format!("{t:.0}s"),
                    font.clone(),
                    faint,
                );
            }
            t += step;
        }
        if self.paint.playing
            && let Some(start) = self.audition.started()
        {
            let x = (start.elapsed().as_secs_f32() / seconds.max(0.01)).min(1.);
            let x = from_norm(rect, (x, 0.)).x;
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(6., MOLTEN.gamma_multiply(0.18)),
            );
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(1.5, MOLTEN),
            );
        }
        if let Some((x, y)) = hover {
            ui.ctx().set_cursor_icon(CursorIcon::None);
            let at = from_norm(rect, (x, y));
            if bowing {
                painter.line_segment(
                    [pos2(at.x, rect.top()), pos2(at.x, rect.bottom())],
                    Stroke::new(1., CREAM.gamma_multiply(0.8)),
                );
            } else {
                let brush = &self.paint.brush;
                let radius = vec2(
                    brush.radius_x * rect.width(),
                    brush.radius_y * rect.height(),
                );
                let ring = if brush.tool == BrushTool::Erase {
                    CREAM
                } else {
                    color(brush.tint)
                };
                let points = (0..48)
                    .map(|i| {
                        let a = i as f32 / 48. * std::f32::consts::TAU;
                        at + vec2(a.cos() * radius.x, a.sin() * radius.y)
                    })
                    .collect();
                painter.add(egui::Shape::closed_line(
                    points,
                    Stroke::new(1.2, ring.gamma_multiply(0.85)),
                ));
                painter.circle_filled(at, 1.2, CREAM);
            }
            let col = (x * (canvas.cols() - 1) as f32).round() as usize;
            let row = (y * (canvas.rows() - 1) as f32).round() as usize;
            let pan = canvas.cell(col, row).map_or(0., |cell| cell.pan);
            let readout = format!(
                "{} · {:.1}s · {}",
                hz_text(spectral::y_norm_to_hz(y, min_hz, max_hz)),
                x * seconds,
                pan_text(pan)
            );
            painter.text(
                rect.right_top() + vec2(-10., 8.),
                Align2::RIGHT_TOP,
                readout,
                FontId::proportional(11.),
                CREAM.gamma_multiply(0.75),
            );
        }
        if !self.paint.history.can_undo()
            && self.paint.image.is_none()
            && canvas.original_audio_ref().is_none()
        {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Schilder met links · strijk met rechts om te luisteren",
                FontId::proportional(13.),
                CREAM.gamma_multiply(0.3),
            );
        }
    }

    /// Draw a bow across the painting: hear the frozen slice under the pointer.
    fn paint_bow(&mut self, x: f32) {
        if self.paint.bowed.is_some_and(|at| at.elapsed() < BOW_EVERY) {
            return;
        }
        let Some(canvas) = &self.paint.canvas else {
            return;
        };
        let slice: Arc<[Frame]> = canvas
            .synthesize_slice(x, &self.paint.synth, BOW_FRAMES)
            .into();
        let now = Instant::now();
        self.paint.bowed = Some(now);
        self.audition_oneshot(AuditionOwner::Paint, slice);
        self.clear_paint_preview();
    }

    fn paint_welcome(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.add_space(14.);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(14, 0))
            .show(ui, |ui| {
                ui.label(strong("Schilder een klank", 22.).color(CREAM));
                ui.add_space(2.);
                ui.label(small(if self.paint.opening.is_some() {
                    "Openen…"
                } else {
                    "Teken met licht of sleep een foto naar Nada om die te horen."
                }));
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    if action(ui, "Nieuw leeg canvas", true).clicked() {
                        self.paint.blank(self.paint.duration);
                    }
                    if ui.keycap("Laad beeld…").clicked() {
                        self.paint_pick_image(ui.ctx());
                    }
                });
                if !doc.project.sounds.is_empty() {
                    ui.add_space(16.);
                    ui.label(label("SCHILDER OP EEN KLANK"));
                    ui.add_space(4.);
                    let mut open = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.set_max_width(620.);
                        for name in doc.project.sounds.keys().take(16) {
                            if pill(ui, name, false).clicked() {
                                open = Some(name.clone());
                            }
                        }
                    });
                    if let Some(name) = open {
                        self.paint_sound(doc, &name);
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(paint: &mut Paint) {
        let start = Instant::now();
        while paint.synthesizing() {
            assert!(start.elapsed() < Duration::from_secs(60), "synthesis hung");
            paint.poll_synthesis(Instant::now() + SETTLE);
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn energy_at(paint: &Paint, x: f32, y: f32) -> f32 {
        let canvas = paint.canvas.as_ref().unwrap();
        let col = (x * (canvas.cols() - 1) as f32).round() as usize;
        let row = (y * (canvas.rows() - 1) as f32).round() as usize;
        canvas.cell(col, row).unwrap().energy
    }

    #[test]
    fn a_blank_canvas_starts_silent_and_asks_for_its_sound() {
        let mut paint = Paint::default();
        assert!(paint.canvas.is_none() && !paint.synthesizing());
        paint.blank(4.);
        assert!((paint.seconds() - 4.).abs() < 0.01);
        assert!(paint.dirty_texture && paint.ready().is_none() && paint.synthesizing());
        assert!(!paint.history.can_undo());
        assert_eq!(energy_at(&paint, 0.5, 0.5), 0.);
    }

    #[test]
    fn an_image_opens_in_true_colour_and_glows() {
        let (width, height) = (16, 16);
        let rgba = (0..width * height)
            .flat_map(|i| [255, (i % 255) as u8, 64, 255])
            .collect();
        let image = LoadedImage {
            name: "sunset".into(),
            width,
            height,
            rgba,
        };
        let mut paint = Paint::default();
        paint.open(Opened {
            name: image.name.clone(),
            canvas: from_image(&image, 8., &paint.image_options()),
            image: Some(Arc::new(image)),
        });
        assert_eq!(paint.palette, SpectralPalette::TrueColor);
        assert_eq!(paint.name, "sunset");
        assert!(energy_at(&paint, 0.5, 0.5) > 0.);

        paint.duration = 16.;
        paint.reimport();
        assert!((paint.seconds() - 16.).abs() < 0.01);
        paint.history_step(false);
        assert!(
            (paint.seconds() - 8.).abs() < 0.01,
            "re-import is one undo step"
        );
        assert_eq!(paint.duration, 8.);
    }

    #[test]
    fn the_light_journey_keeps_the_painted_audio_under_the_strings_prism() {
        use nada_core::journey::{JourneyId, JourneyKey, JourneyLevel};
        let mut ui = crate::test_ui::TestUi::new();
        let key = JourneyKey::new(JourneyId::Licht, JourneyLevel::Diepte);
        let (dir, doc) = crate::tutorial::curriculum_tests::journey_fixture(&mut ui, key);
        let entry = ui.studio.tutorial_entry().unwrap();
        ui.studio.paint.blank(1.);
        ui.studio.paint.begin_stroke((0.2, 0.36));
        ui.studio.paint.paint_to((0.74, 0.58));
        ui.studio.paint.end_stroke();
        wait(&mut ui.studio.paint);
        ui.studio.paint_deliver(Then::JourneyStroke(entry));
        let project = &ui.studio.doc.as_ref().unwrap().project;
        let string = &project.tracks["vloeibare_snaar"];
        assert_eq!(project.order, doc.project.order);
        assert!(string.fx.iter().any(|fx| fx.kind == "prism"));
        let Some(Clip::Audio(line)) = string.clips.last() else {
            panic!("missing stroke")
        };
        assert!(dir.join(&project.sounds[&line.sound].file).is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn strokes_undo_and_redo() {
        let mut paint = Paint::default();
        paint.blank(4.);
        let version = paint.version;
        paint.begin_stroke((0.3, 0.5));
        paint.paint_to((0.7, 0.5));
        paint.end_stroke();
        assert!(paint.version > version && paint.dirty_texture);
        assert!(energy_at(&paint, 0.5, 0.5) > 0.);
        assert!(paint.history.can_undo());

        paint.history_step(false);
        assert_eq!(energy_at(&paint, 0.5, 0.5), 0.);
        assert!(paint.history.can_redo());
        paint.history_step(true);
        assert!(energy_at(&paint, 0.5, 0.5) > 0.);
    }

    #[test]
    fn palette_changes_redraw_but_keep_the_sound() {
        let mut paint = Paint::default();
        paint.blank(4.);
        paint.dirty_texture = false;
        let version = paint.version;
        paint.set_palette(SpectralPalette::Aurora);
        assert!(paint.dirty_texture);
        assert_eq!(paint.version, version);
        paint.dirty_texture = false;
        paint.set_palette(SpectralPalette::Aurora);
        assert!(!paint.dirty_texture);
    }

    #[test]
    fn a_stale_sound_is_dropped_and_the_newest_wins() {
        let mut paint = Paint::default();
        paint.blank(1.);
        paint.due = None;
        let (send, reply) = mpsc::channel();
        paint.job = Some(Job {
            version: paint.version,
            reply,
        });
        paint.begin_stroke((0.5, 0.5));
        paint.end_stroke();
        send.send(vec![[0.; 2]; 4].into()).unwrap();
        paint.poll_synthesis(Instant::now());
        assert!(paint.rendered.is_none(), "made from an older canvas");
        assert!(paint.job.is_none() && paint.due.is_some());

        paint.synth.fgla_iters = 2;
        wait(&mut paint);
        let frames = paint.ready().expect("the newest canvas is heard");
        assert_eq!(frames.len(), paint.canvas.as_ref().unwrap().num_frames());
        assert!(frames.iter().any(|f| f[0] != 0. || f[1] != 0.));

        paint.retune();
        assert!(paint.ready().is_none(), "new settings need a new sound");
    }

    #[test]
    fn only_one_synthesis_runs_at_a_time() {
        let mut paint = Paint::default();
        paint.synth.fgla_iters = 2;
        paint.blank(1.);
        paint.due = None;
        let first = paint.version;
        let (send, reply) = mpsc::channel();
        paint.job = Some(Job {
            version: first,
            reply,
        });
        let now = Instant::now();
        paint.retune();
        // While the first job is still in flight, polling past SETTLE must not replace it.
        paint.poll_synthesis(now + SETTLE + Duration::from_secs(1));
        assert_eq!(
            paint.job.as_ref().unwrap().version,
            first,
            "waits for the running job"
        );
        assert!(paint.due.is_some(), "keeps the newer render queued");
        // Completing the stale first job drops it and starts the newest version on the same poll.
        send.send(vec![[0.; 2]; 4].into()).unwrap();
        paint.poll_synthesis(now + SETTLE + Duration::from_secs(1));
        assert!(paint.rendered.is_none(), "stale job result is dropped");
        assert_eq!(
            paint.job.as_ref().map(|job| job.version),
            Some(paint.version),
            "starts the queued newer version once the first finishes"
        );
        wait(&mut paint);
        assert_eq!(paint.rendered.as_ref().unwrap().0, paint.version);
    }

    #[test]
    fn screen_points_map_to_time_and_frequency() {
        let rect = Rect::from_min_size(pos2(100., 50.), vec2(400., 200.));
        assert_eq!(to_norm(rect, rect.left_top()), (0., 0.));
        assert_eq!(to_norm(rect, rect.right_bottom()), (1., 1.));
        assert_eq!(to_norm(rect, pos2(300., 100.)), (0.5, 0.25));
        assert_eq!(to_norm(rect, pos2(0., 999.)), (0., 1.), "held to the edge");
        for at in [(0.25, 0.75), (0.9, 0.1)] {
            let back = to_norm(rect, from_norm(rect, at));
            assert!((back.0 - at.0).abs() < 1e-6 && (back.1 - at.1).abs() < 1e-6);
        }
        let canvas = SpectralCanvas::blank(4.);
        let (min, max) = (canvas.min_hz(), canvas.max_hz());
        let y = spectral::hz_to_y_norm(440., min, max);
        let at = from_norm(rect, (0., y));
        let hz = spectral::y_norm_to_hz(to_norm(rect, at).1, min, max);
        assert!((hz - 440.).abs() < 0.5);
        assert!(from_norm(rect, (0., spectral::hz_to_y_norm(4000., min, max))).y < at.y);
    }

    #[test]
    fn labels_read_well() {
        assert_eq!(hz_text(432.), "432 Hz");
        assert_eq!(hz_text(1200.), "1.2 kHz");
        assert_eq!(pan_text(0.02), "C");
        assert_eq!(pan_text(-0.4), "L 40%");
        assert_eq!(pan_text(0.2), "R 20%");
        assert_eq!(time_step(8.), 1.);
        assert_eq!(time_step(16.), 2.);
        assert_eq!(time_step(30.), 5.);
    }

    #[test]
    fn the_brush_is_round_on_screen() {
        let mut paint = Paint::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 200.));
        paint.fit_brush(rect);
        let (w, h) = (
            paint.brush.radius_x * rect.width(),
            paint.brush.radius_y * rect.height(),
        );
        assert!((w - h).abs() < 0.01);
    }
}
