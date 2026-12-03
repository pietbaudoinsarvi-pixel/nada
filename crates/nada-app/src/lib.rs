//! Nada's native studio. The project worker owns file access and preparation.
mod agent_nada;
mod audio;
mod audition;
mod cloud;
mod creative_preview;
pub mod dialogs;
mod display_nl;
mod e8_constellation;
mod ear;
mod field;
mod glyphs;
mod guide;
mod info_view;
mod journey_sound;
mod kweek;
mod library_ui;
pub mod live_glow;
pub mod mixer;
mod model;
mod obsidian_page;
mod organism_keys;
mod paint;
mod painting_walk;
mod panels;
mod piano;
mod pool;
mod preferences;
mod project_io;
mod rack;
mod songkits_ui;
mod sound_lab;
mod spatial_ui;
mod stillness;
#[cfg(test)]
mod test_ui;
mod theme;
mod timeline;
mod tutorial;
mod vibes;
mod visuals;
mod voice_mic;

use crate::{
    audio::{AudioCommand, Event as AudioEvent, Position},
    audition::AuditionOwner,
    model::{Channel, bar_beats},
    panels::{Dialog, SoundForm},
    preferences::Preferences,
    project_io::{Command, Document, Event, LaunchMode},
    theme::*,
    tutorial::{SpotlightTarget, StepGoal, StepSnapshot, spotlight},
};
use eframe::egui::{self, Context, Key, Modifiers, Panel, Ui, Vec2, ViewportBuilder, vec2};
use nada_agent::PendingChange;
use nada_core::{
    Project,
    listening_compass::{CompassAction, apply_compass_action},
    live_memory::LiveMemory,
    moments::{MomentBank, MomentSlot},
    nada_yoga::{AscentLevel, ShrutiResolver, TuningSystem},
    project::{Clip, Note, NoteClip},
    room_band::{DEFAULT_AMOUNT, RoomFeel, apply_kamerband},
};

fn project_ascent(project: &Project) -> AscentLevel {
    project
        .ascent
        .map(AscentLevel::from_unit)
        .or_else(|| project.raga.as_deref().and_then(AscentLevel::from_slug))
        .unwrap_or(AscentLevel::VasteGrond)
}

fn set_project_ascent(project: &mut Project, level: AscentLevel) {
    project.ascent = Some(level.unit());
    project.raga = Some(level.raga_slug().into());
}

fn reine_klank(project: &Project) -> bool {
    project
        .tuning
        .as_deref()
        .and_then(TuningSystem::from_slug)
        .is_some_and(TuningSystem::is_pure)
}
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::Range,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, Sender},
    },
    time::{Duration, Instant},
};

pub fn launch() -> Result<(), String> {
    let icon = image::load_from_memory(include_bytes!("../../../artwork/icon-3.png"))
        .map_err(|e| e.to_string())?
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mark = image::load_from_memory(include_bytes!("../../../artwork/mark-3.png"))
        .map_err(|e| e.to_string())?
        .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let window_icon = egui::IconData {
        width: 64,
        height: 64,
        rgba: icon.as_raw().clone(),
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1440., 900.])
            .with_min_inner_size([1080., 620.])
            .with_icon(window_icon),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Nada Shesha",
        options,
        Box::new(move |creation| {
            let ctx = &creation.egui_ctx;
            install(ctx);
            let mark = ctx.load_texture(
                "Nada Shesha mark",
                egui::ColorImage::from_rgba_unmultiplied([128, 128], mark.as_raw()),
                egui::TextureOptions::LINEAR,
            );
            Ok(Box::new(Studio::new(ctx, mark)))
        }),
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Editor {
    Devices,
    Notes,
    Paint,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Arrangement,
    Field,
    Mixer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureMode {
    Notes,
    Audio,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowClose {
    Waiting,
    Flushing(u64),
    Flushed,
    Ready,
}

struct CaptureNotes {
    channel: String,
    start: f64,
    count: Option<CountIn>,
    lesson: Option<StepSnapshot>,
    held: BTreeMap<(u8, u32), (f64, f64)>,
    notes: Vec<nada_core::TunedNote>,
    clip: Option<usize>,
}

struct CountIn {
    remaining: u8,
    next: Instant,
    interval: Duration,
    click: Arc<[nada_core::Frame]>,
}

/// A staged generation in flight.
struct StageJob {
    reply: Receiver<cloud::Staging>,
    cancel: Arc<AtomicBool>,
    progress: Option<nada_gen::GenerationProgress>,
    /// The tempo the takes were fitted to, if they were.
    tempo: Option<f64>,
}

enum ExportReply {
    Progress(f32),
    Done(Result<String, String>, Option<StepSnapshot>),
}

struct QueuedExport {
    settings: dialogs::ExportSettings,
    range: Option<Range<f64>>,
    from_dialog: bool,
    lesson: Option<StepSnapshot>,
}

type MixResult = (Option<String>, String, Option<[f64; 4]>);

#[derive(Clone, Copy)]
struct StudioActionOrigin {
    panic_generation: u64,
    lesson: Option<StepSnapshot>,
    agent: bool,
    preserve_selection: bool,
}

struct MasterJob {
    origin: StudioActionOrigin,
    rx: Receiver<Result<MixResult, String>>,
    dir: PathBuf,
    from_pending: bool,
    source_text: String,
    source_project: Project,
    title: &'static str,
    beat: f64,
    vorm: Option<nada_core::arranger::VormBoog>,
}

enum MixAnalysis {
    Master(nada_core::master::MasterStyle),
    Finish(nada_core::master::MasterStyle, Box<Project>),
    Balance {
        project: Box<Project>,
        text: String,
        summaries: Vec<String>,
        master: Option<nada_core::master::MasterStyle>,
        title: &'static str,
        beat: f64,
        vorm: Option<nada_core::arranger::VormBoog>,
    },
}

struct CompassJob {
    base: Arc<Document>,
    reply: Receiver<Result<(Project, String), String>>,
}

struct PostLoadActions {
    tag: u64,
    carried_draft: Option<Box<PendingChange>>,
    discard_stale_preview: bool,
    actions: Vec<nada_agent::StudioAction>,
    alt_fx: Option<String>,
    expect_reset: bool,
    origin: StudioActionOrigin,
}

fn next_barrier_tag() -> u64 {
    static NEXT_TAG: AtomicU64 = AtomicU64::new(1);
    NEXT_TAG.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MainMode {
    #[default]
    Studio,
    Guide,
    Kweek,
}

struct Studio {
    tutorial: tutorial::Tutorial,
    journey_sound: journey_sound::JourneySound,
    doc: Option<Arc<Document>>,
    moments: MomentBank,
    file: Sender<Command>,
    incoming: Receiver<Event>,
    audio: Sender<AudioCommand>,
    playback: Receiver<AudioEvent>,
    position: Position,
    visuals: visuals::Visuals,
    running: bool,
    cue: f64,
    follow: bool,
    follow_suspended: bool,
    draw_tool: bool,
    pitch_constraint: bool,
    piano_focus: bool,
    text_owned_keys: bool,
    note_length: f64,
    looping: bool,
    loop_range: Range<f64>,
    snap: bool,
    zoom: f32,
    track_height: f32,
    timeline_scroll: Vec2,
    timeline_pivot: f32,
    ruler_zoom: Option<f32>,
    hand_pan: bool,
    timeline_box: Option<egui::Pos2>,
    clips_selected: BTreeSet<(String, usize)>,
    arrange_gesture: Option<timeline::Gesture>,
    section: Option<String>,
    rename: Option<Channel>,
    piano: piano::Piano,
    paint: paint::Paint,
    note_clipboard: Vec<nada_core::TunedNote>,
    track: Option<Channel>,
    clip: Option<usize>,
    editor: Editor,
    knob: Option<rack::KnobDrag>,
    rack_drag: Option<rack::RackDrag>,
    deep_open: BTreeSet<String>,
    deep_scroll: Option<String>,
    automation: Vec<(Channel, String)>,
    show_tide: bool,
    tide_drag: Option<usize>,
    automation_drag: Option<timeline::AutomationDrag>,
    fade_drag: Option<timeline::FadeDrag>,
    track_drag: Option<Channel>,
    drop_zone: Option<timeline::DropZone>,
    sounds_open: bool,
    library: library_ui::LibraryState,
    sound: SoundForm,
    stage_job: Option<StageJob>,
    staged: Vec<project_io::Staged>,
    audition: audition::AuditionCoordinator,
    prefs: Preferences,
    pub info_view: bool,
    hover_info: Option<info_view::HoverInfo>,
    last_hover_info: Option<info_view::HoverInfo>,
    rack_comparison: Option<rack::RackComparison>,
    rack_probe_target: Option<(Channel, Option<usize>)>,
    probe_requested: Option<(Channel, nada_core::live::DeviceIdentity)>,
    pub organism_keys: bool,
    wheel_light: Option<(f64, Instant)>,
    live_memory: LiveMemory,
    live_memory_epoch: Instant,
    obsidian: obsidian_page::ObsidianState,
    voice_mic: voice_mic::VoiceMicState,
    agent_nada: agent_nada::AgentNada,
    devices: Option<nada_core::live::Devices>,
    input_channels: Option<Result<u16, String>>,
    midi_ports: Vec<String>,
    api_keys: Option<dialogs::ApiKeysPanelState>,
    settings: bool,
    export: Option<dialogs::ExportDialogState>,
    export_job: Option<Receiver<ExportReply>>,
    pending_exports_after_master: VecDeque<QueuedExport>,
    master_job: Option<MasterJob>,
    compass_job: Option<CompassJob>,
    pulse: bool,
    metronome: bool,
    sent_metronome: Option<Option<f64>>,
    monitoring: bool,
    view: View,
    spatial_open: bool,
    spatial_drag: Option<(String, nada_core::project::TrackSpace)>,
    field: field::FieldState,
    main_mode: MainMode,
    start_requested: bool,
    project_replacement: Option<Command>,
    capture_save: Option<u64>,
    voice_proof_waiting: Option<project_io::VoiceProposal>,
    closing: Option<WindowClose>,
    logic_ran: bool,
    kweek: kweek::Kweek,
    ear: ear::Ear,
    guide: guide::GuideState,
    sound_lab: sound_lab::SoundLab,
    studio_sound_lab: bool,
    pending_post_load_actions: Option<PostLoadActions>,
    pending_record: Option<(String, StudioActionOrigin)>,
    songkits_open: bool,
    songkits: songkits_ui::SongKitsState,
    stillness: bool,
    remainder: Option<(u64, bool, Option<StepSnapshot>, Option<u64>)>,
    threshold: stillness::Threshold,
    stillness_state: stillness::StillnessState,
    shortcuts_open: bool,
    shortcuts_focus: Option<egui::Id>,
    meters: mixer::MixerMeterState,
    meter_clock: Instant,
    pending_change: Option<Box<PendingChange>>,
    proposal_document: Option<Arc<Document>>,
    proposal_graph: Option<Arc<nada_core::live::ProposalToken>>,
    proposal_starts_transport: bool,
    live_agent_draft: Option<agent_nada::LiveAgentDraft>,
    live_glow: live_glow::LiveGlow,
    hear_after: bool,
    panic_generation: u64,
    keep_conflict: Option<String>,
    capture_started: Option<Instant>,
    capture_lesson: Option<StepSnapshot>,
    /// An edit made while the previous one is still saving; saved as soon as that one lands.
    queued: bool,
    saved: Option<Arc<Document>>,
    selection_before_rename: Option<(Option<Channel>, Option<usize>)>,
    dialog: Option<Dialog>,
    icon: egui::TextureHandle,
    held_keys: BTreeSet<u8>,
    take: Option<CaptureNotes>,
    waiting_note_takes: VecDeque<(Arc<Document>, model::RecordedNotes)>,
    armed: Option<String>,
    audio_progress: Option<(String, f64, f64)>,
    tap: Option<Instant>,
    capture_mode: CaptureMode,
    audio_capture: Option<bool>,
    status: String,
    fault: bool,
    pending: bool,
    pending_refreshes: usize,
    preview_at: Option<Instant>,
}

impl Studio {
    fn new(ctx: &Context, icon: egui::TextureHandle) -> Self {
        let (file, requests) = std::sync::mpsc::channel();
        let (audio, playback) = audio::spawn(ctx.clone(), file.clone());
        let incoming = project_io::spawn(ctx.clone(), audio.clone(), requests);
        Self::with_workers(icon, file, incoming, audio, playback)
    }

    fn with_workers(
        icon: egui::TextureHandle,
        file: Sender<Command>,
        incoming: Receiver<Event>,
        audio: Sender<AudioCommand>,
        playback: Receiver<AudioEvent>,
    ) -> Self {
        Self {
            tutorial: Default::default(),
            journey_sound: Default::default(),
            doc: None,
            moments: MomentBank::default(),
            file,
            incoming,
            audio,
            playback,
            position: Position::default(),
            visuals: visuals::Visuals::default(),
            running: false,
            cue: 0.,
            follow: false,
            follow_suspended: false,
            draw_tool: false,
            pitch_constraint: false,
            piano_focus: false,
            text_owned_keys: false,
            note_length: 0.5,
            looping: false,
            loop_range: 0. ..16.,
            snap: false,
            zoom: 49.,
            track_height: 47.,
            timeline_scroll: Vec2::ZERO,
            timeline_pivot: 0.,
            ruler_zoom: None,
            hand_pan: false,
            timeline_box: None,
            clips_selected: BTreeSet::new(),
            arrange_gesture: None,
            section: None,
            rename: None,
            piano: piano::Piano::default(),
            paint: paint::Paint::default(),
            note_clipboard: Vec::new(),
            track: None,
            clip: None,
            editor: Editor::Devices,
            knob: None,
            rack_drag: None,
            deep_open: BTreeSet::new(),
            deep_scroll: None,
            automation: Vec::new(),
            show_tide: false,
            tide_drag: None,
            automation_drag: None,
            fade_drag: None,
            track_drag: None,
            drop_zone: None,
            sounds_open: false,
            library: Default::default(),
            sound: SoundForm::default(),
            stage_job: None,
            staged: Vec::new(),
            audition: Default::default(),
            prefs: Preferences::default(),
            info_view: true,
            hover_info: None,
            last_hover_info: None,
            rack_comparison: None,
            rack_probe_target: None,
            probe_requested: None,
            organism_keys: false,
            wheel_light: None,
            live_memory: LiveMemory::new(),
            live_memory_epoch: Instant::now(),
            obsidian: obsidian_page::ObsidianState::default(),
            voice_mic: voice_mic::VoiceMicState::default(),
            agent_nada: agent_nada::AgentNada::default(),
            devices: None,
            input_channels: None,
            midi_ports: Vec::new(),
            api_keys: None,
            settings: false,
            export: None,
            export_job: None,
            pending_exports_after_master: VecDeque::new(),
            master_job: None,
            compass_job: None,
            pulse: false,
            metronome: false,
            sent_metronome: None,
            monitoring: false,
            view: View::Arrangement,
            spatial_open: false,
            spatial_drag: None,
            field: field::FieldState::default(),
            main_mode: MainMode::Studio,
            start_requested: false,
            project_replacement: None,
            capture_save: None,
            voice_proof_waiting: None,
            closing: None,
            logic_ran: false,
            kweek: kweek::Kweek::default(),
            ear: ear::Ear::default(),
            guide: guide::GuideState::default(),
            sound_lab: Default::default(),
            studio_sound_lab: false,
            pending_post_load_actions: None,
            pending_record: None,
            songkits_open: false,
            songkits: songkits_ui::SongKitsState::default(),
            stillness: false,
            remainder: None,
            threshold: Default::default(),
            stillness_state: stillness::StillnessState::default(),
            shortcuts_open: false,
            shortcuts_focus: None,
            meters: mixer::MixerMeterState::default(),
            meter_clock: Instant::now(),
            pending_change: None,
            proposal_document: None,
            proposal_graph: None,
            proposal_starts_transport: false,
            live_agent_draft: None,
            live_glow: Default::default(),
            hear_after: true,
            panic_generation: 0,
            keep_conflict: None,
            capture_started: None,
            capture_lesson: None,
            queued: false,
            saved: None,
            selection_before_rename: None,
            dialog: None,
            icon,
            held_keys: BTreeSet::new(),
            take: None,
            waiting_note_takes: VecDeque::new(),
            armed: None,
            audio_progress: None,
            tap: None,
            capture_mode: CaptureMode::Notes,
            audio_capture: None,
            status: String::new(),
            fault: false,
            pending: false,
            pending_refreshes: 0,
            preview_at: None,
        }
    }

    fn loaded(&mut self, doc: Arc<Document>, reset: bool, mode: LaunchMode) {
        if reset {
            self.invalidate_proposal_graph();
            self.drop_live_preview_for_load();
            self.live_glow.clear();
        }
        self.probe_requested = None;
        let request = self.visuals.new_probe_request();
        self.audio(AudioCommand::WatchProbe(request, None));
        if !reset
            && let (Some(previous), Some(change)) = (&self.saved, &self.pending_change)
            && previous.project.listen_mode != doc.project.listen_mode
            && change.diff.proposed_listen_mode == doc.project.listen_mode
            && let Err(error) = self.set_proef_monitor(doc.project.listen_mode, true)
        {
            self.error(error);
        }
        self.saved = Some(doc.clone());
        if reset
            || self.track.as_ref().is_some_and(|track| {
                track.track(&doc.project).is_some() || track.bus(&doc.project).is_some()
            })
        {
            self.selection_before_rename = None;
        }
        if !reset
            && self
                .doc
                .as_ref()
                .is_some_and(|current| current.project.plan != doc.project.plan)
        {
            self.guide.selected_step = None;
            self.guide.detour = None;
        }
        if reset {
            self.spatial_open = false;
            self.spatial_drag = None;
            self.cancel_remainder();
            self.moments = MomentBank::load(&doc.dir);
            self.reset_live_memory();
            self.start_requested = false;
            self.project_replacement = None;
            self.capture_save = None;
            self.voice_document_reset();
            self.replace_audition_project();
            self.reset_guide_modules();
            self.close_sound_lab();
            self.studio_sound_lab = false;
            if self.main_mode == MainMode::Kweek
                && matches!(
                    mode,
                    LaunchMode::Chimera | LaunchMode::Paint | LaunchMode::Void
                )
            {
                self.main_mode = MainMode::Studio;
            }
            self.reset_kweek_document(mode == LaunchMode::Kweek);
            self.reset_start_audio();
            self.wheel_light = None;
            self.last_hover_info = None;
            self.rack_probe_target = None;
            self.pending_refreshes = 0;
            self.pending_record = None;
            if self
                .pending_post_load_actions
                .as_ref()
                .is_some_and(|p| !p.expect_reset)
                && let Some(stale) = self.pending_post_load_actions.take()
                && let Some(draft) = stale.carried_draft
            {
                draft.discard();
            }
            self.cancel_stage();
            self.staged.clear();
            self.discard_change();
            self.queued = false;
            self.sound.error = None;
            if mode == LaunchMode::Normal {
                self.load_agent_chat(&doc.dir);
            } else if self.doc.is_none() {
                self.save_agent_chat(&doc.dir);
            } else {
                self.reset_agent_chat();
            }
            self.export = None;
            self.held_keys.clear();
            self.take = None;
            self.armed = None;
            self.audio_progress = None;
            self.audio_capture = None;
            self.running = false;
            self.cue = 0.;
            self.follow_suspended = false;
            self.piano_focus = false;
            self.looping = false;
            self.position = Position::default();
            self.loop_range = 0. ..doc.end.max(bar_beats(&doc.project));
            self.track = doc.project.order.first().cloned().map(Channel::Track);
            self.clip = self
                .track
                .as_ref()
                .and_then(|track| track.track(&doc.project))
                .filter(|track| !track.clips.is_empty())
                .map(|_| 0);
            self.section = None;
            self.clips_selected.clear();
            self.automation.clear();
            self.deep_open.clear();
            self.deep_scroll = None;
            self.view = View::Arrangement;
            self.field = field::FieldState::default();
            self.pending_exports_after_master.clear();
            self.master_job = None;
            self.compass_job = None;
            self.show_tide = false;
            self.guide = guide::GuideState::default();
            self.songkits_open = false;
            self.songkits.slots.clear();
            self.songkits.own_sound_dna = None;
            self.songkits.last_message = None;
            self.piano = piano::Piano::default();
            self.editor = Editor::Devices;
            self.timeline_scroll = Vec2::ZERO;
            self.zoom = 49.;
            self.prefs.recent.retain(|path| path != &doc.dir);
            self.prefs.recent.insert(0, doc.dir.clone());
            self.prefs.recent.truncate(8);
            self.send(Command::SavePreferences(self.prefs.clone()));
            match mode {
                LaunchMode::Chimera => {
                    self.pulse = false;
                    self.snap = false;
                    self.editor = Editor::Devices;
                    self.notice(
                        "Kruisklank staat klaar · luister met Spatie en schuif over het klankveld om de klank te vormen",
                    );
                }
                LaunchMode::Showcase(
                    kind @ (nada_core::nada_yoga::ShowcaseKind::Nachtbrons
                    | nada_core::nada_yoga::ShowcaseKind::MondInDeZak),
                ) => {
                    self.main_mode = MainMode::Studio;
                    self.pulse = true;
                    self.snap = false;
                    self.looping = true;
                    self.set_loop();
                    if kind == nada_core::nada_yoga::ShowcaseKind::Nachtbrons {
                        self.editor = Editor::Notes;
                        self.piano.fit_phrase();
                    } else if let Some(name) = doc.project.order.iter().find(|name| {
                        doc.project.tracks[*name]
                            .instrument
                            .as_ref()
                            .is_some_and(|d| d.kind == "kala")
                    }) {
                        self.select(Channel::Track(name.clone()), None);
                    }
                    self.play(true);
                    self.notice(format!("{} speelt · Spatie om te pauzeren", kind.title()));
                }
                LaunchMode::Showcase(_) | LaunchMode::Journey(_) => {
                    self.main_mode = MainMode::Studio;
                    self.pulse = false;
                    self.snap = false;
                    self.notice(format!("{} · Spatie om te luisteren", title(&doc)));
                }
                LaunchMode::Paint => {
                    self.pulse = false;
                    self.snap = false;
                    self.editor = Editor::Paint;
                    self.paint.blank(8.);
                    self.notice("Teken met licht of laad een beeld om het te horen");
                }
                LaunchMode::Void => {
                    self.pulse = false;
                    self.snap = false;
                    self.editor = Editor::Devices;
                    self.notice("Leeg stuk geopend");
                }
                LaunchMode::StoryGuide | LaunchMode::StoryStudio => {
                    self.main_mode = match mode {
                        LaunchMode::StoryGuide => MainMode::Guide,
                        _ => MainMode::Studio,
                    };
                    self.pulse = false;
                    self.snap = false;
                    self.guide.crafter.spec = self.obsidian.crafted_spec();
                    if mode == LaunchMode::StoryStudio
                        && let Some(image) = self.obsidian.pending_image.take()
                    {
                        self.editor = Editor::Paint;
                        self.paint_image(image);
                    }
                    self.notice("Je stuk staat klaar");
                }
                LaunchMode::Normal | LaunchMode::New | LaunchMode::Kweek => {
                    self.notice(format!("{} geopend", title(&doc)));
                }
            }
        } else if let Some(track) = self
            .track
            .as_ref()
            .filter(|_| self.selection_before_rename.is_none())
        {
            if track.track(&doc.project).is_none() && track.bus(&doc.project).is_none() {
                self.track = doc.project.order.first().cloned().map(Channel::Track);
                self.clip = None;
            } else if self.clip.is_some_and(|index| {
                track
                    .track(&doc.project)
                    .is_none_or(|t| index >= t.clips.len())
            }) {
                self.clip = None;
            }
        }
        if self
            .section
            .as_ref()
            .is_some_and(|name| !doc.project.sections.contains_key(name))
        {
            self.section = None;
        }
        if !self.pending {
            self.arrange_gesture = None;
            self.knob = None;
            self.rack_drag = None;
            self.piano.cancel();
            self.automation_drag = None;
            self.fade_drag = None;
        }
        self.clips_selected.retain(|(name, index)| {
            doc.project
                .tracks
                .get(name)
                .is_some_and(|t| *index < t.clips.len())
        });
        self.automation.retain(|(channel, _)| {
            channel.track(&doc.project).is_some() || channel.bus(&doc.project).is_some()
        });
        if self.pending_refreshes > 0 {
            self.pending_refreshes -= 1;
        } else {
            self.pending = false;
        }
        // Edits made while the last one saved: save them on top of what just landed.
        let queued = (!self.pending && std::mem::take(&mut self.queued))
            .then(|| self.doc.as_ref().map(|d| d.project.clone()))
            .flatten()
            .filter(|project| !reset && *project != doc.project);
        if !self.pending {
            self.kweek_project_loaded(&doc);
            self.doc = Some(doc.clone());
        }
        if let Some(project) = queued {
            self.edit(&doc, project);
        }
        if !self.pending {
            self.sync_moment_selection();
        }
        if self.pending_change.is_some() && self.hear_after {
            self.restore_heard_project();
        }
        self.audio(AudioCommand::OrganismProject(Some(doc.clone())));
        self.send_selected_track();
        if reset {
            self.tutorial_loaded(&doc, mode);
        }
        if reset && mode == LaunchMode::StoryGuide {
            self.open_agent_nada();
        }
        if !self.pending
            && let Some((rec, origin)) = self.pending_record.take()
            && origin.panic_generation == self.panic_generation
        {
            self.start_record_mode(&rec, origin.lesson);
        }
    }

    fn recorded(
        &mut self,
        doc: Arc<Document>,
        destination: project_io::RecordingDestination,
        optimistic: Option<Box<Project>>,
    ) {
        use project_io::RecordingDestination;
        if self.doc.as_ref().is_none_or(|open| open.dir != doc.dir) {
            return;
        }
        let conflict = self.merge_recording_edit(&doc, optimistic.as_deref());
        self.loaded(doc.clone(), false, LaunchMode::Normal);
        match destination {
            RecordingDestination::Track => {}
            RecordingDestination::Notes { track, recovered } => {
                self.notice(if recovered {
                    format!("Je opnamespoor is weg. Je noten staan op {track}.")
                } else {
                    format!("Je notenopname staat op {track}.")
                });
            }
            RecordingDestination::Sketch(name) => {
                self.sound.sources[0] = name;
                self.sound.mode = panels::Mode::Sketch;
                self.sound.composer = true;
            }
            RecordingDestination::Voice(target, name, phrase) => {
                self.voice_saved(target, &doc.dir, name, phrase);
            }
            RecordingDestination::MissingTrack(path) => {
                self.notice(format!(
                    "Je opnamespoor is weg. Je opname staat bij Klanken en is bewaard in {}",
                    path.display()
                ));
            }
        }
        if conflict {
            self.error("Je opname is bewaard. Je andere wijziging raakte dezelfde plek. Pas die nog eens toe.");
        }
    }

    fn merge_recording_edit(&mut self, doc: &Document, optimistic: Option<&Project>) -> bool {
        let Some(edit) = self.doc.as_ref().filter(|_| self.queued) else {
            return false;
        };
        // The queued change was made against what the musician saw while saving.
        let merged = (|| {
            let base = match optimistic {
                Some(project) => project.to_text().ok()?,
                None => Project::parse(&edit.text).ok()?.to_text().ok()?,
            };
            let ours = edit.project.to_text().ok()?;
            let theirs = doc.project.to_text().ok()?;
            let text = nada_agent::merge_project_text(&base, &ours, &theirs)?;
            Project::parse(&text).ok()
        })();
        if let Some(project) = merged {
            self.doc = Some(Arc::new(doc.with_project(project)));
            false
        } else {
            self.queued = false;
            true
        }
    }

    fn finish_voice_proof(&mut self) {
        if self.pending || self.queued {
            return;
        }
        let Some(project_io::VoiceProposal {
            mut change,
            name,
            beat,
            panic_generation,
            path,
        }) = self.voice_proof_waiting.take()
        else {
            return;
        };
        // A Guide take can already be on the file worker when the close arrives.
        // Register that WAV without applying its proposed arrangement.
        if self.closing.is_some() {
            let result = (|| -> Result<(), String> {
                let doc = self
                    .doc
                    .clone()
                    .filter(|d| d.dir == change.dir)
                    .ok_or("Het stuk is gewisseld tijdens de opname.")?;
                let sound = Project::parse(&change.proposed_text)?
                    .sounds
                    .remove(&name)
                    .ok_or("De stemopname ontbreekt in het voorstel.")?;
                let mut project = doc.project.clone();
                let name = model::unique(&name, |s| project.sounds.contains_key(s));
                project.sounds.insert(name, sound);
                self.file
                    .send(Command::Edit(doc.clone(), Box::new(project.clone())))
                    .map_err(|e| e.to_string())?;
                self.doc = Some(Arc::new(doc.with_project(project)));
                self.pending = true;
                Ok(())
            })();
            if let Err(error) = result {
                self.error(format!(
                    "Je stemopname is bewaard in {}. {error}",
                    path.display()
                ));
            }
            return;
        }
        let result = (|| {
            if let Some(doc) = self.doc.as_ref().filter(|doc| doc.dir == change.dir) {
                change.rebase_onto_text(&doc.text, false)?;
            }
            self.install_project_proef(
                change,
                beat,
                self.guide.active_module.clone(),
                None,
                panic_generation == self.panic_generation,
            )
        })();
        match result {
            Ok(()) => {
                self.tutorial_proof_ready(self.capture_lesson, "Stemopname");
                self.guide.voice_sound = Some(name);
                let question_waiting = self.return_waiting_prompt_to_composer();
                if !self.fault {
                    self.notice(if question_waiting {
                        "Je stemopname staat klaar in PROEF. Je vraag staat klaar bij Agent Nada."
                    } else {
                        "Je stemopname staat klaar in PROEF."
                    });
                }
            }
            Err(error) => self.error(format!(
                "Je stemopname is bewaard in {}. {error}",
                path.display()
            )),
        }
    }

    fn poll_file(&mut self, ctx: &Context) {
        while let Ok(event) = self.incoming.try_recv() {
            match event {
                Event::LiveAgentPreviewFailed(current) => {
                    self.live_agent_preview_failed(&current);
                }
                Event::EarPair(token, result) => self.play_ear_pair(token, result),
                Event::EarBands(tag, bands) => self.receive_ear_bands(tag, bands),
                Event::EarPrepared(token, result) => self.ear_prepared(token, result),
                Event::EarInstalled(token, result) => self.ear_installed(token, result),
                Event::Loaded(doc, reset, mode) if reset || self.doc.is_some() => {
                    self.loaded(doc, reset, mode);
                }
                Event::Loaded(..) => {}
                Event::JourneyResumeUnavailable(key) => self.tutorial_resume_unavailable(key),
                Event::RemainderFailed(tag, error) => {
                    if self.remainder.is_some_and(|(pending, ..)| pending == tag) {
                        self.cancel_remainder();
                        self.error(error);
                    }
                }
                Event::Remainder { tag, kept, name } => {
                    if let Some((_, in_temple, lesson, _)) =
                        self.remainder.filter(|(pending, ..)| *pending == tag)
                    {
                        self.remainder = None;
                        if in_temple {
                            self.stillness_state.capture_result(kept);
                            if kept {
                                self.tutorial_confirm_from(lesson, StepGoal::Shesha);
                            }
                        }
                        if !kept {
                            self.notice("De laatste 4 seconden waren stil.");
                        } else if !in_temple && !self.stillness {
                            self.library_for_project_sounds();
                            self.notice(format!(
                                "Naklank bewaard als {name} voor Paint of Kruisklank"
                            ));
                        }
                    }
                }
                Event::RemainderProposed(tag, source, mut change) => {
                    if let Some((_, in_temple, lesson, generation)) =
                        self.remainder.filter(|(pending, ..)| *pending == tag)
                    {
                        self.remainder = None;
                        if self.doc.as_ref().is_some_and(|doc| {
                            doc.dir == change.dir && doc.text == change.original_text
                        }) && self.live_agent_draft.is_none()
                            && self.pending_change.as_ref().map(|old| &old.proposed_text)
                                == source.as_ref()
                        {
                            if let Some(old) = self.pending_change.take() {
                                change.original_text.clone_from(&old.original_text);
                                change.diff = nada_agent::ProjectDiff::between(
                                    &change.original_text,
                                    &change.proposed_text,
                                );
                                change.wrote_full_project = old.wrote_full_project;
                                Self::revise_proof(
                                    &mut self.guide.proef,
                                    &old.proposed_text,
                                    &change.proposed_text,
                                );
                                old.discard_transferring(&mut change);
                            }
                            self.pending_change = Some(change);
                            self.announce_proef_at(
                                "Naklank",
                                "De laatste vier seconden vormen een klank voor Paint of Kruisklank."
                                    .into(),
                                self.cue,
                                !in_temple && generation == Some(self.panic_generation),
                                lesson,
                                None,
                            );
                            continue;
                        }
                        self.notice("Je stuk is intussen gewijzigd. Vang je naklank opnieuw.");
                    }
                    change.discard();
                }
                Event::Barrier(tag, res) if self.closing == Some(WindowClose::Flushing(tag)) => {
                    match res {
                        Ok(()) => self.closing = Some(WindowClose::Flushed),
                        Err(error) => self.error(error),
                    }
                }
                Event::Barrier(tag, res) if self.capture_save == Some(tag) => {
                    self.capture_save = None;
                    if let Err(error) = res {
                        self.cancel_project_replacement();
                        self.error(error);
                    }
                }
                Event::Barrier(tag, res) => match res {
                    Ok(()) => {
                        if self
                            .pending_post_load_actions
                            .as_ref()
                            .is_some_and(|p| p.tag == tag)
                            && let Some(post) = self.pending_post_load_actions.take()
                        {
                            let mut restored_draft = false;
                            if let Some(mut draft) = post.carried_draft {
                                if let Some(doc) = self.doc.clone() {
                                    match draft.rebase_onto_loaded_doc(&doc.dir, &doc.text) {
                                        Ok(()) => {
                                            if let Some(old) = self.pending_change.take() {
                                                old.discard_transferring(&mut draft);
                                            }
                                            self.pending_change = Some(draft);
                                            self.keep_conflict = None;
                                            self.autoplay_change(
                                                post.origin.panic_generation
                                                    == self.panic_generation,
                                            );
                                            restored_draft = true;
                                        }
                                        Err(err) => {
                                            draft.discard();
                                            self.error(err);
                                        }
                                    }
                                } else {
                                    draft.discard();
                                }
                            } else if post.discard_stale_preview {
                                self.discard_change();
                            }
                            if !post.actions.is_empty() || post.alt_fx.is_some() {
                                self.apply_studio_actions_with_origin(
                                    ctx,
                                    &post.actions,
                                    post.alt_fx.as_deref(),
                                    restored_draft,
                                    post.origin,
                                );
                            }
                        }
                    }
                    Err(error) => {
                        self.error(error);
                        self.doc = self.saved.clone();
                        self.queued = false;
                        if self.pending_refreshes > 0 {
                            self.pending_refreshes -= 1;
                        } else {
                            self.pending = false;
                        }
                        if self
                            .pending_post_load_actions
                            .as_ref()
                            .is_some_and(|p| p.tag == tag)
                            && let Some(post) = self.pending_post_load_actions.take()
                        {
                            if post.expect_reset {
                                self.start_create_failed();
                            }
                            // Even when Undo/Redo/NewVoid failed (e.g. `nothing to undo` at the
                            // first revision), preserve the same turn's carried draft (and its
                            // generated WAVs!) against the still-open document rather than losing work!
                            let mut restored_draft = false;
                            if let Some(mut draft) = post.carried_draft {
                                if let Some(doc) = self.doc.clone() {
                                    match draft.rebase_onto_loaded_doc(&doc.dir, &doc.text) {
                                        Ok(()) => {
                                            if let Some(old) = self.pending_change.take() {
                                                old.discard_transferring(&mut draft);
                                            }
                                            self.pending_change = Some(draft);
                                            self.keep_conflict = None;
                                            self.autoplay_change(
                                                post.origin.panic_generation
                                                    == self.panic_generation,
                                            );
                                            restored_draft = true;
                                        }
                                        Err(err) => {
                                            draft.discard();
                                            self.error(err);
                                        }
                                    }
                                } else {
                                    draft.discard();
                                }
                            } else if self.pending_change.is_some() {
                                // `Command::Barrier` restored the committed engine on error;
                                // re-sync the audio engine to match the retained preview's Before/After state!
                                if post.origin.panic_generation == self.panic_generation {
                                    self.hear_change(self.hear_after);
                                }
                            }
                            if !post.expect_reset
                                && (!post.actions.is_empty() || post.alt_fx.is_some())
                            {
                                self.apply_studio_actions_with_origin(
                                    ctx,
                                    &post.actions,
                                    post.alt_fx.as_deref(),
                                    restored_draft,
                                    post.origin,
                                );
                            }
                        }
                    }
                },
                Event::Status(text) => {
                    self.notice(text);
                    if self.pending_refreshes > 0 {
                        self.pending_refreshes -= 1;
                    } else {
                        self.pending = false;
                    }
                }
                Event::Failed(text) => {
                    self.cancel_project_replacement();
                    self.start_create_failed();
                    self.guide.crafter.keep = None;
                    self.error(text);
                    if let (Some(edit), Some(saved), Some(draft)) =
                        (&self.doc, &self.saved, &self.pending_change)
                        && edit.project.listen_mode != saved.project.listen_mode
                        && draft.diff.proposed_listen_mode == edit.project.listen_mode
                    {
                        let mode = saved.project.listen_mode;
                        if let Err(error) = self.set_proef_monitor(mode, true) {
                            self.error(error);
                        }
                    }
                    self.doc = self.saved.clone();
                    if let Some(doc) = self.saved.clone() {
                        self.audio(AudioCommand::SetListenMode(self.heard_listen_mode(&doc)));
                        let exists = |track: &Channel| {
                            track.track(&doc.project).is_some() || track.bus(&doc.project).is_some()
                        };
                        let previous = self.selection_before_rename.take();
                        if self.track.as_ref().is_some_and(|track| !exists(track)) {
                            let (track, clip) = previous
                                .filter(|(track, _)| track.as_ref().is_some_and(exists))
                                .unwrap_or_else(|| {
                                    (doc.project.order.first().cloned().map(Channel::Track), None)
                                });
                            self.clip = None;
                            self.clips_selected.clear();
                            self.track = None;
                            if let Some(track) = track {
                                let clip = clip.filter(|&index| {
                                    track
                                        .track(&doc.project)
                                        .is_some_and(|part| index < part.clips.len())
                                });
                                self.select(track, clip);
                            } else {
                                self.send_selected_track();
                            }
                        }
                    }
                    self.sync_moment_selection();
                    self.queued = false;
                    if self.pending_refreshes > 0 {
                        self.pending_refreshes -= 1;
                    } else {
                        self.pending = false;
                        self.pending_record = None;
                    }
                }
                Event::Kept(path, name) => {
                    self.release_audition(&AuditionOwner::staging(&path));
                    self.staged.retain(|take| take.path != path);
                    if self.guide.crafter.keep.as_ref() == Some(&path) {
                        self.guide.crafter.keep = None;
                        self.guide.crafter.attach(name.clone());
                    }
                    self.notice(format!("{name} bewaard · sleep de klank naar de tijdlijn"));
                }
                Event::RecordingBase(doc) => {
                    // The save is still running. A failed save can restore this external revision.
                    if self.doc.as_ref().is_some_and(|open| open.dir == doc.dir) {
                        self.saved = Some(doc);
                    }
                }
                Event::Recorded(doc, destination, optimistic) => {
                    self.recorded(doc, destination, optimistic)
                }
                Event::VoiceProposed(proof) => {
                    self.pending = false;
                    self.start_requested = false;
                    self.cancel_project_replacement();
                    // This take proposes a layer instead of committing it. Replay queued
                    // edits against the disk revision the take was actually saved beside.
                    if let Some(base) = self.saved.clone().filter(|doc| {
                        doc.dir == proof.change.dir && doc.text == proof.change.original_text
                    }) {
                        let conflict = self.merge_recording_edit(&base, None);
                        self.loaded(base, false, LaunchMode::Normal);
                        if conflict {
                            self.error("Je opname is bewaard. Je andere wijziging raakte dezelfde plek. Pas die nog eens toe.");
                        }
                    }
                    self.voice_proof_waiting = Some(proof);
                }
                Event::CraftSound(name) => self.guide.crafter.attach(name),
                Event::JourneyStrike(result) => match result {
                    Ok(record) => self.journey_strike_saved(record),
                    Err(error) => self.error(error),
                },
                Event::Preferences(prefs) => {
                    ctx.global_style_mut(|s| {
                        s.animation_time = theme::animation_time(prefs.reduced_motion)
                    });
                    self.audio(AudioCommand::Setup(prefs.clone()));
                    self.info_view = prefs.info_view;
                    self.organism_keys = prefs.organism_keys;
                    self.audio(AudioCommand::OrganismKeys(self.organism_keys));
                    self.prefs = prefs;
                    self.sync_agent_provider();
                }
            }
        }
    }

    fn poll_audio(&mut self, ctx: &Context) {
        while let Ok(event) = self.playback.try_recv() {
            match event {
                AudioEvent::Position(position) => {
                    self.tutorial_position(&position);
                    self.position = position;
                }
                AudioEvent::OriginalHeard(tag) => {
                    self.tutorial_heard_after(tag);
                    if let Some((proof, change)) =
                        self.guide.proef.as_mut().zip(self.pending_change.as_ref())
                        && proof.text == change.proposed_text
                        && proof.listening_before == Some((tag, self.panic_generation))
                    {
                        proof.heard_before = true;
                        proof.listening_before = None;
                        self.finish_heard_tutorial_proof(tag);
                    }
                }
                AudioEvent::GlimpseFinished(token) => {
                    self.journey_preview_finished(token);
                    self.ear_finished(token);
                }
                AudioEvent::GlimpseMissing {
                    token,
                    channel,
                    fx_index,
                    device,
                    heard,
                } => self.ear_missing(token, channel, fx_index, device, heard),
                AudioEvent::ProbeArmed(request, tag, bridges) => {
                    self.visuals.probe_armed(request, tag, bridges)
                }
                AudioEvent::Visual(mailbox) => {
                    if let Some(visual) = mailbox.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        self.visuals.ingest(visual);
                    }
                }
                AudioEvent::JourneyGlass(entry) => {
                    if self.tutorial_entry() == Some(entry) {
                        self.journey_sound.glass_struck = true;
                    }
                }
                AudioEvent::JourneyHeard(entry, goal) => self.journey_heard(entry, goal),
                AudioEvent::Note(channel, pitch, value, beat) => {
                    self.record_event(&channel, pitch, value, beat)
                }
                AudioEvent::LiveNote(at, pitch, value, note_id) => {
                    if self.doc.is_some()
                        && !self.start_requested
                        && let Some(since) = at.checked_duration_since(self.live_memory_epoch)
                    {
                        let time_s = since.as_secs_f64();
                        if let Some(velocity) = value {
                            self.tutorial_midi_on(at);
                            self.live_memory.record_on_id(
                                time_s,
                                pitch.note,
                                pitch.cents,
                                velocity,
                                note_id,
                            );
                        } else {
                            self.live_memory.record_off_id(time_s, pitch.note, note_id);
                        }
                    }
                }
                AudioEvent::Light(dir, light) => {
                    if self.doc.as_ref().is_some_and(|doc| doc.dir == dir) {
                        self.wheel_light = Some((light, Instant::now()));
                    }
                }
                AudioEvent::Devices(devices, midi) => {
                    self.devices = Some(devices);
                    self.midi_ports = midi;
                }
                AudioEvent::InputChannels(device, channels) => {
                    if self.prefs.input == device {
                        self.input_channels = Some(channels);
                    }
                }
                AudioEvent::Info(text) => self.notice(text),
                AudioEvent::RetrySilent(text) => {
                    self.notice(format!("Audio output: {text}. Using null output."));
                    self.send(Command::RestartAudio);
                }
                AudioEvent::Error(text) => self.error(text),
                AudioEvent::Capturing => {
                    if self.audio_capture == Some(false)
                        && self.project_replacement.is_none()
                        && !self.start_requested
                    {
                        self.running = true;
                    }
                    if !self.voice_mic.busy() {
                        self.capture_started = Some(Instant::now());
                        self.notice("Opnemen…");
                    }
                }
                AudioEvent::CaptureProgress(track, start, length) => {
                    self.audio_progress = Some((track, start, length));
                }
                AudioEvent::CaptureEnded | AudioEvent::CaptureFailed(_) => {
                    self.capture_started = None;
                    if let AudioEvent::CaptureFailed(message) = event {
                        self.audio_progress = None;
                        self.audio_capture = None;
                        self.voice_capture_failed(message);
                    }
                }
                AudioEvent::Captured(take) => {
                    if take.base.is_none() {
                        self.voice_captured(take, ctx);
                    } else {
                        self.audio_progress = None;
                        self.audio_capture = None;
                        self.tutorial_confirm_from(self.capture_lesson, StepGoal::Voice);
                        let tag = next_barrier_tag();
                        let command = Command::Barrier(tag, Box::new(Command::Record(take)));
                        if self.file.send(command).is_ok() {
                            self.capture_save = Some(tag);
                        } else {
                            self.error("Je opname kon niet worden bewaard.");
                        }
                    }
                }
                AudioEvent::Remainder(tag, frames) => {
                    if let Some((_, _, _, generation)) =
                        self.remainder.filter(|(pending, ..)| *pending == tag)
                        && let Some(base) = self.doc.clone()
                    {
                        let command = if generation.is_some() {
                            Command::ProposeRemainder(
                                tag,
                                base,
                                self.pending_change
                                    .as_ref()
                                    .map(|old| old.proposed_text.clone()),
                                frames,
                            )
                        } else {
                            Command::SaveRemainder(tag, base, frames)
                        };
                        if self.file.send(command).is_err() {
                            self.cancel_remainder();
                            self.error("De naklank kon niet worden bewaard.");
                        }
                    }
                }
            }
        }
    }

    fn poll(&mut self, ctx: &Context) {
        self.poll_file(ctx);
        self.poll_audio(ctx);
        self.finish_voice_proof();
        self.flush_note_take();
        self.poll_stage();
        self.poll_export(ctx);
        self.poll_agent_nada(ctx);
        self.poll_compass();
        let master_wait = self.master_job.as_ref().is_some_and(|job| {
            self.is_recording_any() || (!job.from_pending && (self.pending || self.queued))
        });
        if master_wait {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if let Some(job) = &self.master_job
            && let Ok(result) = job.rx.try_recv()
        {
            let job_dir = job.dir.clone();
            let from_pending = job.from_pending;
            let source_text = job.source_text.clone();
            let source_project = job.source_project.clone();
            let (title, beat, origin, vorm) = (job.title, job.beat, job.origin, job.vorm);
            let autoplay = origin.panic_generation == self.panic_generation;
            self.master_job = None;
            match result {
                Ok((None, summary, _)) => {
                    self.notice(summary);
                    self.drain_queued_exports(ctx);
                }
                Ok((Some(proposed_text), summary, bands)) => {
                    if let Some(doc) = self.doc.clone()
                        && doc.dir == job_dir
                    {
                        let base = if from_pending {
                            if self
                                .pending_change
                                .as_ref()
                                .is_some_and(|old| old.proposed_text == source_text)
                            {
                                let old = self.pending_change.take().unwrap();
                                Self::revise_proof(
                                    &mut self.guide.proef,
                                    &source_text,
                                    &proposed_text,
                                );
                                Some((old.original_text, old.generated_files))
                            } else if self.pending_change.is_none() && doc.project == source_project
                            {
                                Some((doc.text.clone(), Vec::new()))
                            } else {
                                None
                            }
                        } else if self.pending_change.is_none() && doc.project == source_project {
                            Some((doc.text.clone(), Vec::new()))
                        } else {
                            None
                        };
                        if let Some((original_text, generated_files)) = base {
                            let diff =
                                nada_agent::ProjectDiff::between(&original_text, &proposed_text);
                            let change = PendingChange {
                                dir: job_dir,
                                original_text,
                                proposed_text,
                                generated_files,
                                diff,
                                wrote_full_project: false,
                            };
                            self.pending_change = Some(Box::new(change));
                            self.announce_proef_at(
                                title,
                                summary,
                                beat,
                                autoplay,
                                origin.lesson,
                                vorm,
                            );
                            if origin.agent {
                                self.confirm_fresh_agent_proof(origin.lesson, Some(&source_text));
                            }
                            if let Some(summary) =
                                self.guide.proef.as_mut().and_then(|p| p.summary.as_mut())
                            {
                                summary.band_deltas = bands;
                            }
                            self.drain_queued_exports(ctx);
                        } else {
                            self.pending_exports_after_master.clear();
                            self.notice(format!(
                                "Je stuk is intussen gewijzigd. Start {title} opnieuw."
                            ));
                        }
                    } else {
                        self.pending_exports_after_master.clear();
                    }
                }
                Err(error) => {
                    self.pending_exports_after_master.clear();
                    self.error(error);
                }
            }
        }
    }

    fn drain_queued_exports(&mut self, ctx: &Context) {
        while self.master_job.is_none() && self.export_job.is_none() {
            let Some(request) = self.pending_exports_after_master.pop_front() else {
                break;
            };
            self.start_export_with_range_from(
                ctx,
                request.settings,
                request.range,
                request.from_dialog,
                request.lesson,
            );
        }
    }

    fn run_ai_master(
        &mut self,
        ctx: &Context,
        doc: &Arc<Document>,
        style: nada_core::master::MasterStyle,
    ) -> bool {
        self.run_mix_analysis(
            ctx,
            doc,
            MixAnalysis::Master(style),
            self.studio_action_origin(),
        )
    }

    fn run_mix_analysis(
        &mut self,
        ctx: &Context,
        doc: &Arc<Document>,
        analysis: MixAnalysis,
        origin: StudioActionOrigin,
    ) -> bool {
        if self.master_job.is_some() {
            self.notice("Je mix wordt al beluisterd.");
            return false;
        }
        let (title, beat, progress) = match &analysis {
            MixAnalysis::Master(style) => (
                "AI Master",
                0.,
                format!("AI Master beluistert je mix ({})…", style.label()),
            ),
            MixAnalysis::Finish(style, _) => (
                "Je eindmix",
                0.,
                format!("Je eindmix afstemmen ({})…", style.label()),
            ),
            MixAnalysis::Balance {
                title,
                beat,
                master,
                ..
            } => (
                *title,
                *beat,
                if master.is_some() {
                    "Klankbalans en AI Master beluisteren je mix…".into()
                } else {
                    "Klankbalans beluistert je mix…".into()
                },
            ),
        };
        let (source_project, from_pending, source_text) = if let Some(change) = &self.pending_change
        {
            if matches!(analysis, MixAnalysis::Master(_) | MixAnalysis::Finish(..))
                && !self.hear_after
                && origin.panic_generation == self.panic_generation
            {
                self.notice(format!(
                    "Kies Voorstel in PROEF om {title} op je voorstel te gebruiken."
                ));
                return false;
            }
            match Project::parse(&change.proposed_text) {
                Ok(proj) => (proj, true, change.proposed_text.clone()),
                Err(err) => {
                    self.error(err);
                    return false;
                }
            }
        } else {
            (doc.project.clone(), false, doc.text.clone())
        };
        let dir = doc.dir.clone();
        let vorm = match &analysis {
            MixAnalysis::Balance { vorm, .. } => *vorm,
            _ => None,
        };
        let repaint = ctx.clone();
        let (send, recv) = std::sync::mpsc::channel();
        self.master_job = Some(MasterJob {
            origin,
            rx: recv,
            dir: dir.clone(),
            from_pending,
            source_text: source_text.clone(),
            source_project: source_project.clone(),
            title,
            beat,
            vorm,
        });
        self.notice(progress);
        std::thread::spawn(move || {
            let outcome = match analysis {
                MixAnalysis::Master(style) => {
                    nada_core::master::auto_master(&source_project, &dir, style).and_then(
                        |(mastered, report)| {
                            Ok((Some(mastered.to_text()?), report.summary(), None))
                        },
                    )
                }
                MixAnalysis::Finish(style, mut project) => {
                    nada_core::arranger::finish_for_sharing(&mut project, &dir, style).and_then(
                        |report| {
                            let before = Project::parse(&source_text)?;
                            let proposed =
                                project_io::edited_project_text(&source_text, &before, &project)?;
                            Ok((Some(proposed), report.summary_nl, None))
                        },
                    )
                }
                MixAnalysis::Balance {
                    mut project,
                    text,
                    mut summaries,
                    master,
                    ..
                } => {
                    nada_core::mix_breath::apply_mix_breath(&mut project, &dir).and_then(|report| {
                        let bands = if master.is_none() {
                            report.band_deltas_db()
                        } else {
                            None
                        };
                        summaries.push(report.summary_nl());
                        if let Some(style) = master {
                            let (mastered, report) =
                                nada_core::master::auto_master(&project, &dir, style)?;
                            *project = mastered;
                            summaries.push(report.summary());
                        }
                        let before = Project::parse(&text)?;
                        let proposed = (before != *project)
                            .then(|| project_io::edited_project_text(&text, &before, &project))
                            .transpose()?;
                        Ok((proposed, summaries.join(" "), bands))
                    })
                }
            };
            let _ = send.send(outcome);
            repaint.request_repaint();
        });
        true
    }

    fn finish_agent_outcome(
        &mut self,
        ctx: &Context,
        outcome: nada_agent::Outcome,
        origin: StudioActionOrigin,
    ) {
        let panic_generation = origin.panic_generation;
        let autoplay = panic_generation == self.panic_generation;
        let had_actions = !outcome.studio_actions.is_empty();
        if let Some(message) = self.agent_nada.messages.last_mut() {
            message.answer = outcome.answer;
            message.result = if outcome.committed {
                "Bewaard als één stap".into()
            } else if outcome.pending.is_some() {
                "Voorstel klaar om te beluisteren".into()
            } else if had_actions {
                "Bediening aangepast".into()
            } else {
                "".into()
            };
        }
        if outcome.committed {
            self.send_refresh_if_worker_stale();
        }
        let turn_created_pending = outcome.pending.is_some();
        let mut actions = outcome.studio_actions;
        if self.pending_change.is_some()
            && let Some(decision) = actions
                .iter_mut()
                .filter_map(|action| action.preview_decision.take())
                .last()
        {
            match decision.as_str() {
                "discard" if !turn_created_pending => {
                    self.discard_change();
                    self.notice("Voorstel weggegooid");
                }
                "before" if autoplay => self.hear_change(false),
                "after" if autoplay => self.hear_change(true),
                _ => {}
            }
        }
        if let Some(mut change) = outcome.pending {
            if let (Ok(before), Ok(after)) = (
                Project::parse(
                    self.pending_change
                        .as_ref()
                        .map_or(change.original_text.as_str(), |old| {
                            old.proposed_text.as_str()
                        }),
                ),
                Project::parse(&change.proposed_text),
            ) && before.plan != after.plan
            {
                self.guide.selected_step = None;
                self.guide.detour = None;
            }
            if let Some(old) = self.pending_change.take() {
                Self::revise_proof(
                    &mut self.guide.proef,
                    &old.proposed_text,
                    &change.proposed_text,
                );
                old.discard_transferring(&mut change);
            }
            self.pending_change = Some(change);
            self.keep_conflict = None;
            self.autoplay_change(autoplay);
        }
        if had_actions {
            self.apply_studio_actions_with_origin(
                ctx,
                &actions,
                None,
                turn_created_pending,
                origin,
            );
        }
    }

    /// What the musician is looking at, in words the assistant can resolve "this" against.
    fn studio_project_context(&self, p: &Project) -> nada_agent::StudioContext {
        let selected_device = if self.editor == Editor::Devices {
            self.track
                .as_ref()
                .and_then(|track| track.track(p))
                .and_then(|track| track.instrument.as_ref())
                .map(|device| {
                    nada_core::devices::spec(&device.kind)
                        .map_or_else(|| device.kind.clone(), |spec| spec.name.to_owned())
                })
        } else {
            None
        };
        let beats = |b: f64| (b * 1000.).round() / 1000.;
        nada_agent::StudioContext {
            journey: self.tutorial_context().map(|(id, step, question)| {
                nada_agent::JourneyContext {
                    journey_key: id,
                    step_id: self.tutorial_step_id().unwrap_or("reflection").into(),
                    step: step + 1,
                    instruction_nl: self.tutorial_instruction().unwrap_or(question).into(),
                    open_question_nl: question.into(),
                }
            }),
            unsaved_sketch: false,
            selected_device,
            selected_track: self.track.as_ref().map(|t| t.name().to_owned()),
            selected_clips: self
                .clips_selected
                .iter()
                .filter_map(|(track, i)| {
                    let clip = p.tracks.get(track)?.clips.get(*i)?;
                    let (start, length) = model::clip_range(clip);
                    let what = match clip {
                        Clip::Audio(a) => format!("audio clip of sound {}", a.sound),
                        Clip::Notes(_) => "note clip".into(),
                    };
                    Some(format!(
                        "{track} clip {i}: {what}, beats {} to {}",
                        beats(start),
                        beats(start + length)
                    ))
                })
                .collect(),
            selected_section: self.section.clone(),
            loop_range: self
                .looping
                .then(|| (beats(self.loop_range.start), beats(self.loop_range.end))),
            playhead_beats: Some(beats(self.position.beat)),
            free_mode: !self.pulse,
            armed_track: self.armed.clone(),
            guided_mode: self.main_mode == MainMode::Guide,
            view: Some(
                if self.main_mode == MainMode::Kweek {
                    "kweek"
                } else {
                    match self.view {
                        View::Arrangement => "arrangement",
                        View::Field => "field",
                        View::Mixer => "mixer",
                    }
                }
                .into(),
            ),
            mentor_level: Some(self.mentor_level().label().into()),
            guide_step: self.guide_current_step_label(),
            plan: p.plan.clone(),
            tuning: p.tuning.clone(),
            raga: p.raga.clone(),
            ascent: p.ascent,
            tanpura_active: p.tanpura.as_ref().is_some_and(|t| t.enabled),
            playing: self.running,
            stillness: self.stillness,
            ..Default::default()
        }
    }

    fn studio_action_origin(&self) -> StudioActionOrigin {
        StudioActionOrigin {
            panic_generation: self.panic_generation,
            lesson: self.tutorial_entry(),
            agent: false,
            preserve_selection: false,
        }
    }

    /// Execute live DAW interface, transport, mode, workflow, mastering, and export actions
    /// requested by the assistant via `control_studio`.
    fn apply_studio_actions_inner(
        &mut self,
        ctx: &Context,
        actions: &[nada_agent::StudioAction],
        offline_alt_fx: Option<&str>,
    ) {
        self.apply_studio_actions_with_origin(
            ctx,
            actions,
            offline_alt_fx,
            false,
            self.studio_action_origin(),
        );
    }

    fn apply_studio_actions_with_origin(
        &mut self,
        ctx: &Context,
        actions: &[nada_agent::StudioAction],
        offline_alt_fx: Option<&str>,
        turn_created_pending: bool,
        origin: StudioActionOrigin,
    ) {
        let panic_generation = origin.panic_generation;
        let autoplay = panic_generation == self.panic_generation;
        // When `new_project`, `undo`, or `redo` appears in the turn, run that worker command FIRST
        // behind an exact `Command::Barrier(tag, ...)` and defer any remaining actions/mutations/drafts
        // onto `pending_post_load_actions` so neither an unrelated in-flight `Import` nor stale `doc`
        // can race or drop the follow-up!
        if let Some((idx, kind)) = actions.iter().enumerate().find_map(|(i, a)| {
            if a.new_project == Some(true) {
                Some((i, "new"))
            } else if a.undo == Some(true) {
                Some((i, "undo"))
            } else if a.redo == Some(true) {
                Some((i, "redo"))
            } else {
                None
            }
        }) {
            if kind == "new" {
                if self.start_requested
                    || self.project_replacement.is_some()
                    || self.obsidian.creating
                {
                    return;
                }
            } else if self.doc.is_none() {
                return;
            }
            let mut stripped: Vec<nada_agent::StudioAction> = actions.to_vec();
            match kind {
                "new" => stripped[idx].new_project = None,
                "undo" => stripped[idx].undo = None,
                _ => stripped[idx].redo = None,
            }
            let mut discard_stale_preview = false;
            let carried_draft = if turn_created_pending {
                self.pending_change.take()
            } else {
                if kind != "new" && self.pending_change.is_some() {
                    discard_stale_preview = true;
                }
                None
            };
            let has_action_followup = offline_alt_fx.is_some()
                || stripped
                    .iter()
                    .any(|a| *a != nada_agent::StudioAction::default());
            if !has_action_followup {
                stripped.clear();
            }
            let tag = next_barrier_tag();
            if kind == "new"
                || has_action_followup
                || carried_draft.is_some()
                || discard_stale_preview
            {
                self.pending_post_load_actions = Some(PostLoadActions {
                    tag,
                    carried_draft,
                    discard_stale_preview,
                    actions: stripped,
                    alt_fx: offline_alt_fx.map(str::to_owned),
                    expect_reset: kind == "new",
                    origin,
                });
            } else {
                self.pending_post_load_actions = None;
            }
            if kind == "new" {
                self.replace_document(Command::Barrier(tag, Box::new(Command::NewVoid)));
            } else {
                if self.pending {
                    self.pending_refreshes += 1;
                } else {
                    self.pending = true;
                }
                self.send(Command::Barrier(
                    tag,
                    Box::new(Command::Undo(kind == "redo")),
                ));
            }
            return;
        }
        // Accumulate ALL project-mutating actions across the entire turn onto ONE working Project
        // so combining Zielen + Percussion + Whole Song + Auto-Weave + Alternating FX never
        // overwrites an earlier edit and lands as a single undo step!
        enum DeferredPostOp {
            SelectTrack(String),
            ArmTrack(String),
            ShowAutomation(String, bool),
            LoopSection(String),
            LoopExplicit(Option<f64>, Option<f64>),
            LoopEnabled(bool),
            Seek(f64),
            Transport(String),
            Record(String),
        }
        let mut working_project: Option<Project> = None;
        let mut working_notices: Vec<String> = Vec::new();
        let mut working_select: Option<String> = None;
        let room_band = actions
            .iter()
            .rev()
            .find_map(|action| action.room_band.as_deref());
        let mut deferred_post_ops: Vec<DeferredPostOp> = Vec::new();
        let mut deferred_module = None;
        let mut deferred_master: Option<nada_core::master::MasterStyle> = None;
        let mut deferred_export: Option<(String, Option<String>, Option<String>)> = None;

        for action in actions {
            if let Some(masters) = &action.masters {
                self.agent_nada.set_masters(masters);
            }
            if let Some(plan) = &action.plan {
                if let Some(doc) = self.doc.clone() {
                    if !turn_created_pending {
                        let project =
                            working_project.get_or_insert_with(|| self.studio_action_project(&doc));
                        install_guide_plan(project, plan);
                    }
                    self.guide.selected_step = None;
                    self.guide.detour = None;
                } else if self.on_start() {
                    self.set_start_plan(plan);
                }
            }
            if let Some(sound) = &action.sound
                && self.on_start()
            {
                self.apply_start_sound(sound);
            }
            if let Some(decision) = &action.preview_decision {
                match decision.as_str() {
                    "discard" if !turn_created_pending => {
                        self.discard_change();
                        self.notice("Voorstel van Agent Nada weggegooid");
                    }
                    "before" if autoplay => self.hear_change(false),
                    "after" if autoplay => self.hear_change(true),
                    _ => {}
                }
            }
            if let Some(mode) = &action.mode {
                match mode.as_str() {
                    "guide" => self.switch_main_mode(MainMode::Guide),
                    "studio" => self.switch_main_mode(MainMode::Studio),
                    "kweek" => self.switch_main_mode(MainMode::Kweek),
                    _ => {}
                }
            }
            if let Some(view) = &action.view {
                self.stop_all_auditions();
                if !matches!(action.mode.as_deref(), Some("guide" | "kweek")) {
                    self.switch_main_mode(MainMode::Studio);
                }
                self.view = match view.as_str() {
                    "field" => View::Field,
                    "mixer" => View::Mixer,
                    _ => View::Arrangement,
                };
            }
            if action.editor.as_deref() == Some("conversation") {
                self.open_agent_nada();
            } else if let Some(editor) = &action.editor {
                let next_editor = match editor.as_str() {
                    "notes" => Editor::Notes,
                    "paint" => Editor::Paint,
                    _ => Editor::Devices,
                };
                if self.editor == Editor::Notes
                    && next_editor != Editor::Notes
                    && let Some(pitch) = self.piano.pressed_key()
                {
                    self.audio(AudioCommand::Key(pitch, None));
                    self.piano = piano::Piano::default();
                }
                if matches!(next_editor, Editor::Devices | Editor::Notes | Editor::Paint) {
                    self.stop_all_auditions();
                    self.switch_main_mode(MainMode::Studio);
                }
                self.editor = next_editor;
                self.piano_focus = next_editor == Editor::Notes;
            }
            if let Some(sel) = &action.select_track {
                deferred_post_ops.push(DeferredPostOp::SelectTrack(sel.clone()));
            }
            if let Some(lvl) = &action.mentor_level {
                let target = match lvl.as_str() {
                    "verkenner" => Some(guide::MentorLevel::Verkenner),
                    "bouwer" => Some(guide::MentorLevel::Bouwer),
                    "alchemist" => Some(guide::MentorLevel::Alchemist),
                    _ => None,
                };
                if let Some(level) = target {
                    self.set_mentor_level(level);
                }
            }
            if action.start_blueprint.is_some() && self.doc.is_some() {
                self.switch_main_mode(MainMode::Guide);
            }
            if let Some(focus) = &action.guide_focus
                && let Some(doc) = self.doc.clone()
            {
                if action.mode.as_deref() != Some("studio") {
                    self.switch_main_mode(MainMode::Guide);
                }
                self.guide_focus_from_name(focus, &doc);
            }
            if let Some(module) = &action.module {
                deferred_module = Some(module.clone());
            }
            if let Some(still) = action.stillness {
                if still {
                    self.enter_stillness_from(origin.lesson);
                } else {
                    self.stillness = false;
                    ctx.set_cursor_icon(egui::CursorIcon::Default);
                }
            }
            if let Some(sounds) = action.sounds_panel {
                self.set_sounds_drawer(sounds);
            }
            if let Some(maker) = &action.open_sound_maker {
                self.stop_all_auditions();
                self.switch_main_mode(MainMode::Studio);
                self.library_for_project_sounds();
                self.sound.composer = true;
                self.sound.mode = match maker.as_str() {
                    "transform" => panels::Mode::Transform,
                    "blend" => panels::Mode::Blend,
                    "sketch" => panels::Mode::Sketch,
                    "variations" => panels::Mode::Variations,
                    _ => panels::Mode::Text,
                };
            }
            if let Some(tide) = action.show_tide {
                self.show_tide = tide;
            }
            if let Some(visuals) = action.show_visuals {
                self.visuals.open = visuals;
            }
            if let Some(pulse) = action.pulse_mode {
                self.pulse = pulse;
                if !pulse {
                    self.snap = false;
                }
            }
            if let Some(snap) = action.snap {
                self.snap = snap;
            }
            if let Some(click) = action.metronome {
                self.metronome = click;
                if click {
                    self.pulse = true;
                }
            }
            if let Some(follow) = action.follow {
                self.follow = follow;
                self.follow_suspended = false;
            }
            if let Some(draw) = action.draw_tool {
                self.draw_tool = draw;
            }
            if let Some(arm) = &action.arm_track {
                deferred_post_ops.push(DeferredPostOp::ArmTrack(arm.clone()));
            }
            if let Some(mon) = action.monitoring.filter(|&on| !on || autoplay) {
                self.monitoring = mon;
                self.audio(AudioCommand::Monitor(mon));
            }
            if let Some(rec) = &action.record {
                deferred_post_ops.push(DeferredPostOp::Record(rec.clone()));
            }
            if action.capture_remainder == Some(true) {
                self.capture_remainder_from(
                    origin.lesson,
                    origin.agent.then_some(panic_generation),
                );
            }
            if let Some(auto) = &action.show_automation {
                deferred_post_ops.push(DeferredPostOp::ShowAutomation(
                    auto.clone(),
                    action.mode.as_deref() == Some("guide"),
                ));
            }
            if let Some(sec_name) = &action.loop_section {
                deferred_post_ops.push(DeferredPostOp::LoopSection(sec_name.clone()));
            }
            if let Some(beat) = action.seek_beat {
                deferred_post_ops.push(DeferredPostOp::Seek(beat.max(0.0)));
            }
            if action.loop_start_beat.is_some() || action.loop_end_beat.is_some() {
                deferred_post_ops.push(DeferredPostOp::LoopExplicit(
                    action.loop_start_beat,
                    action.loop_end_beat,
                ));
            }
            if let Some(loop_on) = action.loop_enabled {
                deferred_post_ops.push(DeferredPostOp::LoopEnabled(loop_on));
            }
            if let Some(tr) = &action.transport {
                deferred_post_ops.push(DeferredPostOp::Transport(tr.clone()));
            }
            if let Some(b) = &action.boldness
                && let Ok(parsed) = b.parse::<nada_agent::Boldness>()
            {
                self.agent_nada.boldness = parsed;
            }
            if let Some(open) = action.open_songkits {
                if open {
                    self.open_songkits();
                } else {
                    self.songkits_open = false;
                }
            }

            // Pipeline order for project mutations:
            // 1. blend_songkits -> 2. add_perc_ensemble -> 3. whole_song_arc -> 4. field_auto_weave
            if let Some(raw_kits) = &action.blend_songkits
                && let Some(doc) = self.doc.clone()
            {
                use nada_core::songkits::{InfluenceLayers, SongKitId, blend_songkits};
                let mut slots: Vec<(SongKitId, InfluenceLayers)> = Vec::new();
                for raw in raw_kits {
                    if slots.len() >= 3 {
                        break;
                    }
                    if let Some(id) = SongKitId::parse(raw)
                        && !slots.iter().any(|(k, _)| *k == id)
                    {
                        let layers = match slots.len() {
                            0 => InfluenceLayers::ALL,
                            1 => InfluenceLayers::LEAD_AND_VOCAL,
                            _ => InfluenceLayers::RHYTHM_AND_FX,
                        };
                        slots.push((id, layers));
                    }
                }
                if !slots.is_empty() {
                    self.songkits.slots = slots.clone();
                    let project =
                        working_project.get_or_insert_with(|| self.studio_action_project(&doc));
                    let rep = blend_songkits(project, &slots, true);
                    if let Some(first) = rep.tracks_added.first() {
                        working_select = Some(first.clone());
                    }
                    let summary = format!(
                        "Zielen gemengd: {} sporen ({}), {} Field-links · {:.0} BPM · {}",
                        rep.tracks_added.len(),
                        rep.tracks_added.join(", "),
                        rep.links_added,
                        rep.tempo_bpm,
                        rep.key
                    );
                    self.songkits.last_message = Some(summary.clone());
                    working_notices.push(summary);
                }
            }

            if let Some(perc) = &action.add_perc_ensemble
                && let Some(doc) = self.doc.clone()
            {
                let style = match perc.as_str() {
                    "neural_swarm" => nada_core::rigs::PercEnsembleStyle::TransformingNeuralSwarm,
                    "western_studio" => nada_core::rigs::PercEnsembleStyle::WesternStudioKit,
                    "alien_shots" => nada_core::rigs::PercEnsembleStyle::AlienShotEnsemble,
                    _ => nada_core::rigs::PercEnsembleStyle::IndianSacredEnsemble,
                };
                let project =
                    working_project.get_or_insert_with(|| self.studio_action_project(&doc));
                let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(project, style);
                working_select = Some(a.clone());
                working_notices.push(format!("Percussion ensemble ({a} ↔ {b}) toegevoegd"));
            }

            if action.whole_song_arc == Some(true)
                && let Some(doc) = self.doc.clone()
            {
                let project =
                    working_project.get_or_insert_with(|| self.studio_action_project(&doc));
                guide::apply_whole_song_arc(project, true);
                working_notices
                    .push("Heel nummer (48 maten + levende automation) toegepast".into());
            }

            if action.field_auto_weave == Some(true)
                && let Some(doc) = self.doc.clone()
            {
                let project =
                    working_project.get_or_insert_with(|| self.studio_action_project(&doc));
                if apply_weave(project) {
                    working_notices.push(
                        "Verweef actief. Sporen nemen elkaars klankkleur en ritme over.".into(),
                    );
                }
            }

            if let Some(master) = &action.ai_master {
                let style = match master.as_str() {
                    "club" => nada_core::master::MasterStyle::Club,
                    "vinyl" | "organic" => nada_core::master::MasterStyle::Vinyl,
                    "cinema" | "experimental" => nada_core::master::MasterStyle::Cinema,
                    _ => nada_core::master::MasterStyle::Streaming,
                };
                deferred_master = Some(style);
            }
            if let Some(exp) = &action.export {
                deferred_export = Some((
                    exp.clone(),
                    action.export_range.clone(),
                    action.export_path.clone(),
                ));
            }
            if action.clear_chat == Some(true) {
                self.new_chat();
            }
            if action.open_settings == Some(true) {
                self.open_settings();
            }
        }

        // Optional offline alternating FX (reverb/delay across half the tracks) merged into the
        // exact same working revision or active draft so combined prompts commit atomically!
        if let Some(fx_kind) = offline_alt_fx
            && let Some(doc) = self.doc.clone()
        {
            let project = working_project.get_or_insert_with(|| self.studio_action_project(&doc));
            if let Some(summary) = Self::apply_alternating_fx(project, fx_kind) {
                working_notices.push(summary);
            }
        }

        // Shape and balance the complete draft after the other project actions have run.
        let shape = actions
            .iter()
            .rev()
            .find_map(|action| action.arrange_shape.as_deref());
        let finish = actions
            .iter()
            .rev()
            .find_map(|action| action.finish_mix.as_deref());
        let mix_breath = actions.iter().any(|action| action.mix_breath == Some(true));
        let orbit = actions.iter().any(|a| a.orbit_rhythm.is_some());
        let chant = actions
            .iter()
            .any(|a| a.chant_school.is_some() || a.samavikara.is_some());
        let monitor = actions.iter().rev().find_map(|action| action.listen_mode);
        let spatial = actions.iter().any(|a| a.space.is_some())
            || (monitor.is_some()
                && (origin.agent || self.pending_change.is_some() || working_project.is_some()));
        let mut master_blocked = false;
        if (working_project.is_some()
            || shape.is_some()
            || spatial
            || chant
            || orbit
            || finish.is_some()
            || mix_breath
            || room_band.is_some()
            || actions
                .iter()
                .any(nada_agent::StudioAction::changes_klankreis))
            && let Some(doc) = self.doc.clone()
        {
            let candidate = working_project.take();
            let staged = (|| -> Result<_, String> {
                let text = self
                    .pending_change
                    .as_ref()
                    .filter(|_| {
                        origin.agent
                            || shape.is_none()
                            || turn_created_pending
                            || candidate.is_some()
                    })
                    .map_or(doc.text.as_str(), |change| change.proposed_text.as_str());
                let before = Project::parse(text)?;
                let mut project = candidate.unwrap_or_else(|| {
                    if text == doc.text {
                        doc.project.clone()
                    } else {
                        before.clone()
                    }
                });
                for action in actions {
                    action.apply_klankreis(&mut project);
                }
                let mut summaries = working_notices;
                let mut orbit_beat = None;
                let mut target = match self.track.as_ref() {
                    Some(Channel::Track(name)) => Some((name.as_str(), self.clip)),
                    _ => None,
                };
                for action in actions {
                    if let Some(name) = action.select_track.as_deref() {
                        target = Some((
                            name,
                            target
                                .filter(|(active, _)| *active == name)
                                .and_then(|(_, i)| i),
                        ));
                    }
                    if let Some(summary) = action.apply_space(&mut project)? {
                        summaries.push(summary);
                    }
                    if let Some((summary, beat)) =
                        action.apply_orbit_with_cue(&mut project, target)?
                    {
                        summaries.push(summary);
                        orbit_beat = Some(orbit_beat.map_or(beat, |first: f64| first.min(beat)));
                    }
                    if let Some(summary) = action.apply_chant(&mut project, target)? {
                        summaries.push(summary);
                    }
                }
                if let Some(raw) = shape {
                    use nada_core::arranger::{VormBoog, arrange_project};
                    let shape = VormBoog::from_slug(raw).ok_or("Onbekende vorm voor Vormgever.")?;
                    summaries.push(arrange_project(&mut project, shape)?.summary_nl);
                }
                if let Some(raw) = room_band {
                    let feel =
                        RoomFeel::from_slug(raw).ok_or("Onbekende ruimte voor Kamerband.")?;
                    summaries.push(apply_kamerband(&mut project, feel, DEFAULT_AMOUNT)?.summary_nl);
                }
                if let Some(raw) = finish {
                    let style = nada_core::master::MasterStyle::parse(raw)?;
                    let analysis = MixAnalysis::Finish(style, Box::new(project));
                    master_blocked = !self.run_mix_analysis(ctx, &doc, analysis, origin);
                    return Ok((None, None, None));
                }
                if mix_breath {
                    let (title, beat) = if room_band.is_some() {
                        (
                            "Kamerband",
                            if self.running {
                                self.position.beat
                            } else {
                                self.cue
                            },
                        )
                    } else if shape.is_some() {
                        ("Vormgever", 0.)
                    } else {
                        ("Klankbalans", 0.)
                    };
                    let analysis = MixAnalysis::Balance {
                        project: Box::new(project),
                        text: text.to_owned(),
                        summaries,
                        master: deferred_master.take(),
                        title,
                        beat: orbit_beat.unwrap_or(beat),
                        vorm: shape.and_then(nada_core::arranger::VormBoog::from_slug),
                    };
                    master_blocked = !self.run_mix_analysis(ctx, &doc, analysis, origin);
                    return Ok((None, None, None));
                }
                let summary = (!summaries.is_empty()).then(|| summaries.join(" "));
                let text = (project != before)
                    .then(|| project_io::edited_project_text(text, &before, &project))
                    .transpose()?;
                Ok((text, summary, orbit_beat))
            })();
            match staged {
                Ok((Some(proposed_text), summary, orbit_beat)) => {
                    if let Some(change) = &mut self.pending_change {
                        Self::revise_change(change, &mut self.guide.proef, proposed_text);
                        if let Some((beat, proof)) = orbit_beat.zip(self.guide.proef.as_mut()) {
                            proof.beat = beat;
                        }
                    } else {
                        self.pending_change = Some(Box::new(PendingChange {
                            dir: doc.dir.clone(),
                            diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
                            original_text: doc.text.clone(),
                            proposed_text,
                            generated_files: Vec::new(),
                            wrote_full_project: false,
                        }));
                    }
                    if let Some(summary) = summary {
                        if room_band.is_some() {
                            let beat = if self.running {
                                self.position.beat
                            } else {
                                self.cue
                            };
                            self.announce_proef_at(
                                "Kamerband",
                                summary,
                                orbit_beat.unwrap_or(beat),
                                autoplay,
                                origin.lesson.filter(|_| {
                                    room_band.and_then(RoomFeel::from_slug)
                                        == Some(RoomFeel::Aranyageya)
                                }),
                                None,
                            );
                        } else {
                            let name = if shape.is_some() {
                                "Vormgever"
                            } else if spatial {
                                "Richting"
                            } else if orbit {
                                "Tijdskristal"
                            } else if chant {
                                "Stemvormen"
                            } else {
                                "Je voorstel"
                            };
                            self.announce_proef_at(
                                name,
                                summary,
                                orbit_beat.unwrap_or(if name == "Je voorstel" {
                                    self.cue
                                } else {
                                    0.
                                }),
                                autoplay,
                                origin.lesson,
                                shape.and_then(nada_core::arranger::VormBoog::from_slug),
                            );
                        }
                    } else {
                        self.keep_conflict = None;
                        self.autoplay_change(autoplay);
                        self.notice("Je voorstel staat klaar in PROEF.");
                    }
                    if self.hear_after
                        && !origin.preserve_selection
                        && let Some(track) = working_select
                    {
                        self.select(Channel::Track(track), None);
                    }
                }
                Ok((None, Some(summary), _)) => self.notice(summary),
                Ok((None, None, _)) => {}
                Err(error) => {
                    master_blocked = true;
                    self.error(error);
                }
            }
        } else if let (Some(mode), Some(doc)) = (monitor, self.doc.clone()) {
            self.audio(AudioCommand::SetListenMode(mode));
            if doc.project.listen_mode != mode {
                let mut project = doc.project.clone();
                project.listen_mode = mode;
                self.try_edit(&doc, project);
            }
        } else if shape.is_some()
            || finish.is_some()
            || chant
            || orbit
            || spatial
            || monitor.is_some()
        {
            self.notice("Open eerst een stuk.");
        } else if room_band.is_some() {
            self.notice("Open een stuk om de band samen in één ruimte te zetten.");
        } else if mix_breath {
            self.notice("Open een stuk om de mix te beluisteren.");
        }

        for op in deferred_post_ops {
            let active_proj = self
                .pending_change
                .as_ref()
                .filter(|_| self.hear_after)
                .and_then(|c| Project::parse(&c.proposed_text).ok())
                .or_else(|| self.doc.as_ref().map(|d| d.project.clone()));
            match op {
                DeferredPostOp::SelectTrack(_) if origin.preserve_selection => {}
                DeferredPostOp::SelectTrack(sel) => {
                    let resolved = if sel.eq_ignore_ascii_case("master") {
                        Some(Channel::Master)
                    } else if let Some(ret) = sel.strip_prefix("return:") {
                        Some(Channel::Return(ret.to_owned()))
                    } else if let Some(p) = &active_proj {
                        if p.tracks.contains_key(&sel) {
                            Some(Channel::Track(sel))
                        } else {
                            p.order
                                .iter()
                                .find(|t| t.eq_ignore_ascii_case(&sel))
                                .map(|found| Channel::Track(found.clone()))
                        }
                    } else {
                        None
                    };
                    if let Some(channel) = resolved {
                        self.select(channel, None);
                    }
                }
                DeferredPostOp::ArmTrack(arm) => {
                    if arm.trim().is_empty() {
                        self.armed = None;
                    } else if let Some(p) = &active_proj {
                        let found = if p.tracks.contains_key(&arm) {
                            Some(arm)
                        } else {
                            p.order
                                .iter()
                                .find(|t| t.eq_ignore_ascii_case(&arm))
                                .cloned()
                        };
                        if let Some(name) = found {
                            self.armed = Some(name);
                        }
                    }
                }
                DeferredPostOp::ShowAutomation(auto, keep_guide) => {
                    if let Some(p) = &active_proj {
                        let (channel, path) = if let Some((t, path_s)) = auto.split_once(':') {
                            let ch = if t.eq_ignore_ascii_case("master") {
                                Some(Channel::Master)
                            } else if p.tracks.contains_key(t) {
                                Some(Channel::Track(t.to_owned()))
                            } else {
                                p.order
                                    .iter()
                                    .find(|n| n.eq_ignore_ascii_case(t))
                                    .map(|n| Channel::Track(n.clone()))
                            };
                            (ch, path_s.to_owned())
                        } else {
                            (
                                self.track
                                    .clone()
                                    .or_else(|| p.order.first().cloned().map(Channel::Track)),
                                auto,
                            )
                        };
                        if let Some(ch) = channel {
                            let entry = (ch, path);
                            if !self.automation.contains(&entry) {
                                self.automation.push(entry);
                            }
                            if !keep_guide {
                                self.switch_main_mode(MainMode::Studio);
                                self.view = View::Arrangement;
                            }
                        }
                    }
                }
                DeferredPostOp::LoopSection(sec_name) => {
                    if let Some(p) = &active_proj {
                        let found_range = p
                            .sections
                            .get(&sec_name)
                            .or_else(|| {
                                p.sections
                                    .iter()
                                    .find(|(k, _)| k.eq_ignore_ascii_case(&sec_name))
                                    .map(|(_, v)| v)
                            })
                            .map(|sec| (sec.start_beats, sec.start_beats + sec.length_beats));
                        if let Some((start, end)) = found_range {
                            self.loop_range = start..end;
                            self.looping = true;
                            self.set_loop();
                            if autoplay {
                                self.seek(start);
                            }
                        }
                    }
                }
                DeferredPostOp::LoopExplicit(s_opt, e_opt) => {
                    let start = s_opt.unwrap_or(self.loop_range.start).max(0.0);
                    let end = e_opt.unwrap_or(self.loop_range.end);
                    if end > start {
                        self.loop_range = start..end;
                        self.set_loop();
                    }
                }
                DeferredPostOp::LoopEnabled(loop_on) => {
                    self.looping = loop_on;
                    self.set_loop();
                }
                DeferredPostOp::Seek(beat) => {
                    if autoplay {
                        self.seek(beat);
                    }
                }
                DeferredPostOp::Transport(tr) => match tr.as_str() {
                    "play" if autoplay => self.play_from(true, origin.lesson),
                    "stop" => self.play(false),
                    "toggle" if autoplay => self.play_from(!self.running, origin.lesson),
                    _ => {}
                },
                DeferredPostOp::Record(rec) => {
                    if rec == "stop" {
                        self.pending_record = None;
                        self.start_record_mode("stop", origin.lesson);
                    } else if panic_generation == self.panic_generation {
                        if self.pending || self.queued {
                            self.pending_record = Some((rec, origin));
                        } else {
                            self.start_record_mode(&rec, origin.lesson);
                        }
                    }
                }
            }
        }

        if let Some(module) = deferred_module
            && self.doc.is_some()
        {
            self.switch_main_mode(MainMode::Guide);
            self.open_guide_module(module);
        }

        if !master_blocked
            && finish.is_none()
            && let Some(style) = deferred_master
            && let Some(doc) = self.doc.clone()
        {
            master_blocked = !self.run_mix_analysis(ctx, &doc, MixAnalysis::Master(style), origin);
        }

        if !master_blocked
            && let Some((exp, exp_range, exp_path)) = deferred_export
            && let Some(doc) = self.doc.clone()
        {
            if exp == "dialog" {
                let mut state = dialogs::ExportDialogState::new(&doc.dir);
                if exp_range.as_deref() == Some("loop") && self.looping {
                    state.scope = dialogs::ExportScope::Range;
                }
                self.export = Some(state);
            } else {
                let use_loop = exp_range.as_deref() == Some("loop");
                let range_scope = if use_loop {
                    dialogs::ExportScope::Range
                } else {
                    dialogs::ExportScope::FullPiece
                };
                let (scope, format, default_name) = match exp.as_str() {
                    "stems" => (
                        dialogs::ExportScope::Stems,
                        dialogs::ExportFormat::Pcm24,
                        "stems",
                    ),
                    "mp3" => (range_scope, dialogs::ExportFormat::Mp3, "mix-320kbps.mp3"),
                    "wav_16" => (range_scope, dialogs::ExportFormat::Pcm16, "mix-16bit.wav"),
                    "wav_24" => (range_scope, dialogs::ExportFormat::Pcm24, "mix-24bit.wav"),
                    _ => (range_scope, dialogs::ExportFormat::Float32, "mix-32bit.wav"),
                };
                let unnamed_default = exp_path
                    .is_none()
                    .then(|| (doc.dir.clone(), default_name.to_owned()));
                let path = exp_path
                    .as_deref()
                    .map(|raw| {
                        let p = std::path::PathBuf::from(raw);
                        if p.is_absolute() { p } else { doc.dir.join(p) }
                    })
                    .unwrap_or_else(|| {
                        nada_core::export::unique_export_path(&doc.dir, default_name)
                    });
                let explicit_range = use_loop.then(|| self.loop_range.clone());
                self.start_export_with_range_from(
                    ctx,
                    dialogs::ExportSettings {
                        scope,
                        format,
                        sample_rate: 48_000,
                        tail_seconds: None,
                        normalize_dbtp: Some(-1.0),
                        path,
                        unnamed_default,
                    },
                    explicit_range,
                    false,
                    origin.lesson,
                );
            }
        }
    }

    fn studio_action_project(&self, doc: &Document) -> Project {
        self.pending_change
            .as_ref()
            .and_then(|change| Project::parse(&change.proposed_text).ok())
            .unwrap_or_else(|| doc.project.clone())
    }

    fn apply_alternating_fx(project: &mut Project, fx_kind: &str) -> Option<String> {
        if project.order.is_empty() {
            return None;
        }
        let base_fx_name = if fx_kind == "delay" {
            "alt_delay"
        } else {
            "alt_reverb"
        };
        let half = (project.order.len() / 2).max(1);
        let total_beats = project
            .tracks
            .values()
            .flat_map(|t| t.clips.iter())
            .map(|c| match c {
                Clip::Notes(n) => n.start_beats + n.length_beats,
                Clip::Audio(a) => a.start_beats + a.length_beats,
            })
            .fold(64.0_f64, f64::max);
        let step_beats = project.beats_per_bar() * 2.0; // alternate every 2 bars!
        let sounds_snapshot = project.sounds.clone();
        let mut touched = Vec::new();
        for (i, tr_name) in project.order.iter().enumerate() {
            if i % 2 == 0
                && touched.len() < half
                && let Some(track) = project.tracks.get_mut(tr_name)
            {
                let fx_name = if let Some(existing) = track.fx.iter().find(|d| {
                    d.kind == fx_kind
                        && d.name
                            .as_deref()
                            .is_some_and(|n| n == base_fx_name || n.starts_with(base_fx_name))
                }) {
                    existing.name.clone().unwrap()
                } else {
                    let chosen = crate::model::unique(base_fx_name, |cand| {
                        track.fx.iter().any(|d| d.name.as_deref() == Some(cand))
                    });
                    let mut dev = crate::model::device(fx_kind, &sounds_snapshot);
                    dev.name = Some(chosen.clone());
                    track.fx.push(dev);
                    chosen
                };
                let key = format!("fx.{fx_name}.mix");
                let high = if fx_kind == "delay" { 0.36 } else { 0.44 };
                use nada_core::project::Setting as S;
                let phase_offset = touched.len() % 2;
                let mut pts = Vec::new();
                let mut beat = 0.0;
                let mut step = 0usize;
                while beat <= total_beats {
                    let wet = if (step + phase_offset).is_multiple_of(2) {
                        high
                    } else {
                        0.06
                    };
                    pts.push((beat, S::Number(wet)));
                    beat += step_beats;
                    step += 1;
                }
                track.automation.insert(key, pts);
                touched.push(tr_name.clone());
            }
        }
        if touched.is_empty() {
            None
        } else {
            Some(format!(
                "Afwisselende {fx_kind} + mix-automation geplaatst op {} sporen ({}).",
                touched.len(),
                touched.join(", ")
            ))
        }
    }

    /// Graceful offline fallback when no AI provider key is configured yet so mode switches,
    /// views, transport, mastering, export, and next-step tips STILL work from any prompt box.
    fn apply_offline_studio_fallback(
        &mut self,
        ctx: &Context,
        prompt: &str,
        error: &str,
        origin: StudioActionOrigin,
    ) -> Option<String> {
        let err_low = error.to_ascii_lowercase();
        // Never mask real rate-limit, quota, billing, or 5xx API errors behind offline keywords!
        if err_low.contains("rate")
            || err_low.contains("429")
            || err_low.contains("overload")
            || err_low.contains("529")
            || err_low.contains("quota")
            || err_low.contains("billing")
            || err_low.contains("500")
            || err_low.contains("502")
            || err_low.contains("503")
            || err_low.contains("504")
        {
            return None;
        }
        let is_no_key = err_low.contains("no api key")
            || err_low.contains("missing api key")
            || err_low.contains("api key not")
            || err_low.contains("no key")
            || err_low.contains("missing key")
            || err_low.contains("configured")
            || err_low.contains("no provider")
            || err_low.contains("credential")
            || err_low.contains("401")
            || err_low.contains("403")
            || err_low.contains("connect")
            || err_low.contains("dns")
            || err_low.contains("network")
            || err_low.contains("lookup")
            || err_low.contains("offline")
            || err_low.contains("timeout")
            || err_low.contains("unreachable")
            || err_low.contains("unauthorized");
        if !is_no_key {
            return None;
        }
        // Strip ONLY Guide's own leading `[Guide Mode | ...]\n\n` or `[Guided Song Blueprint: ...]\n\n`
        // context prefix (never user paragraphs!) and normalize typographic apostrophes.
        let stripped_prompt = if prompt.starts_with("[Guide Mode | ")
            || prompt.starts_with("[Guided Song Blueprint:")
        {
            prompt.split_once("\n\n").map_or(prompt, |(_, rest)| rest)
        } else {
            prompt
        };
        let user_text = stripped_prompt
            .trim()
            .replace(['\u{2019}', '\u{2018}', '`'], "'")
            .to_ascii_lowercase();

        // Guard against firing actions on pure questions ("hoe werkt...", "wat is...", "waarom...")
        let is_pure_question = (user_text.starts_with("hoe werkt")
            || user_text.starts_with("wat is")
            || user_text.starts_with("wat doet")
            || user_text.starts_with("waarom ")
            || user_text.starts_with("leg uit")
            || user_text.starts_with("kun je uitleggen")
            || user_text.starts_with("how does")
            || user_text.starts_with("what is"))
            && ![
                "zet ",
                "schakel",
                "open ",
                "start ",
                "stop ",
                "exporteer",
                "speel ",
                "wis ",
                "bouw ",
                "pas toe",
                "switch",
            ]
            .iter()
            .any(|verb| user_text.contains(verb));
        if is_pure_question {
            return None;
        }

        let contains_word_or_phrase = |needle: &str| -> bool {
            if needle.is_empty() || needle.len() > user_text.len() {
                return false;
            }
            let is_word_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
            let hb = user_text.as_bytes();
            let nb = needle.as_bytes();
            let mut pos = 0;
            while let Some(rel) = user_text[pos..].find(needle) {
                let start = pos + rel;
                let end = start + nb.len();
                let left_ok = start == 0 || !is_word_byte(hb[start - 1]);
                let right_ok = end == hb.len() || !is_word_byte(hb[end]);
                if left_ok && right_ok {
                    return true;
                }
                pos = start + user_text[start..].chars().next().map_or(1, char::len_utf8);
            }
            false
        };
        let has = |words: &[&str]| words.iter().any(|w| contains_word_or_phrase(w));
        if has(&["niet meer verder met guide"]) {
            let action = nada_agent::StudioAction {
                mode: Some("studio".into()),
                editor: Some("conversation".into()),
                ..Default::default()
            };
            self.apply_studio_actions_with_origin(
                ctx,
                std::slice::from_ref(&action),
                None,
                false,
                origin,
            );
            return Some(
                "Je bent nu in Studio met je hele arrangement intact.\n\
                 • Klik op een spoor en open Rack onderaan voor de versterker- en effectknoppen.\n\
                 • Open Klankveld om de klankkleur en het ritme van sporen te verweven.\n\
                 • Kies AI Master of Project > Exporteren… zodra je nummer klaar is."
                    .into(),
            );
        }
        // Explicit short Dutch toggle-off idioms before the general negation guard.
        if matches!(
            user_text.as_str(),
            "geen loop"
                | "geen metronoom"
                | "geen metronome"
                | "geen click"
                | "geen snap"
                | "geen grid"
                | "geen stillness"
                | "geen luisterstilte"
        ) {
            let mut off_action = nada_agent::StudioAction::default();
            if user_text == "geen loop" {
                off_action.loop_enabled = Some(false);
            } else if matches!(user_text.as_str(), "geen stillness" | "geen luisterstilte") {
                off_action.stillness = Some(false);
            } else if user_text.ends_with("snap") || user_text.ends_with("grid") {
                off_action.snap = Some(false);
            } else {
                off_action.metronome = Some(false);
            }
            self.apply_studio_actions_with_origin(
                ctx,
                std::slice::from_ref(&off_action),
                None,
                false,
                origin,
            );
            return Some("DAW-instelling direct bijgewerkt.".into());
        }
        // Never trigger local state mutations on negated sentences when offline.
        if has(&[
            "niet", "nooit", "geen", "zonder", "don't", "dont", "do not", "never", "not", "without",
        ]) {
            return None;
        }
        let mut action = nada_agent::StudioAction::default();
        let mut matched = false;

        if has(&["studio mode", "studio modus", "naar studio"]) {
            action.mode = Some("studio".into());
            action.editor = Some("conversation".into());
            matched = true;
        } else if has(&["kweek mode", "kweek modus", "naar kweek"]) {
            action.mode = Some("kweek".into());
            matched = true;
        } else if has(&["guide mode", "guide modus", "naar guide"]) {
            action.mode = Some("guide".into());
            matched = true;
        }
        if has(&["field", "velden", "klankveld"]) {
            action.view = Some("field".into());
            matched = true;
        } else if has(&["mixer"]) {
            action.view = Some("mixer".into());
            matched = true;
        } else if has(&["canvas", "tijdlijn", "arrangement"]) {
            action.view = Some("arrangement".into());
            matched = true;
        }
        if has(&["paint", "schilder"]) {
            action.editor = Some("paint".into());
            matched = true;
        } else if has(&["piano roll", "pianoroll", "noten"]) {
            action.editor = Some("notes".into());
            matched = true;
        } else if has(&["devices", "effectenrek", "rack"]) {
            action.editor = Some("devices".into());
            matched = true;
        }
        if has(&["stillness", "luisterstilte"]) {
            action.stillness = Some(!has(&["uit", "sluit", "stop", "exit", "geen stillness"]));
            matched = true;
        }
        if has(&["stop afspelen", "stop playback", "pauzeer", "pause"]) || user_text == "stop" {
            action.transport = Some("stop".into());
            matched = true;
        } else if has(&["speel af", "afspelen", "start play", "play"]) {
            action.transport = Some("play".into());
            matched = true;
        }
        if has(&[
            "stop opname",
            "stop opnemen",
            "stop record",
            "stop recording",
        ]) {
            action.record = Some("stop".into());
            matched = true;
        } else if has(&["start opname", "opnemen", "start record", "start recording"])
            || user_text == "record"
        {
            let rec_kind = if has(&["sketch", "neurie", "schets"]) {
                "sketch"
            } else if has(&["audio", "microfoon", "mic", "gitaar input"]) {
                "audio"
            } else {
                "notes"
            };
            action.record = Some(rec_kind.into());
            matched = true;
        }
        if matches!(
            user_text.as_str(),
            "behoud" | "behoud voorstel" | "keep" | "keep change"
        ) {
            let keep = if self.tutorial_goal().is_some() {
                "Behoud"
            } else {
                "Zet in mijn stuk"
            };
            return Some(format!("Kies {keep} in PROEF om deze versie te bewaren."));
        } else if matches!(
            user_text.as_str(),
            "verwerp" | "verwerp voorstel" | "discard" | "discard change"
        ) {
            action.preview_decision = Some("discard".into());
            matched = true;
        }
        if has(&["loop uit", "stop loop", "geen loop"]) {
            action.loop_enabled = Some(false);
            matched = true;
        } else if has(&["loop aan", "herhaal", "zet loop"]) || user_text == "loop" {
            action.loop_enabled = Some(true);
            matched = true;
        }
        if has(&["metronoom", "metronome", "click"]) {
            action.metronome = Some(!has(&[
                "uit",
                "off",
                "geen metronoom",
                "geen metronome",
                "geen click",
            ]));
            matched = true;
        }
        if has(&["snap uit", "grid uit", "geen snap", "geen grid"]) {
            action.snap = Some(false);
            matched = true;
        } else if has(&["snap aan", "snap", "grid"]) {
            action.snap = Some(true);
            matched = true;
        }
        if has(&["free mode", "free tijd", "vrije tijd"]) {
            action.pulse_mode = Some(false);
            matched = true;
        } else if has(&["pulse mode", "pulse modus", "pulse aan"]) {
            action.pulse_mode = Some(true);
            matched = true;
        }
        if has(&["settings", "instellingen", "api sleutel", "api key"]) {
            action.open_settings = Some(true);
            matched = true;
        }
        if has(&["sounds", "geluiden", "klanken"]) {
            action.sounds_panel = Some(!has(&["verberg", "sluit", "uit", "hide"]));
            matched = true;
        }
        if has(&["tide", "stijgboog"]) {
            action.show_tide = Some(!has(&["verberg", "uit", "hide"]));
            matched = true;
        }
        if has(&["nieuwe chat", "clear chat", "wis chat"]) {
            action.clear_chat = Some(true);
            matched = true;
        }
        if let Some((lvl, _)) = guide::detect_level_command(&user_text) {
            action.mentor_level = Some(lvl.label().to_ascii_lowercase());
            matched = true;
        }
        if has(&["neurie", "voice sketch", "stem-opname", "microfoon"]) && action.record.is_none() {
            action.guide_focus = Some("voice".into());
            matched = true;
        }
        if has(&["auto-weave", "auto weave", "weef", "verweef"]) {
            action.field_auto_weave = Some(true);
            matched = true;
        }
        // Detect Zielen blending or opening (specific titles checked exclusively first)
        let mut found_kits: Vec<String> = Vec::new();
        let has_elation = contains_word_or_phrase("elation");
        let has_lebanese = contains_word_or_phrase("lebanese") || contains_word_or_phrase("blonde");
        for (needle, slug) in [
            ("cannons", "cannons_hurricane"),
            ("hurricane", "cannons_hurricane"),
            ("infected", "infected_mushroom"),
            ("mushroom", "infected_mushroom"),
            ("elation", "shpongle_elation"),
            ("banner", "shpongle_star_banner"),
            ("adagio", "bernstein_adagio"),
            ("bernstein", "bernstein_adagio"),
            ("hendrix", "hendrix_little_wing"),
            ("little wing", "hendrix_little_wing"),
            ("miles", "miles_davis"),
            ("springsteen", "springsteen_fire"),
            ("tears", "tears_for_fears"),
            ("nirvana", "nirvana_kurt"),
            ("kurt", "nirvana_kurt"),
            ("avicii", "avicii_hooks"),
            ("avicci", "avicii_hooks"),
            ("bryan", "bryan_adams_run"),
            ("ghostkeeper", "klangkarussell_ghostkeeper"),
            ("klangkarussell", "klangkarussell_ghostkeeper"),
            ("lebanese", "thievery_lebanese_blonde"),
            ("la femme", "thievery_la_femme"),
        ] {
            if contains_word_or_phrase(needle)
                && !found_kits.iter().any(|s| s == slug)
                && found_kits.len() < 3
            {
                found_kits.push(slug.into());
            }
        }
        if !has_elation
            && (contains_word_or_phrase("shpongle") || contains_word_or_phrase("sphongle"))
            && !found_kits.iter().any(|s| s == "shpongle_star_banner")
            && found_kits.len() < 3
        {
            found_kits.push("shpongle_star_banner".into());
        }
        if !has_lebanese
            && contains_word_or_phrase("thievery")
            && !found_kits.iter().any(|s| s == "thievery_la_femme")
            && found_kits.len() < 3
        {
            found_kits.push("thievery_la_femme".into());
        }
        if !found_kits.is_empty() {
            action.blend_songkits = Some(found_kits);
            matched = true;
        } else if has(&["songkit", "songkits"]) {
            action.open_songkits = Some(true);
            matched = true;
        }
        if has(&[
            "indian sacred",
            "tabla",
            "mridangam",
            "ghatam",
            "indiase percussie",
        ]) {
            action.add_perc_ensemble = Some("indian_sacred".into());
            matched = true;
        } else if has(&[
            "alien perc",
            "alien percussion",
            "alien shots",
            "mercury drop",
            "glass implosion",
            "buitenaardse percussie",
        ]) {
            action.add_perc_ensemble = Some("alien_shots".into());
            matched = true;
        } else if has(&[
            "western drum",
            "western drums",
            "western kit",
            "studio kit",
            "westerse drums",
            "westerse percussie",
        ]) {
            action.add_perc_ensemble = Some("western_studio".into());
            matched = true;
        } else if has(&[
            "neural swarm",
            "percussion swarm",
            "percussie zwerm",
            "neural perc",
        ]) {
            action.add_perc_ensemble = Some("neural_swarm".into());
            matched = true;
        }
        if has(&["export", "exporteer", "mp3", "wav"]) {
            action.export = Some(if has(&["stems", "losse sporen"]) {
                "stems".into()
            } else if has(&["mp3"]) {
                "mp3".into()
            } else if has(&["16-bit", "16 bit", "wav_16"]) {
                "wav_16".into()
            } else if has(&["24-bit", "24 bit", "wav_24"]) {
                "wav_24".into()
            } else if has(&["32-bit", "32 bit", "wav_32"]) {
                "wav_32".into()
            } else {
                "dialog".into()
            });
            if has(&["loop", "selectie"]) {
                action.export_range = Some("loop".into());
            }
            matched = true;
        }
        if has(&["master", "masteren", "mastering"]) {
            action.ai_master = Some(if has(&["club"]) {
                "club".into()
            } else if has(&["vinyl"]) {
                "vinyl".into()
            } else if has(&["cinema", "film"]) {
                "cinema".into()
            } else {
                "streaming".into()
            });
            matched = true;
        }
        if has(&["heel nummer", "hele nummer", "automatiseer"]) {
            action.whole_song_arc = Some(true);
            matched = true;
        }
        // Offline alternating reverb/delay across half the instrumentation (Prompt #98 example!)
        let has_tracks_for_alt_fx = self
            .pending_change
            .as_ref()
            .and_then(|c| Project::parse(&c.proposed_text).ok())
            .is_some_and(|p| !p.order.is_empty())
            || self
                .doc
                .as_ref()
                .is_some_and(|d| !d.project.order.is_empty())
            || action.blend_songkits.is_some()
            || action.add_perc_ensemble.is_some();
        let offline_alt_fx = if has_tracks_for_alt_fx
            && has(&["afwisselend", "afwisselende", "alternating", "helft"])
            && has(&["reverb", "galm", "delay", "echo"])
        {
            matched = true;
            Some(if has(&["delay", "echo"]) && !has(&["reverb", "galm"]) {
                "delay"
            } else {
                "reverb"
            })
        } else {
            None
        };
        if has(&["redo", "herstel stap", "opnieuw toepassen"]) {
            action.redo = Some(true);
            matched = true;
        } else if has(&["undo", "ongedaan"]) {
            action.undo = Some(true);
            matched = true;
        }
        if !matched {
            return None;
        }
        self.apply_studio_actions_with_origin(
            ctx,
            std::slice::from_ref(&action),
            offline_alt_fx,
            false,
            origin,
        );

        // Build concrete project-aware Dutch tips right from the live arrangement!
        let mut tips = Vec::new();
        if offline_alt_fx.is_some() {
            tips.push(self.status.clone());
        } else if action.mode.as_deref() == Some("studio") {
            tips.push(
                "Je bent nu omgeschakeld naar Studio Modus · je hele arrangement is bewaard."
                    .to_owned(),
            );
        } else if action.mode.as_deref() == Some("guide") {
            tips.push(
                "Je bent nu terug in Guide Modus · je arrangement blijft volledig staan."
                    .to_owned(),
            );
        } else {
            tips.push("De studio-actie is uitgevoerd.".to_owned());
        }
        if let Some(doc) = &self.doc {
            let p = &doc.project;
            let track_count = p.order.len();
            if track_count == 0 {
                tips.push(
                    "Voeg met '+ Spoor' een gitaarmuur, bamboefluit of levende onderlaag toe."
                        .into(),
                );
            } else {
                tips.push(format!(
                    "Je hebt nu {track_count} sporen ({}).",
                    p.order.join(", ")
                ));
                if p.sections.is_empty() {
                    tips.push("Tip 1: Bouw een 48-maten boog met secties (Intro → Opbouw → Drempel → Climax → Uitloop) en volume-automation zodat elke 8 maten iets beweegt.".into());
                }
                if !p.has_field_warp() && track_count >= 2 {
                    tips.push("Tip 2: Open Klankveld en kies Verweef om sporen elkaars klankkleur en ritme te laten volgen.".into());
                }
                if !p.has_tide_or_warp() {
                    tips.push("Tip 3: Zet de Stijgboog aan of laat Warp doorlopend bewegen om structuur en organische chaos tegen elkaar in te laten ademen.".into());
                }
            }
        }
        tips.push("Tip (AI-sleutel): Voeg via Instellingen een Anthropic/OpenAI/Gemini API-sleutel toe om ook vrije muzikale bewerkingen (zoals afwisselende reverb op de helft van je sporen) direct via elke prompt uit te laten voeren.".into());
        Some(tips.join("\n"))
    }

    fn can_offer_vormgever(&self, doc: &Document) -> bool {
        self.master_job.is_none()
            && !self.pending
            && !self.voice_mic.busy()
            && doc
                .project
                .tracks
                .values()
                .any(|track| !track.clips.is_empty())
    }

    fn offer_vormgever(&mut self, ctx: &Context, shape: nada_core::arranger::VormBoog) {
        self.apply_studio_actions_inner(
            ctx,
            &[nada_agent::StudioAction {
                arrange_shape: Some(shape.slug().into()),
                ..Default::default()
            }],
            None,
        );
    }

    fn announce_proef_at(
        &mut self,
        name: &'static str,
        summary: String,
        beat: f64,
        autoplay: bool,
        lesson: Option<StepSnapshot>,
        vorm: Option<nada_core::arranger::VormBoog>,
    ) {
        let previous = self.guide.proef.as_ref().filter(|proof| {
            self.pending_change
                .as_ref()
                .is_some_and(|change| change.proposed_text == proof.text)
        });
        self.prepare_proef(
            previous.map_or(beat, |proof| proof.beat),
            previous.and_then(|proof| proof.module.clone()),
            Some(guide::ProefSummary {
                band_deltas: None,
                title: name,
                text: summary,
            }),
        );
        self.autoplay_change(autoplay);
        self.tutorial_proof_ready(lesson, name);
        if name == "Vormgever" {
            self.tutorial_vorm_proof_ready(lesson, vorm);
        }
        if let Some(action) = match name {
            "Kamerband" => Some(StepGoal::Kamerband),
            "Stemvormen" => Some(StepGoal::VoiceMemory),
            "AI Master" | "Je eindmix" => Some(StepGoal::Finish),
            _ => None,
        } {
            self.tutorial_confirm_from(lesson, action);
        }
        self.notice(format!("{name} staat klaar in PROEF."));
    }

    fn can_start_local_proef(&self) -> bool {
        self.live_agent_draft.is_none()
            && self.pending_change.is_none()
            && !self.pending
            && !self.queued
            && self.master_job.is_none()
            && self.take.is_none()
            && self.audio_capture.is_none()
            && !self.voice_mic.busy()
    }

    fn can_offer_kamerband(&self) -> bool {
        self.can_start_local_proef()
    }

    fn offer_kamerband(&mut self, ctx: &Context, feel: RoomFeel) {
        if self.can_offer_kamerband() {
            let action = nada_agent::StudioAction {
                room_band: Some(feel.slug().into()),
                ..Default::default()
            };
            self.apply_studio_actions_inner(ctx, &[action], None);
        }
    }

    fn can_offer_compass(&self) -> bool {
        self.compass_job.is_none() && self.can_start_local_proef()
    }

    fn offer_compass(&mut self, ctx: &Context, doc: &Arc<Document>, action: CompassAction) {
        if !self.can_offer_compass() {
            return;
        }
        let mut next = doc.project.clone();
        let dir = doc.dir.clone();
        let apply = move || {
            let summary = apply_compass_action(&mut next, &dir, action)?;
            Ok((next, summary))
        };
        if matches!(
            action,
            CompassAction::BalanceMix | CompassAction::FinishForSharing
        ) {
            // These actions render audio for measurement. Keep the controls responsive.
            let (send, reply) = std::sync::mpsc::channel();
            self.compass_job = Some(CompassJob {
                base: doc.clone(),
                reply,
            });
            self.notice("Luisterkompas beluistert je mix…");
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(apply());
                ctx.request_repaint();
            });
        } else {
            self.finish_compass(doc, apply());
        }
    }

    fn poll_compass(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = &self.compass_job else {
            return;
        };
        let result = match job.reply.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("Luisterkompas kon je mix niet beluisteren.".into())
            }
        };
        let base = job.base.clone();
        self.compass_job = None;
        self.finish_compass(&base, result);
    }

    fn finish_compass(&mut self, base: &Arc<Document>, result: Result<(Project, String), String>) {
        let staged = result.and_then(|(next, text)| {
            if !self.can_start_local_proef() {
                return Err("Rond je huidige opname of proef af en probeer opnieuw.".into());
            }
            if next == base.project {
                self.notice(text);
                return Ok(());
            }
            self.stage_project_proef(
                base,
                next,
                0.,
                None,
                Some(guide::ProefSummary {
                    band_deltas: None,
                    title: "Luisterkompas",
                    text,
                }),
            )?;
            self.notice("Luisterkompas staat klaar in PROEF.");
            Ok(())
        });
        if let Err(error) = staged {
            self.error(error);
        }
    }

    fn stage_project_proef(
        &mut self,
        doc: &Document,
        candidate: Project,
        beat: f64,
        module: Option<nada_agent::GuideModule>,
        summary: Option<guide::ProefSummary>,
    ) -> Result<(), String> {
        if candidate == doc.project {
            return Ok(());
        }
        let proposed_text = project_io::edited_text(doc, &candidate)?;
        self.install_project_proef(
            Box::new(PendingChange {
                dir: doc.dir.clone(),
                original_text: doc.text.clone(),
                diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
                proposed_text,
                generated_files: vec![],
                wrote_full_project: false,
            }),
            beat,
            module,
            summary,
            true,
        )
    }

    fn install_project_proef(
        &mut self,
        change: Box<PendingChange>,
        beat: f64,
        module: Option<nada_agent::GuideModule>,
        summary: Option<guide::ProefSummary>,
        autoplay: bool,
    ) -> Result<(), String> {
        if self.live_agent_draft.is_some()
            || self.pending_change.is_some()
            || self.pending
            || self.voice_mic.busy()
        {
            return Err("Rond je huidige opname of proef af en probeer opnieuw.".into());
        }
        if self
            .doc
            .as_ref()
            .is_none_or(|doc| doc.dir != change.dir || doc.text != change.original_text)
        {
            return Err("Je stuk is intussen gewijzigd. Probeer opnieuw.".into());
        }
        self.pending_change = Some(change);
        self.prepare_proef(beat, module, summary);
        self.autoplay_change(autoplay);
        Ok(())
    }

    fn prepare_proef(
        &mut self,
        beat: f64,
        module: Option<nada_agent::GuideModule>,
        summary: Option<guide::ProefSummary>,
    ) {
        self.guide.proef = self
            .pending_change
            .as_ref()
            .map(|change| guide::GuideProef {
                text: change.proposed_text.clone(),
                beat,
                heard_before: false,
                listening_before: None,
                module,
                summary,
            });
        self.keep_conflict = None;
    }

    fn revise_change(
        change: &mut PendingChange,
        proof: &mut Option<guide::GuideProef>,
        text: String,
    ) {
        Self::revise_proof(proof, &change.proposed_text, &text);
        change.diff = nada_agent::ProjectDiff::between(&change.original_text, &text);
        change.proposed_text = text;
    }

    fn revise_proof(proof: &mut Option<guide::GuideProef>, original: &str, revised: &str) {
        if original != revised
            && let Some(proof) = proof.as_mut().filter(|proof| proof.text == original)
        {
            proof.text = revised.to_owned();
            proof.heard_before = false;
            proof.listening_before = None;
            proof.summary = None;
        }
    }

    fn autoplay_change(&mut self, autoplay: bool) {
        if autoplay {
            self.hear_change(true);
        } else if self.hear_after {
            self.restore_heard_project();
        }
    }

    /// Hear the assistant's draft (`true`) or the project as it is (`false`).
    fn hear_change(&mut self, after: bool) {
        use nada_core::live::ListenReceipt;
        if self.live_agent_draft.is_some() {
            return;
        }
        if let Some(change) = &self.pending_change
            && let (Some(base), Ok(next)) = (&self.doc, Project::parse(&change.proposed_text))
        {
            let (before, shown) = if after {
                (&base.project, &next)
            } else {
                (&next, &base.project)
            };
            self.live_glow
                .ignite(live_glow::diff_projects(before, shown));
        }
        let after_tag = after.then(|| self.tutorial_listen_after()).flatten();
        let voice_comparison = matches!(
            self.tutorial_goal(),
            Some(StepGoal::Agent | StepGoal::ProofChoice)
        ) && self.tutorial_voice_proof_matches();
        if matches!(self.audition.owner(), Some(AuditionOwner::EarGlimpse(_))) {
            self.stop_all_auditions();
        }
        self.invalidate_proposal_graph();
        self.hear_after = after;
        if !after {
            self.proposal_document = None;
        }
        if let Some((change, proof)) = self
            .pending_change
            .as_ref()
            .zip(self.guide.proef.as_mut())
            .filter(|(change, proof)| change.proposed_text == proof.text)
        {
            let beat = proof.beat;
            let draft = after.then(|| change.proposed_text.clone());
            let original_tag = (!after).then(next_barrier_tag);
            if let Some(tag) = original_tag {
                proof.listening_before = Some((tag, self.panic_generation));
            }
            self.stop_all_auditions();
            let starts_transport = !self.running;
            self.running = true;
            self.follow_suspended = false;
            self.position.beat = beat;
            let receipt = original_tag
                .map(|tag| {
                    if voice_comparison {
                        ListenReceipt::Voice(tag)
                    } else {
                        ListenReceipt::Rendered(tag)
                    }
                })
                .or_else(|| after_tag.map(ListenReceipt::Voice))
                .or_else(|| voice_comparison.then(|| ListenReceipt::Voice(next_barrier_tag())));
            let current = self.next_proposal_graph();
            self.proposal_starts_transport = starts_transport;
            self.send(Command::ListenChange(
                draft,
                beat,
                self.panic_generation,
                receipt,
                current,
            ));
        } else if self.audition.guide_card().is_some() {
            self.stop_all_auditions();
        } else {
            self.restore_heard_project();
        }
    }

    fn studio_document(&mut self) -> Option<Arc<Document>> {
        let saved = self.doc.clone()?;
        self.heard_document(&saved).or(Some(saved))
    }

    /// Reuse the parsed proposal across frames and controls while its text is unchanged.
    fn heard_document(&mut self, saved: &Arc<Document>) -> Option<Arc<Document>> {
        if let Some(live) = &self.live_agent_draft {
            return Some(live.doc.clone());
        }
        let Some(change) = self.pending_change.as_ref().filter(|_| self.hear_after) else {
            self.proposal_document = None;
            return Some(saved.clone());
        };
        if let Some(doc) = self.proposal_document.as_ref()
            && doc.dir == saved.dir
            && doc.text == change.proposed_text
        {
            return Some(doc.clone());
        }
        let project = Project::parse(&change.proposed_text).ok()?;
        let doc = Arc::new(saved.with_committed(change.proposed_text.clone(), project));
        self.proposal_document = Some(doc.clone());
        Some(doc)
    }

    fn edit_heard_project(&mut self, base: &Arc<Document>, project: Project, commit: bool) {
        if self.live_agent_draft.is_some() {
            if commit {
                self.notice("Stop Agent Nada om deze laag zelf te bewerken");
            }
            return;
        }
        if self.pending_change.is_some() && self.hear_after {
            if commit {
                self.commit_heard_project(base, &project);
            } else if self.preview_due() {
                match project.to_text() {
                    Ok(text) => {
                        self.preview_at = Some(Instant::now());
                        self.send(Command::PreviewText(text));
                    }
                    Err(error) => self.error(error),
                }
            }
        } else if commit {
            self.edit(base, project);
        } else {
            self.preview(base, || project);
        }
    }

    fn commit_heard_project(&mut self, base: &Document, project: &Project) -> bool {
        self.preview_at = None;
        match project_io::edited_text(base, project) {
            Ok(text) => {
                if let Some(change) = &mut self.pending_change {
                    Self::revise_change(change, &mut self.guide.proef, text);
                    self.restore_heard_project();
                    true
                } else {
                    false
                }
            }
            Err(error) => {
                self.error(error);
                false
            }
        }
    }

    fn invalidate_proposal_graph(&mut self) {
        if let Some(current) = self.proposal_graph.take() {
            let started = current.revoke();
            if std::mem::take(&mut self.proposal_starts_transport) && !started {
                self.running = false;
            }
        }
    }

    fn next_proposal_graph(&mut self) -> Arc<nada_core::live::ProposalToken> {
        self.invalidate_proposal_graph();
        let current = Arc::new(nada_core::live::ProposalToken::default());
        self.proposal_graph = Some(current.clone());
        current
    }

    fn restore_heard_project(&mut self) {
        self.invalidate_proposal_graph();
        if let (Some(live), Some(base)) = (&self.live_agent_draft, &self.doc) {
            self.send(Command::LiveAgentPreview {
                base: base.clone(),
                doc: live.doc.clone(),
                current: live.current.clone(),
            });
            return;
        }
        match (&self.pending_change, self.hear_after) {
            (Some(change), true) => {
                let text = change.proposed_text.clone();
                let current = self.next_proposal_graph();
                self.send(Command::PreviewProposal(text, current));
            }
            _ => self.send(Command::Restore),
        }
    }

    fn send_refresh_if_worker_stale(&mut self) {
        let stale = match (&self.doc, &self.saved) {
            (Some(_), None) => true,
            (Some(doc), Some(saved)) => {
                std::fs::read_to_string(doc.dir.join(nada_core::PROJECT_FILE))
                    .ok()
                    .is_some_and(|disk| disk != saved.text)
            }
            _ => false,
        };
        if stale {
            if self.pending {
                self.pending_refreshes += 1;
            } else {
                self.pending = true;
            }
            self.send(Command::Refresh);
        }
    }

    fn start_record_mode(&mut self, rec: &str, lesson: Option<StepSnapshot>) {
        match rec {
            "stop" => {
                self.finish_voice_mic();
                if self.audio_capture.is_some() {
                    self.audio(AudioCommand::FinishCapture);
                }
                if self.take.is_some() {
                    self.play(false);
                }
            }
            "notes" => {
                self.capture_mode = CaptureMode::Notes;
                if self.audio_capture.is_none() && self.take.is_none() {
                    self.record_from(false, lesson);
                }
            }
            "audio" => {
                self.capture_mode = CaptureMode::Audio;
                if self.audio_capture.is_none() && self.take.is_none() {
                    self.record_from(false, lesson);
                }
            }
            "sketch" if self.audio_capture.is_none() && self.take.is_none() => {
                self.record_from(true, lesson);
            }
            _ => {}
        }
    }

    pub(crate) fn can_keep_proef(&self) -> bool {
        self.pending_change
            .as_ref()
            .zip(self.guide.proef.as_ref())
            .is_none_or(|(change, proof)| proof.text != change.proposed_text || proof.heard_before)
    }

    pub(crate) fn keep_change(&mut self, force: bool) -> Option<(String, String)> {
        if self.is_recording_any() {
            self.notice("Stop eerst je opname voordat je het voorstel in je stuk zet.");
            return None;
        }
        if self.live_agent_draft.is_some() {
            return None;
        }
        if self.pending || self.queued {
            self.notice("Je bewerking wordt opgeslagen…");
            return None;
        }
        if !self.can_keep_proef() {
            self.notice("Luister eerst naar je huidige stuk");
            return None;
        }
        let own_voice = self.tutorial_voice_proof_matches();
        let one_tone = self.tutorial_vorm_proof_matches();
        let lesson_title = self.proef_summary().map(|s| s.title);
        let change = self.pending_change.take()?;
        let had_proposal_graph = self.proposal_graph.is_some();
        self.invalidate_proposal_graph();
        let result = if force {
            change.force_commit().map(|changed| {
                (
                    change.proposed_text.clone(),
                    change.proposed_text.clone(),
                    changed,
                )
            })
        } else {
            change
                .commit_with_base()
                .map(|(changed, pre_disk, post_disk)| (pre_disk, post_disk, changed))
        };
        match result {
            Ok((pre_disk, post_disk, _)) => {
                change.remove_unreferenced_media(Some(&post_disk));
                self.tutorial_proof_choice(lesson_title, true, own_voice, one_tone);
                self.proposal_document = None;
                if self.spatial_drag.take().is_some() {
                    self.spatial_open = false;
                }
                let guide_proef = self
                    .guide
                    .proef
                    .take()
                    .filter(|proof| proof.text == change.proposed_text);
                if let Some(module) = guide_proef.as_ref().and_then(|proof| proof.module.as_ref()) {
                    if self.guide.active_module.as_ref() == Some(module) {
                        self.complete_guide_module();
                    } else if !self.guide.completed_modules.contains(module) {
                        self.guide.completed_modules.push(module.clone());
                    }
                }
                self.keep_conflict = None;
                if let (Some(doc), Ok(proj)) = (&self.doc, Project::parse(&post_disk)) {
                    let doc = doc.clone();
                    self.tutorial_edit(&doc.project, &proj);
                    self.doc = Some(Arc::new(doc.with_committed(post_disk.clone(), proj)));
                }
                self.send(Command::Restore);
                self.send_refresh_if_worker_stale();
                self.notice(if guide_proef.is_some() {
                    "Proef bewaard · één stap voor Ongedaan maken"
                } else {
                    "Voorstel van Agent Nada bewaard (één stap voor Ongedaan maken)"
                });
                Some((pre_disk, post_disk))
            }
            Err(error) => {
                self.keep_conflict = Some(error.clone());
                self.pending_change = Some(change);
                if had_proposal_graph {
                    self.restore_heard_project();
                }
                self.error(error);
                None
            }
        }
    }

    fn discard_change(&mut self) {
        if self.live_agent_draft.is_some() {
            return;
        }
        if self.pending_change.is_some() {
            self.invalidate_proposal_graph();
            let title = self.proef_summary().map(|s| s.title);
            self.tutorial_proof_choice(title, false, self.tutorial_voice_proof_matches(), false);
        }
        self.proposal_document = None;
        if self.master_job.as_ref().is_some_and(|job| job.from_pending) {
            self.master_job = None;
            self.pending_exports_after_master.clear();
        }
        if let Some(change) = self.pending_change.take() {
            if self.spatial_drag.take().is_some() {
                self.spatial_open = false;
            }
            self.guide.proef = None;
            change.discard();
            self.hear_change(false);
        }
        self.keep_conflict = None;
    }

    fn cancel_stage(&mut self) {
        if let Some(job) = self.stage_job.take() {
            job.cancel.store(true, Ordering::Release);
        }
    }

    fn poll_stage(&mut self) {
        let mut done = None;
        if let Some(job) = &mut self.stage_job {
            while let Ok(reply) = job.reply.try_recv() {
                match reply {
                    cloud::Staging::Progress(p) => job.progress = Some(p),
                    cloud::Staging::Done(result) => done = Some(result),
                }
            }
        }
        let Some(result) = done else {
            return;
        };
        let job = self.stage_job.take().unwrap();
        match result {
            Ok(outcome) => {
                let count = outcome.sounds.len();
                for sound in outcome.sounds {
                    self.staged.push(panels::staged_take(sound, job.tempo));
                }
                let mut note = format!(
                    "{count} take{} to audition",
                    if count == 1 { "" } else { "s" }
                );
                if !outcome.failed_takes.is_empty() {
                    note.push_str(&format!(" · {} failed", outcome.failed_takes.len()));
                }
                self.notice(note);
            }
            Err(error) => {
                self.sound.error = Some(error.clone());
                self.error(error);
            }
        }
    }

    fn poll_export(&mut self, ctx: &Context) {
        while let Some(reply) = self.export_job.as_ref().and_then(|job| job.try_recv().ok()) {
            match reply {
                ExportReply::Progress(p) => {
                    if let Some(state) = &mut self.export {
                        state.progress = Some(p);
                    }
                }
                ExportReply::Done(result, lesson) => {
                    self.export_job = None;
                    match result {
                        Ok(text) => {
                            self.export = None;
                            self.tutorial_confirm_from(lesson, StepGoal::Finish);
                            self.notice(text);
                        }
                        Err(error) => {
                            if let Some(state) = &mut self.export {
                                state.progress = None;
                                state.error = Some(error.clone());
                            }
                            self.error(error);
                        }
                    }
                    self.drain_queued_exports(ctx);
                }
            }
        }
    }

    /// Move the console's meters on by the time since the last frame.
    fn feed_meters(&mut self) {
        let dt = self.meter_clock.elapsed().as_secs_f32().min(0.25);
        self.meter_clock = Instant::now();
        let position = &self.position;
        let rms = |i: usize| position.rms.get(i).copied().unwrap_or_default();
        self.meters.update("master", position.master, rms(0), dt);
        for (i, (name, peak)) in position
            .track_names
            .iter()
            .zip(&position.tracks)
            .enumerate()
        {
            let key = mixer::meter_key(&Channel::Track(name.clone()));
            self.meters.update(&key, *peak, rms(1 + i), dt);
        }
        let first = 1 + position.tracks.len();
        for (i, (name, peak)) in position
            .return_names
            .iter()
            .zip(&position.returns)
            .enumerate()
        {
            let key = mixer::meter_key(&Channel::Return(name.clone()));
            self.meters.update(&key, *peak, rms(first + i), dt);
        }
    }

    fn notice(&mut self, text: impl Into<String>) {
        self.status = display_nl::plain_text(&text.into()).into_owned();
        self.fault = false;
    }
    fn error(&mut self, text: impl Into<String>) {
        self.closing = None;
        self.status = display_nl::plain_text(&text.into()).into_owned();
        self.fault = true;
    }
    fn audio(&self, command: AudioCommand) {
        let _ = self.audio.send(command);
    }
    fn send(&self, command: Command) {
        let _ = self.file.send(command);
    }
    fn open_document(&mut self, path: PathBuf) {
        self.replace_document(Command::Open(path));
    }

    fn replace_document(&mut self, command: Command) {
        if self.start_requested || self.project_replacement.is_some() || self.obsidian.creating {
            return;
        }
        if self.doc.is_some() {
            self.cancel_ask();
        }
        self.invalidate_proposal_graph();
        self.cancel_remainder();
        self.compass_job = None;
        self.obsidian.creating = true;
        self.project_replacement = Some(command);
        self.stop_all_auditions();
        self.drain_project_capture();
        self.finish_project_replacement();
    }

    fn cancel_project_replacement(&mut self) {
        let Some(command) = self.project_replacement.take() else {
            return;
        };
        if let Command::Barrier(tag, _) = command
            && self
                .pending_post_load_actions
                .as_ref()
                .is_some_and(|post| post.tag == tag)
            && let Some(post) = self.pending_post_load_actions.take()
            && let Some(draft) = post.carried_draft
        {
            draft.discard();
        }
        self.start_create_failed();
    }

    fn is_recording_any(&self) -> bool {
        self.audio_capture.is_some()
            || self.take.is_some()
            || self.voice_mic.busy()
            || !self.waiting_note_takes.is_empty()
    }

    fn capture_or_save_pending(&self) -> bool {
        self.is_recording_any() || self.pending || self.queued || self.capture_save.is_some()
    }

    fn close_work_pending(&self) -> bool {
        self.capture_or_save_pending()
            || self.start_requested
            || self.obsidian.creating
            || self.remainder.is_some()
    }

    fn request_window_close(&mut self, ctx: &Context) {
        if self.closing == Some(WindowClose::Ready) {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.closing.is_none() {
            self.closing = Some(WindowClose::Waiting);
            self.pending_record = None;
            self.poll_audio(ctx);
            self.drain_project_capture();
        }
    }

    fn finish_window_close(&mut self, ctx: &Context) {
        if let Some(closing) = self.closing {
            if self.close_work_pending() {
                if closing == WindowClose::Flushed {
                    self.closing = Some(WindowClose::Waiting);
                    ctx.request_repaint();
                }
            } else if closing == WindowClose::Waiting {
                let tag = next_barrier_tag();
                if self.file.send(Command::CloseBarrier(tag)).is_ok() {
                    self.closing = Some(WindowClose::Flushing(tag));
                } else {
                    self.error("Je wijzigingen konden niet worden bewaard.");
                    ctx.request_repaint();
                }
            } else if closing == WindowClose::Flushed {
                self.closing = Some(WindowClose::Ready);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn recording_channel(&self, channel: &Channel) -> bool {
        let Channel::Track(name) = channel else {
            return false;
        };
        self.take.as_ref().is_some_and(|take| take.channel == *name)
            || self
                .audio_progress
                .as_ref()
                .is_some_and(|(track, ..)| track == name)
            || self.voice_mic.recording_track() == Some(name.as_str())
    }

    fn drain_project_capture(&mut self) {
        self.finish_voice_mic();
        if self.audio_capture.is_some() || self.take.is_some() {
            self.set_transport(false);
        }
    }

    fn finish_project_replacement(&mut self) {
        if !self.pending
            && !self.is_recording_any()
            && self.capture_save.is_none()
            && let Some(command) = self.project_replacement.take()
        {
            if matches!(command, Command::Barrier(..)) {
                self.pending = true;
            }
            self.send(command);
        }
    }

    fn capture_moment(&mut self, slot: MomentSlot) {
        let Some(doc) = self.doc.as_ref() else {
            return;
        };
        // While an edit is saving, the on-screen project can be ahead of its committed text.
        let committed = self.pending.then(|| Project::parse(&doc.text)).transpose();
        match committed.and_then(|project| {
            self.moments.capture(
                slot,
                project.as_ref().unwrap_or(&doc.project),
                Some(&doc.dir),
                None,
            )
        }) {
            Ok(entry) => {
                if slot == MomentSlot::A {
                    self.tutorial_action(StepGoal::MomentCapture);
                }
                self.notice(format!(
                    "{} vastgelegd",
                    display_nl::moment_label_nl(&entry)
                ));
            }
            Err(error) => self.error(error),
        }
    }

    fn recall_moment(&mut self, slot: MomentSlot) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        if self.live_agent_draft.is_some() {
            self.notice("Stop Agent Nada om deze laag zelf te bewerken");
            return;
        }
        let switched = self.moments.active.is_some_and(|last| {
            matches!(
                (last, slot),
                (MomentSlot::A, MomentSlot::B) | (MomentSlot::B, MomentSlot::A)
            ) && self
                .moments
                .get(last)
                .zip(self.moments.get(slot))
                .is_some_and(|(x, y)| x.toml != y.toml)
        });
        match self.moments.recall(slot) {
            Ok(project) => {
                self.replace_audition_project();
                self.invalidate_proposal_graph();
                self.hear_after = false;
                if project.plan != doc.project.plan {
                    self.guide.selected_step = None;
                    self.guide.detour = None;
                }
                self.edit(&doc, project);
                if switched {
                    self.tutorial_action(StepGoal::MomentRecall);
                }
                self.notice(format!("Moment {} geladen", slot.label()));
            }
            Err(error) => self.error(error),
        }
    }

    fn clear_moment(&mut self, slot: MomentSlot) {
        if let Some(doc) = &self.doc {
            match self.moments.clear(slot, Some(&doc.dir)) {
                Ok(()) => self.notice(format!("Moment {} gewist", slot.label())),
                Err(error) => self.error(error),
            }
        }
    }

    fn sync_moment_selection(&mut self) {
        if let Some(entry) = self.moments.active.and_then(|slot| self.moments.get(slot))
            && self
                .doc
                .as_ref()
                .is_none_or(|doc| doc.project.to_text().is_ok_and(|text| text != entry.toml))
        {
            self.moments.active = None;
        }
    }

    fn return_to_start(&mut self, ctx: &Context) {
        if self.start_requested || self.obsidian.creating {
            return;
        }
        self.cancel_ask();
        self.reset_live_memory();
        self.cancel_remainder();
        self.start_requested = true;
        self.drain_project_capture();
        self.finish_return_to_start(ctx);
    }

    fn finish_return_to_start(&mut self, ctx: &Context) {
        if !self.start_requested || self.capture_or_save_pending() {
            return;
        }
        self.start_requested = false;
        self.tutorial_reset();
        self.panic_silence();
        self.reset_guide_modules();
        self.close_sound_lab();
        self.studio_sound_lab = false;
        if self.doc.is_some() {
            self.reset_agent_chat();
            self.reset_kweek_document(false);
        } else {
            self.cancel_ask();
        }
        self.cancel_stage();
        self.discard_change();
        self.close_agent_nada(ctx);
        self.track = None;
        self.clip = None;
        self.send_selected_track();
        self.doc = None;
        self.moments = MomentBank::default();
        self.saved = None;
        self.selection_before_rename = None;
        self.position = Position::default();
        self.audio(AudioCommand::OrganismProject(None));
        self.main_mode = MainMode::Studio;
        self.songkits_open = false;
        self.set_sounds_drawer(false);
        self.reset_start_audio();
        self.dialog = None;
        self.export = None;
        self.notice("");
        self.send(Command::Close);
    }

    fn edit(&mut self, base: &Arc<Document>, project: Project) {
        self.try_edit(base, project);
    }

    fn try_edit(&mut self, base: &Arc<Document>, project: Project) -> bool {
        if self.live_agent_draft.is_some() {
            self.notice("Stop Agent Nada om deze laag zelf te bewerken");
            return false;
        }
        if self.is_displayed_proposal(base) {
            return self.commit_heard_project(base, &project);
        }
        if self
            .doc
            .as_ref()
            .is_some_and(|doc| base.dir != doc.dir || base.text != doc.text)
        {
            return false;
        }
        if project == base.project {
            self.send(Command::Restore);
        } else {
            self.tutorial_edit(&base.project, &project);
            // The next edit starts from what the interface already shows.
            self.doc = Some(Arc::new(base.with_project(project.clone())));
            self.refresh_grondtoon();
            if self.pending {
                self.queued = true;
            } else {
                self.pending = true;
                self.send(Command::Edit(base.clone(), Box::new(project)));
            }
        }
        self.preview_at = None;
        true
    }

    fn reine_klank_switch(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let active = reine_klank(&doc.project);
        let help = "Stem de tonen op de grondtoon, zodat samenklanken rustiger klinken.";
        let response = gold_switch(ui, "Reine klank", active);
        self.paint_transport_glow(ui, response.rect, live_glow::TransportControl::Tuning);
        spotlight(ui, SpotlightTarget::ReineKlank, response.rect);
        self.note_hover(&response, "Reine klank", help, None);
        if response.on_hover_text(help).clicked() {
            let mut project = doc.project.clone();
            project.tuning = (!active).then(|| TuningSystem::Shruti22.slug().into());
            self.edit(doc, project);
        }
    }
    fn is_displayed_proposal(&self, base: &Arc<Document>) -> bool {
        self.hear_after
            && self
                .pending_change
                .as_ref()
                .is_some_and(|p| p.dir == base.dir && p.proposed_text == base.text)
    }

    fn preview_due(&self) -> bool {
        !self.pending
            && self
                .preview_at
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(70))
    }
    fn preview(&mut self, base: &Arc<Document>, project: impl FnOnce() -> Project) {
        if self.live_agent_draft.is_some() {
            return;
        }
        if self.is_displayed_proposal(base) {
            self.edit_heard_project(base, project(), false);
            return;
        }
        if self.preview_due() {
            self.preview_at = Some(Instant::now());
            self.send(Command::Preview(base.clone(), Box::new(project())));
        }
    }
    fn select(&mut self, track: Channel, clip: Option<usize>) {
        self.mark_manual_selection();
        self.set_selection(track, clip);
    }

    fn set_selection(&mut self, track: Channel, clip: Option<usize>) {
        self.clips_selected.clear();
        if let (Channel::Track(name), Some(index)) = (&track, clip) {
            self.clips_selected.insert((name.clone(), index));
        }
        if self.track.as_ref() != Some(&track) || self.clip != clip {
            self.last_hover_info = None;
            self.rack_probe_target = None;
            if let Some(pitch) = self.piano.pressed_key() {
                self.audio(AudioCommand::Key(pitch, None));
            }
            self.piano.change_clip();
        }
        self.track = Some(track);
        self.clip = clip;
        self.section = None;
        self.send_selected_track();
    }
    fn send_selected_track(&self) {
        self.audio(AudioCommand::Select(match &self.track {
            Some(Channel::Track(name)) => Some(name.clone()),
            _ => None,
        }));
        let dynamics = self
            .doc
            .as_ref()
            .zip(self.track.as_ref())
            .map(|(doc, channel)| {
                channel
                    .fx(&doc.project)
                    .iter()
                    .filter(|d| matches!(d.kind.as_str(), "compressor" | "limiter"))
                    .map(|d| d.name.clone().unwrap_or_else(|| d.kind.clone()))
                    .collect::<Vec<_>>()
            });
        self.audio(AudioCommand::Watch(
            self.track.clone().filter(|_| dynamics.is_some()),
            dynamics.unwrap_or_default(),
        ));
    }
    fn play(&mut self, on: bool) {
        self.play_from(on, self.tutorial_input_stamp());
    }

    fn play_from(&mut self, on: bool, lesson: Option<StepSnapshot>) {
        if on {
            self.tutorial_play_request(lesson);
            if self.tutorial_goal() == Some(StepGoal::Play)
                && self
                    .tutorial_context()
                    .is_some_and(|(key, ..)| key.bead == nada_core::journey::JourneyId::Vuur)
            {
                self.seek(0.);
            }
            self.stop_all_auditions();
        } else if self.audition.guide_card().is_some()
            || matches!(self.audition.owner(), Some(AuditionOwner::EarGlimpse(_)))
        {
            self.stop_all_auditions();
            if !self.running {
                return;
            }
        }
        self.set_transport(on);
    }

    fn set_transport(&mut self, on: bool) {
        self.proposal_starts_transport = false;
        if on {
            self.release_audition(&AuditionOwner::VoiceGround);
        }
        self.running = on;
        if !on {
            self.panic_generation += 1;
            self.live_memory.release_keys();
            self.audio(AudioCommand::CancelListen(self.panic_generation));
        }
        self.audio(AudioCommand::Play(on));
        if !on {
            if self.audio_capture.is_some() && self.audio.send(AudioCommand::FinishCapture).is_err()
            {
                self.error("Je opname kon niet worden afgerond.");
            }
            self.finish_notes();
            self.seek(self.cue);
        } else {
            self.follow_suspended = false;
        }
    }
    fn panic_silence(&mut self) {
        let restore_saved =
            self.hear_after || self.proposal_graph.is_some() || self.preview_at.is_some();
        self.panic_generation += 1;
        self.pending_record = None;
        self.cancel_journey_echo();
        self.hear_after = false;
        self.proposal_document = None;
        self.invalidate_proposal_graph();
        self.silence_agent_canvas();
        self.compass_job = None;
        self.running = false;
        if restore_saved {
            self.stop_all_auditions();
            self.clear_canvas_gestures();
        } else {
            self.cancel_gestures();
        }
        self.cancel_start_sketch();
        self.suspend_paint_bow();
        self.monitoring = false;
        // Un-solo the current graph while the file worker prepares the saved one.
        self.audio(AudioCommand::Panic(self.panic_generation));
        if restore_saved {
            self.send(Command::Restore);
        }
        self.finish_voice_mic();
        if self.audio_capture.is_some() {
            self.audio(AudioCommand::FinishCapture);
        }
        self.finish_notes();
    }

    fn transport_stop(&mut self) {
        if self.running {
            self.stop_all_auditions();
            if self.running {
                self.play(false);
            }
        } else {
            self.panic_silence();
            self.locate(0.);
            self.timeline_scroll.x = 0.;
        }
    }

    fn locate(&mut self, beat: f64) {
        self.cue = beat.max(0.);
        self.seek(self.cue);
    }
    fn seek(&mut self, beat: f64) {
        self.position.beat = beat.max(0.);
        self.audio(AudioCommand::Seek(self.position.beat));
    }
    fn set_loop(&self) {
        self.audio(AudioCommand::Loop(
            self.looping.then(|| self.loop_range.clone()),
        ));
    }
    fn beat(&self, b: f64) -> f64 {
        if self.snap && self.pulse {
            (b * 4.).round() * 0.25
        } else {
            b
        }
    }
    fn grid_min(&self) -> f64 {
        if self.snap && self.pulse { 0.25 } else { 0.001 }
    }
    fn peak(&self, channel: &Channel) -> [f32; 2] {
        match channel {
            Channel::Master => Some(&self.position.master),
            Channel::Track(name) => self
                .position
                .track_names
                .iter()
                .position(|n| n == name)
                .and_then(|i| self.position.tracks.get(i)),
            Channel::Return(name) => self
                .position
                .return_names
                .iter()
                .position(|n| n == name)
                .and_then(|i| self.position.returns.get(i)),
        }
        .copied()
        .unwrap_or_default()
    }
    fn history(&mut self, redo: bool) {
        if self.live_agent_draft.is_some() {
            self.cancel_ask();
            return;
        }
        if self.pending_change.is_some() {
            self.discard_change();
            self.notice("Voorstel weggegooid");
            return;
        }
        if self.doc.is_some() && !self.pending {
            self.pending = true;
            self.send(Command::Undo(redo));
        }
    }

    fn record(&mut self, sketch: bool) {
        self.record_from(sketch, self.tutorial_entry());
    }

    fn record_from(&mut self, sketch: bool, lesson: Option<StepSnapshot>) {
        if self.obsidian.creating
            || self.start_requested
            || self.closing.is_some()
            || self.capture_save.is_some()
        {
            return;
        }
        if self.voice_mic.busy() {
            self.finish_voice_mic();
            return;
        }
        let Some(doc) = self.doc.clone() else {
            return;
        };
        if self.audio_capture.is_some() {
            self.audio(AudioCommand::FinishCapture);
            return;
        }
        if self.take.is_some() {
            self.play(false);
            return;
        }
        let displayed = self.heard_document(&doc).unwrap_or_else(|| doc.clone());
        let name = self
            .armed
            .clone()
            .filter(|name| {
                doc.project.tracks.contains_key(name) || displayed.project.tracks.contains_key(name)
            })
            .or_else(|| match &self.track {
                Some(Channel::Track(name)) => Some(name.clone()),
                _ => None,
            });
        if !sketch
            && self.capture_mode == CaptureMode::Audio
            && name
                .as_ref()
                .is_some_and(|name| !doc.project.tracks.contains_key(name))
        {
            self.notice(
                "Zet het voorstel eerst in je stuk voordat je op dit nieuwe spoor opneemt.",
            );
            return;
        }
        if self.live_agent_draft.is_some() {
            self.notice("Stop Agent Nada om op dit spoor op te nemen");
            return;
        }
        if !sketch {
            self.armed = name.clone();
        }
        if sketch || self.capture_mode == CaptureMode::Audio {
            if !sketch && name.is_none() {
                self.error("Kies een audio- of instrumentspoor om op te nemen.");
                return;
            }
            self.stop_all_auditions();
            let start = self.position.beat;
            if !sketch && self.running {
                self.play(false);
            }
            self.capture_lesson = lesson;
            self.audio_progress = name
                .as_ref()
                .filter(|_| !sketch)
                .map(|name| (name.clone(), start, 0.));
            self.audio(AudioCommand::Capture(
                Some(doc),
                if sketch { None } else { name },
                start,
            ));
            self.audio_capture = Some(sketch);
            self.notice(if self.prefs.count_in && !sketch {
                "Aftellen"
            } else {
                "Invoer openen…"
            });
        } else if let Some(name) = name.filter(|name| {
            doc.project
                .tracks
                .get(name)
                .is_some_and(|t| t.instrument.is_some())
        }) {
            self.stop_all_auditions();
            let start = self.position.beat;
            let clip = (self.track == Some(Channel::Track(name.clone()))).then_some(self.clip).flatten()
                .filter(|i| matches!(doc.project.tracks[&name].clips.get(*i), Some(Clip::Notes(c)) if c.loop_beats.is_none() && c.start_beats <= start && start < c.start_beats + c.length_beats));
            let count = self.prefs.count_in.then(|| CountIn {
                remaining: doc.project.time_signature[0],
                next: Instant::now(),
                interval: audio::count_interval(&doc.project),
                click: audio::count_click(),
            });
            if self.running {
                self.play(false);
            }
            self.select(Channel::Track(name.clone()), clip);
            self.locate(start);
            if count.is_none() {
                self.play_from(true, lesson);
                self.notice("Noten opnemen…");
            }
            self.take = Some(CaptureNotes {
                channel: name,
                start,
                count,
                lesson,
                held: BTreeMap::new(),
                notes: Vec::new(),
                clip,
            });
        } else {
            self.error("Kies een spoor met een instrument om noten op te nemen.");
        }
    }

    fn record_event(
        &mut self,
        channel: &str,
        pitch: organism_keys::Pitch,
        value: Option<f64>,
        beat: f64,
    ) {
        let time = beat;
        let min = 0.001;
        let loop_range = self.looping.then(|| self.loop_range.clone());
        let Some(take) = self
            .take
            .as_mut()
            .filter(|take| take.channel == channel && take.count.is_none())
        else {
            return;
        };
        let key = (pitch.note, pitch.cents.to_bits());
        if let Some(velocity) = value {
            take.held.insert(key, (time, velocity));
        } else if let Some((start, velocity)) = take.held.remove(&key) {
            let end = if time < start {
                loop_range.map_or(time, |r| r.end)
            } else {
                time
            };
            take.notes.push(nada_core::TunedNote {
                ornament: Default::default(),
                start_beats: start,
                pitch: pitch.note,
                cents: pitch.cents,
                length_beats: (end - start).max(min),
                velocity,
            });
        }
    }

    fn reset_live_memory(&mut self) {
        self.live_memory.clear();
        self.live_memory_epoch = Instant::now();
    }

    fn live_memory_now(&self) -> f64 {
        self.live_memory_epoch.elapsed().as_secs_f64()
    }

    fn can_harvest_live_memory(&self, now_s: f64) -> bool {
        self.doc.is_some()
            && !self.start_requested
            && self.live_memory.recent_note_count(now_s) >= 2
    }

    fn harvest_live_memory(&mut self, now_s: f64) {
        if !self.can_harvest_live_memory(now_s) {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let mut project = doc.project.clone();
        let start = if self.running {
            self.position.beat
        } else {
            self.cue
        };
        let Some(mut phrase) = self.live_memory.harvest_last_phrase(
            project.tempo_bpm,
            bar_beats(&project),
            start,
            now_s,
        ) else {
            return;
        };
        let selected = match &self.track {
            Some(Channel::Track(name)) => project
                .tracks
                .get(name)
                .and_then(|track| track.instrument.as_ref())
                .filter(|device| {
                    device.kind != "drums"
                        || nada_core::project::parse_tuned_notes(&phrase.clip.notes).is_ok_and(
                            |notes| {
                                notes
                                    .iter()
                                    .all(|note| device.pads.contains_key(&note.pitch.to_string()))
                            },
                        )
                })
                .map(|_| name.clone()),
            _ => None,
        };
        let track_name = selected.unwrap_or_else(|| {
            let instrument = model::device("bansuri", &project.sounds);
            let name = model::add_track(&mut project, "bamboefluit", Some(instrument));
            project.tracks.get_mut(&name).unwrap().shruti_follow = Some(0.);
            name
        });
        let resolver = ShrutiResolver::from_project(&project);
        let track = project.tracks.get_mut(&track_name).unwrap();
        let follow = track.effective_shruti_follow() as f32;
        if resolver.is_active() && follow > 0. {
            use std::fmt::Write as _;
            if let Ok(mut notes) = nada_core::project::parse_tuned_notes(&phrase.clip.notes) {
                notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
                phrase.clip.notes.clear();
                let mut last_harvested = None;
                for note in notes {
                    let beat = phrase.clip.start_beats + note.start_beats;
                    let previous =
                        organism_keys::onset_before_new_note(track, beat, last_harvested);
                    let dir = organism_keys::direction(previous, note.pitch);
                    last_harvested = Some((beat, note.pitch));
                    let cents = (note.cents - resolver.cents_for(note.pitch, dir, follow))
                        .clamp(-1200., 1200.);
                    let _ = writeln!(
                        phrase.clip.notes,
                        "{} {}{cents:+}c {} {}",
                        note.start_beats, note.pitch, note.length_beats, note.velocity
                    );
                }
            }
        }
        let clips = &mut track.clips;
        let clip_index = clips.len();
        clips.push(Clip::Notes(phrase.clip));
        if let Err(error) = project.validate() {
            self.error(format!("Spel bewaren lukt niet. {error}"));
            return;
        }
        if !self.try_edit(&doc, project) {
            return;
        }
        self.select(Channel::Track(track_name.clone()), Some(clip_index));
        self.editor = Editor::Notes;
        self.reset_live_memory();
        self.notice(format!("{} bewaard op {}", phrase.summary_nl, track_name));
    }

    fn finish_notes(&mut self) {
        let Some(mut take) = self.take.take() else {
            return;
        };
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let end = self.position.beat;
        let min = 0.001;
        for ((pitch, cents), (start, velocity)) in take.held {
            take.notes.push(nada_core::TunedNote {
                ornament: Default::default(),
                start_beats: start,
                pitch,
                cents: f32::from_bits(cents),
                length_beats: (end - start).max(min),
                velocity,
            });
        }
        if take.notes.is_empty() {
            self.notice("Geen noten opgenomen");
            return;
        }
        self.waiting_note_takes.push_back((
            doc,
            model::RecordedNotes {
                track: take.channel,
                clip: take.clip,
                notes: take.notes,
            },
        ));
        self.flush_note_take();
    }

    fn flush_note_take(&mut self) {
        if self.pending || self.queued {
            return;
        }
        let Some((origin, take)) = self.waiting_note_takes.pop_front() else {
            return;
        };
        let open = self.doc.clone().filter(|doc| doc.dir == origin.dir);
        let base = open.as_ref().unwrap_or(&origin);
        let mut project = base.project.clone();
        let (track, index) = match take.place(&mut project) {
            Ok(placement) => placement,
            Err(error) => {
                self.notice(error);
                return;
            }
        };
        if open.is_some() {
            self.tutorial_edit(&base.project, &project);
            self.doc = Some(Arc::new(base.with_project(project.clone())));
            self.select(Channel::Track(track), Some(index));
            self.pending = true;
            self.preview_at = None;
        }
        self.send(Command::RecordNotes(base.clone(), Box::new(project), take));
    }

    fn advance_count(&mut self, ctx: &Context) {
        let Some(take) = self.take.as_mut() else {
            return;
        };
        let Some(count) = take.count.as_mut() else {
            return;
        };
        let now = Instant::now();
        if now < count.next {
            ctx.request_repaint_after(count.next - now);
        } else if count.remaining > 0 {
            let click = count.click.clone();
            let remaining = count.remaining;
            count.remaining -= 1;
            count.next += count.interval;
            ctx.request_repaint_after(count.next.saturating_duration_since(now));
            self.audition_oneshot(AuditionOwner::CountIn, click);
            self.notice(format!("Aftellen · {remaining}"));
        } else {
            let lesson = take.lesson;
            take.count = None;
            self.play_from(true, lesson);
            self.notice("Noten opnemen…");
        }
    }

    fn editor_keys(&self, ctx: &Context) -> bool {
        self.workspace_keys(ctx) && !(self.main_mode == MainMode::Studio && self.studio_sound_lab)
    }

    fn workspace_keys(&self, ctx: &Context) -> bool {
        !self.shortcuts_open
            && !self.tutorial_selector_open()
            && !self.text_owned_keys
            && !ctx.text_edit_focused()
            && !ctx.any_popup_open()
            && !self.settings
            && !self.agent_nada.focus
            && !self.agent_nada.masters_open
            && !self.songkits_open
            && self.dialog.is_none()
            && self.export.is_none()
    }

    /// Put `sound` into the selected Chimera track's first built-in archetype corner (or corner A),
    /// or summon a fresh Chimera track with `sound` in corner A if the active track isn't Chimera.
    pub(crate) fn assign_to_chimera(
        &mut self,
        doc: &Arc<Document>,
        mut project: Project,
        sound: &str,
    ) {
        use nada_core::devices::chimera::{Archetype, DEFAULT_CORNERS};
        use nada_core::project::Device;

        let active_chimera = match &self.track {
            Some(Channel::Track(track))
                if project
                    .tracks
                    .get(track)
                    .and_then(|t| t.instrument.as_ref())
                    .is_some_and(|d| d.kind == "chimera") =>
            {
                Some(track.clone())
            }
            _ => None,
        };
        let (track, corner_idx) = if let Some(track) = active_chimera {
            let device = project
                .tracks
                .get_mut(&track)
                .unwrap()
                .instrument
                .as_mut()
                .unwrap();
            let mut corners: Vec<String> = (0..4)
                .map(|i| {
                    device
                        .corners
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| DEFAULT_CORNERS[i].key().into())
                })
                .collect();
            let i = corners
                .iter()
                .position(|c| Archetype::from_key(c).is_some())
                .unwrap_or(0);
            corners[i] = sound.to_owned();
            device.corners = corners;
            (track, i)
        } else {
            let mut corners: Vec<String> = DEFAULT_CORNERS
                .into_iter()
                .map(|a| a.key().to_owned())
                .collect();
            corners[0] = sound.to_owned();
            let device = Device {
                kind: "chimera".into(),
                corners,
                ..Device::default()
            };
            let track = model::add_track(&mut project, "chimera", Some(device));
            (track, 0)
        };
        let letter = ["A", "B", "C", "D"][corner_idx];
        self.select(Channel::Track(track.clone()), None);
        self.editor = Editor::Devices;
        self.piano_focus = false;
        self.edit(doc, project);
        self.notice(format!(
            "{sound} staat in hoek {letter} van Kruisklank op {track}. Eén stap terug maakt dit ongedaan."
        ));
    }

    fn cancel_gestures(&mut self) {
        let restoring_audition =
            self.audition.guide_card().is_some() || self.ear_restores_project();
        self.stop_all_auditions();
        self.clear_canvas_gestures();
        if !restoring_audition {
            self.restore_heard_project();
        }
    }

    fn clear_canvas_gestures(&mut self) {
        self.field.drag_node = None;
        self.field.drag_link_from = None;
        self.arrange_gesture = None;
        self.ruler_zoom = None;
        self.hand_pan = false;
        self.timeline_box = None;
        self.automation_drag = None;
        self.spatial_drag = None;
        self.knob = None;
        self.rack_drag = None;
        self.fade_drag = None;
        self.track_drag = None;
        if let Some(pitch) = self.piano.dragged_pitch() {
            self.audio(AudioCommand::Key(pitch, None));
            self.audio(AudioCommand::Bend(0.));
        }
        self.piano.cancel();
        self.preview_at = None;
    }

    fn zoom_at(&mut self, multiplier: f32, pivot: f32) {
        let before = self.zoom;
        self.zoom = (before * multiplier).clamp(6., 400.);
        self.timeline_scroll.x =
            ((self.timeline_scroll.x + pivot) * self.zoom / before - pivot).max(0.);
        self.follow_suspended = true;
    }

    fn settle_light(&mut self, ctx: &Context) {
        if let Some((light, at)) = self.wheel_light {
            let settle = Duration::from_millis(240);
            if at.elapsed() < settle || self.pending {
                ctx.request_repaint_after(
                    settle
                        .saturating_sub(at.elapsed())
                        .max(Duration::from_millis(16)),
                );
            } else if let Some(doc) = self.doc.clone() {
                self.wheel_light = None;
                let mut project = doc.project.clone();
                project.light = light;
                self.edit(&doc, project);
            }
        }
    }

    fn live_memory_shortcut(&mut self, ctx: &Context) {
        if self.workspace_keys(ctx)
            && !self.voice_mic.busy()
            && ctx.input_mut(|input| {
                let mut pressed = false;
                input.events.retain(|event| {
                    if let egui::Event::Key {
                        key: Key::R,
                        pressed: true,
                        repeat,
                        modifiers: Modifiers::SHIFT,
                        ..
                    } = event
                    {
                        pressed |= !repeat;
                        false
                    } else {
                        true
                    }
                });
                pressed
            })
        {
            self.harvest_live_memory(self.live_memory_now());
        }
    }

    fn history_shortcut(&mut self, ctx: &Context) {
        let (undo, redo) = ctx.input_mut(|input| {
            let redo = input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || input.consume_key(Modifiers::COMMAND, Key::Y);
            (input.consume_key(Modifiers::COMMAND, Key::Z), redo)
        });
        if undo || redo {
            if self.spatial_drag.is_some() {
                ctx.stop_dragging();
            }
            self.cancel_gestures();
            self.history(redo);
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let enabled = !self.library_focus(ctx) && self.editor_keys(ctx);
        if enabled
            && !self.stillness
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma))
        {
            self.open_settings();
            return;
        }
        if enabled && self.doc.is_some() && !self.stillness {
            let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            let combo = |mods, key| ctx.input_mut(|i| i.consume_key(mods, key));
            if pressed(Key::Space) {
                self.play(!self.running);
            }
            if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::R) {
                self.project_dialog(crate::panels::ProjectAction::Export);
            } else if combo(Modifiers::COMMAND, Key::S) {
                self.notice("Je stuk wordt automatisch opgeslagen");
            }
            self.history_shortcut(ctx);
            if self.main_mode == MainMode::Studio {
                if pressed(Key::Home) {
                    self.locate(0.);
                    self.timeline_scroll.x = 0.;
                }
                // Move time indicator backward / forward with Left / Right arrows when not in Piano roll.
                if !(self.piano_focus && self.editor == Editor::Notes)
                    && let Some(doc) = self.studio_document()
                {
                    let base_step = if self.pulse {
                        1.0
                    } else {
                        doc.project.tempo_bpm / 60.0
                    };
                    let delta = if combo(Modifiers::SHIFT, Key::ArrowLeft) {
                        -4.0 * base_step
                    } else if combo(Modifiers::SHIFT, Key::ArrowRight) {
                        4.0 * base_step
                    } else if combo(Modifiers::COMMAND, Key::ArrowLeft) {
                        -0.25 * base_step
                    } else if combo(Modifiers::COMMAND, Key::ArrowRight) {
                        0.25 * base_step
                    } else if pressed(Key::ArrowLeft) {
                        -base_step
                    } else if pressed(Key::ArrowRight) {
                        base_step
                    } else {
                        0.0
                    };
                    if delta != 0.0 {
                        let cur = if self.running {
                            self.position.beat
                        } else {
                            self.cue
                        };
                        self.locate((cur + delta).max(0.0));
                    }
                }
                if pressed(Key::G) || combo(Modifiers::COMMAND, Key::Num4) {
                    self.snap = !self.snap;
                }
                if pressed(Key::M) {
                    let view = match self.view {
                        View::Arrangement => View::Field,
                        View::Field => View::Mixer,
                        View::Mixer => View::Arrangement,
                    };
                    self.set_studio_view(view);
                }
                // Ableton Live: Shift+Tab flips between Device rack and Piano roll.
                if combo(Modifiers::SHIFT, Key::Tab) {
                    self.editor = match self.editor {
                        Editor::Notes => {
                            self.piano_focus = false;
                            Editor::Devices
                        }
                        _ => {
                            self.piano_focus = true;
                            Editor::Notes
                        }
                    };
                }
                if pressed(Key::L) {
                    self.looping = !self.looping;
                    self.set_loop();
                }
                // Ableton Live: Ctrl+Shift+L loops the selected clip.
                if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::L)
                    && let Some(doc) = self.studio_document()
                    && let (Some(Channel::Track(name)), Some(index)) = (&self.track, self.clip)
                    && let Some(clip) = doc
                        .project
                        .tracks
                        .get(name)
                        .and_then(|t| t.clips.get(index))
                {
                    let (start, len) = crate::model::clip_range(clip);
                    if len > 0. {
                        self.loop_range = start..start + len;
                        self.looping = true;
                        self.set_loop();
                    }
                }
                if pressed(Key::R) || pressed(Key::F9) {
                    self.record(false);
                }
                if pressed(Key::Num1) {
                    self.draw_tool = false;
                }
                if pressed(Key::Num2) {
                    self.draw_tool = true;
                }
                // Ableton Live: Ctrl+B toggles Draw mode (plain B plays G4 on QWERTY).
                if combo(Modifiers::COMMAND, Key::B) {
                    self.draw_tool = !self.draw_tool;
                }
                // Ableton Live: Ctrl+Shift+F toggles Follow playhead.
                if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
                    self.follow = !self.follow || self.follow_suspended;
                    self.follow_suspended = false;
                }
                // Ableton Live: 0 mutes/deactivates the selected track or return.
                if pressed(Key::Num0)
                    && let Some(doc) = self.studio_document()
                    && let Some(channel) = self.track.clone()
                {
                    let mut project = doc.project.clone();
                    let toggled = match &channel {
                        Channel::Track(name) => project.tracks.get_mut(name).map(|t| {
                            t.mute = !t.mute;
                        }),
                        Channel::Return(name) => project.returns.get_mut(name).map(|r| {
                            r.mute = !r.mute;
                        }),
                        Channel::Master => None,
                    };
                    if toggled.is_some() {
                        self.edit(&doc, project);
                    }
                }
                // Ableton Live track creation: Ctrl+Shift+T (Instrument), Ctrl+T (Audio),
                // Ctrl+Alt+T (Return), plus Ctrl+Shift+K (Kala).
                if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::T)
                    && let Some(doc) = self.studio_document()
                {
                    let mut project = doc.project.clone();
                    let inst = crate::model::device("synth", &doc.project.sounds);
                    let name = crate::model::add_track(&mut project, "keys", Some(inst));
                    if self.try_edit(&doc, project) {
                        self.select(Channel::Track(name), None);
                    }
                } else if combo(Modifiers::COMMAND | Modifiers::ALT, Key::T)
                    && let Some(doc) = self.studio_document()
                {
                    let mut project = doc.project.clone();
                    let name = crate::model::unique("return", |n| project.returns.contains_key(n));
                    project
                        .returns
                        .insert(name.clone(), nada_core::project::Bus::default());
                    if !project.return_order.is_empty() {
                        project.return_order.push(name.clone());
                    }
                    if self.try_edit(&doc, project) {
                        self.select(Channel::Return(name), None);
                    }
                } else if combo(Modifiers::COMMAND, Key::T)
                    && let Some(doc) = self.studio_document()
                {
                    let mut project = doc.project.clone();
                    let name = crate::model::add_track(&mut project, "audio", None);
                    if self.try_edit(&doc, project) {
                        self.select(Channel::Track(name), None);
                    }
                } else if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::K)
                    && let Some(doc) = self.studio_document()
                {
                    let mut project = doc.project.clone();
                    let inst = crate::model::device("kala", &doc.project.sounds);
                    let name = crate::model::add_track(&mut project, "kala", Some(inst));
                    if self.try_edit(&doc, project) {
                        self.select(Channel::Track(name), None);
                    }
                }
                // Ableton Live zoom: =/+ / Ctrl+= / Z zooms in; - / Ctrl+- / X zooms out; Ctrl+0 resets.
                let in_piano = self.piano_focus && self.editor == Editor::Notes;
                if combo(Modifiers::COMMAND, Key::Num0) {
                    if in_piano {
                        self.piano.reset_zoom();
                    } else {
                        self.zoom = 49.;
                        self.track_height = 47.;
                        self.timeline_scroll.x = 0.;
                        self.follow_suspended = false;
                    }
                }
                let zoom = if pressed(Key::Equals)
                    || pressed(Key::Plus)
                    || pressed(Key::Z)
                    || combo(Modifiers::COMMAND, Key::Equals)
                    || combo(Modifiers::COMMAND, Key::Plus)
                {
                    1.25
                } else if pressed(Key::Minus)
                    || pressed(Key::X)
                    || combo(Modifiers::COMMAND, Key::Minus)
                {
                    0.8
                } else {
                    1.
                };
                if zoom != 1. {
                    if in_piano {
                        self.piano.zoom_by(zoom);
                    } else {
                        self.zoom_at(zoom, self.timeline_pivot);
                    }
                }
            }
        }
        let keyboard = [
            (Key::A, 60),
            (Key::W, 61),
            (Key::C, 62),
            (Key::E, 63),
            (Key::D, 64),
            (Key::F, 65),
            (Key::T, 66),
            (Key::B, 67),
            (Key::Y, 68),
            (Key::H, 69),
            (Key::U, 70),
            (Key::J, 71),
            (Key::K, 72),
        ];
        let kweek_ear = self.main_mode == MainMode::Kweek && self.ear.armed;
        let kweek_gesture = self.main_mode == MainMode::Kweek && self.kweek.has_gesture_pad();
        let kweek_shortcut = |key| (key == Key::T && kweek_ear) || (key == Key::H && kweek_gesture);
        if self.organism_keys
            && enabled
            && self.doc.is_some()
            && !self.stillness
            && ctx.input(|i| i.focused && !i.modifiers.any())
        {
            let changes = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::Key {
                            key,
                            pressed,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                            ..
                        } => keyboard.iter().find_map(|(mapped, pitch)| {
                            (*mapped == *key && !(*pressed && kweek_shortcut(*key)))
                                .then_some((*pitch, *pressed))
                        }),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            });
            for (pitch, pressed) in changes {
                let changed = if pressed {
                    self.held_keys.insert(pitch)
                } else {
                    self.held_keys.remove(&pitch)
                };
                if changed {
                    self.audio(AudioCommand::ComputerKey(pitch, pressed.then_some(0.8)));
                }
            }
        }
        let down = ctx.input(|i| {
            keyboard
                .iter()
                .filter(|(key, _)| {
                    enabled
                        && self.doc.is_some()
                        && !self.stillness
                        && i.focused
                        && !i.modifiers.any()
                        && !kweek_shortcut(*key)
                        && i.key_down(*key)
                })
                .map(|(_, note)| *note)
                .collect::<BTreeSet<_>>()
        });
        if !self.organism_keys {
            for pitch in down.difference(&self.held_keys) {
                self.audio(AudioCommand::ComputerKey(*pitch, Some(0.8)));
            }
        }
        for pitch in self.held_keys.difference(&down) {
            self.audio(AudioCommand::ComputerKey(*pitch, None));
        }
        if self.organism_keys {
            self.held_keys.retain(|pitch| down.contains(pitch));
        } else {
            self.held_keys = down;
        }
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        self.cancel_ask();
        self.reset_agent_process();
        self.audio(AudioCommand::Shutdown);
    }
}

fn apply_weave(p: &mut Project) -> bool {
    if p.order.len() < 2 {
        return false;
    }
    if p.links.is_empty() {
        p.links.push(nada_core::project::WarpLink {
            from: p.order[0].clone(),
            to: p.order[1].clone(),
            sound_warp: 0.62,
            cadence_warp: 0.48,
            bidirectional: true,
        });
    }
    p.field_gravity = p.field_gravity.max(0.58);
    p.warp = p.warp.max(0.65);
    for t in p.tracks.values_mut() {
        t.field_orbit = t.field_orbit.max(0.45);
    }
    true
}

fn install_guide_plan(project: &mut Project, plan: &nada_core::GuidePlan) {
    project.plan = Some(plan.clone());
    if let Some(key) = &plan.key {
        project.key.clone_from(key);
    }
    if let Some(tempo) = plan.tempo_bpm {
        project.tempo_bpm = tempo;
    }
}

impl eframe::App for Studio {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.tick_window(ctx);
        self.logic_ran = true;
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !std::mem::take(&mut self.logic_ran) {
            self.tick_window(&ctx);
        }
        tutorial::register_targets(&ctx, self.tutorial_active());
        self.tutorial_input(&ctx);
        if !self.tutorial_selector_open()
            && self.crossing_threshold()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.escape_stillness(&ctx);
        } else if !self.tutorial_selector_open() {
            self.voice_mic_escape(&ctx);
            self.atlas_shortcuts(&ctx);
        }
        self.studio_ui(ui);
        self.shortcuts_overlay(&ctx);
        if !self.tutorial_selector_open() {
            self.tutorial_paint_spotlight(&ctx);
        }
        self.tutorial_selector(&ctx);
        if ctx.input(|i| !i.pointer.any_down() && i.keys_down.is_empty()) {
            self.tutorial.clear_gesture();
        }
    }
}

impl Studio {
    fn tick_window(&mut self, ctx: &Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            self.request_window_close(ctx);
        }
        self.poll(ctx);
        self.voice_mic_tick(ctx);
        self.finish_return_to_start(ctx);
        self.finish_project_replacement();
        self.finish_window_close(ctx);
        if self.closing.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    fn studio_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.hover_info = None;
        self.remember_master(&ctx);
        self.live_glow.frame(&ctx, self.prefs.reduced_motion);
        self.paint_tick(&ctx);
        if self.journey_final_stillness(ui) {
            return;
        }
        if !self.shortcuts_open && !self.tutorial_selector_open() {
            self.agent_shortcut(&ctx);
        }
        self.settle_light(&ctx);
        self.advance_count(&ctx);
        self.text_owned_keys = ctx.text_edit_focused();
        self.live_memory_shortcut(&ctx);
        if self.agent_nada.busy() {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if self.agent_nada.open && nada_agent::agy_is_warming() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let crossing = self.crossing_threshold();
        let library_keys =
            !crossing && !self.shortcuts_open && !self.stillness && self.library_keyboard(&ctx);
        let temple_key = crossing
            || (!library_keys
                && self.doc.is_some()
                && !self.voice_mic.busy()
                && self.workspace_keys(&ctx)
                && (self.stillness || (self.editor_keys(&ctx) && !self.lens_has_focus(&ctx))));
        if temple_key
            && self.stillness
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.escape_stillness(&ctx);
        } else if temple_key && stillness::plain_key_tap(ui, Key::Tab) {
            self.toggle_threshold(&ctx);
        }
        self.threshold_frame(&ctx);
        if self.live_agent_draft.is_some()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.panic_silence();
        }
        if !self.stillness && self.editor_keys(&ctx) {
            // Consume Space before egui can also activate the focused preview button.
            if self.running
                && self.audition.guide_card().is_some()
                && !self.lens_has_focus(&ctx)
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space))
            {
                self.play(false);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                if self.spatial_open {
                    self.close_richting(&ctx);
                } else {
                    self.panic_silence();
                }
            }
            // Undo can arrive in the same frame as the drag's pointer release.
            if self.spatial_drag.is_some() && self.doc.is_some() && !self.library_focus(&ctx) {
                self.history_shortcut(&ctx);
            }
        }
        let status_bar = Panel::bottom("status")
            .exact_size(27.)
            .frame(frame(PANEL, 13, 0).stroke(egui::Stroke::new(1., SOFT_LINE)))
            .show(ui, |ui| {
                paint_brushed_surface(ui, ui.max_rect(), 0., 0.65, false);
                self.status_bar(ui);
            });
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if !self.stillness {
            Panel::top("transport")
                .exact_size(66.)
                .frame(frame(PANEL, 14, 0))
                .show(ui, |ui| {
                    paint_brushed_surface(ui, ui.max_rect(), 0., 0.82, false);
                    self.transport(ui);
                });
            if self.doc.is_some() || self.main_mode == MainMode::Kweek {
                Panel::top("main_navigation")
                    .exact_size(31.)
                    .frame(frame(DARK, 16, 0).stroke(egui::Stroke::new(1., SOFT_LINE)))
                    .show(ui, |ui| {
                        paint_brushed_surface(ui, ui.max_rect(), 0., 0.55, false);
                        self.main_navigation(ui);
                    });
                self.visuals_drawer(ui);
            } else {
                self.visuals_listen(false);
            }
        }
        self.agent_drawer(ui);
        if !self.stillness && self.tutorial_active() {
            Panel::top("tutorial_coach")
                .exact_size(tutorial::COACH_HEIGHT)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.tutorial_coach(ui));
        }
        let mut workspace = ui.available_rect_before_wrap();
        if let Some(bottom_bar_top) = self.stillness_frame(ui) {
            self.tutorial_stillness_cue(&ctx);
            self.visuals_listen(false);
            self.show_info_view(&ctx, workspace, bottom_bar_top);
            self.dialogs(&ctx);
            return;
        }
        let proof_top = (self.pending_change.is_some()
            && self.main_mode != MainMode::Guide
            && !self.agent_drawer_visible()
            && !self.songkits_open)
            .then(|| {
                Panel::bottom("workspace_preview")
                    .exact_size(self.preview_bar_height())
                    .frame(frame(PANEL, 12, 5))
                    .show(ui, |ui| self.preview_bar(ui))
                    .response
                    .rect
                    .top()
            });
        if self.sounds_open && !self.agent_drawer_visible() {
            let width = if ui.available_width() < 1050. {
                241.
            } else {
                288.
            };
            Panel::right("sounds")
                .exact_size(width)
                .frame(frame(PANEL, 0, 0))
                .show(ui, |ui| self.sounds_panel(ui));
            workspace.max.x = ui.available_rect_before_wrap().right();
        }
        let bottom_bar_top = if self.songkits_open
            && let Some(doc) = self.doc.clone()
        {
            egui::CentralPanel::default()
                .frame(frame(DARK, 13, 8))
                .show(ui, |ui| self.songkits_workspace(ui, &doc));
            status_bar.response.rect.top()
        } else if self.main_mode == MainMode::Kweek {
            self.kweek_frame(ui)
        } else if self.main_mode == MainMode::Guide
            && let Some(doc) = self.doc.clone()
        {
            let guide = egui::CentralPanel::default()
                .frame(frame(DARK, 13, 8))
                .show(ui, |ui| self.guide_view(ui, &doc));
            self.dropped_files(&ctx);
            guide.inner
        } else if let Some(doc) = self.studio_document() {
            let bottom = proof_top.unwrap_or(status_bar.response.rect.top());
            if self.studio_sound_lab && self.sounds_open && self.library.browsing_for_lab() {
                egui::CentralPanel::default()
                    .frame(frame(DARK, 13, 8))
                    .show(ui, |ui| {
                        if self.sound_lab_header(ui, &doc, false) {
                            self.close_sound_lab();
                            self.studio_sound_lab = false;
                        } else {
                            Self::sound_lab_scroll(ui).show(ui, |ui| self.sound_lab_body(ui, &doc));
                        }
                    });
                self.dialogs(&ctx);
                self.finish_audition(&ctx);
                return;
            }
            let rack = self.editor == Editor::Devices;
            let notes = self.editor == Editor::Notes;
            let mixer = self.view == View::Mixer;
            let field = self.view == View::Field;
            let (min_editor, max_editor) = if mixer {
                let min_editor = 148.;
                let console = timeline::STUDIO_VIEW_HEADER_HEIGHT
                    + mixer::compact_console_height(&doc.project);
                (
                    min_editor,
                    (ui.available_height() - console).max(min_editor),
                )
            } else if field {
                (148., (ui.available_height() - 280.).max(148.))
            } else {
                let max_editor = (ui.available_height() - 190.).max(192.);
                (
                    (if rack || notes { 310_f32 } else { 192. }).min(max_editor),
                    max_editor,
                )
            };
            let h = (ui.available_height()
                * if field {
                    0.34
                } else if notes {
                    0.60
                } else if rack {
                    0.55
                } else {
                    0.43
                })
            .clamp(
                if field {
                    148.
                } else if rack {
                    290.
                } else {
                    192.
                },
                390.,
            )
            .min(max_editor);
            // Paint can take most of the window; it keeps its own panel size for that.
            let tall = self.editor == Editor::Paint && self.paint.expanded;
            let editor_id = if tall {
                "editor-tall"
            } else if rack {
                "rack_editor"
            } else if notes {
                "note_editor"
            } else {
                "editor"
            };
            let editor = if mixer {
                let context = if self.pending_change.is_some() {
                    "mixer_proef"
                } else {
                    "mixer"
                };
                Panel::bottom((editor_id, context))
            } else if field {
                Panel::bottom((editor_id, "field"))
            } else {
                Panel::bottom(editor_id)
            }
            .resizable(true)
            .min_size(min_editor)
            .max_size(max_editor)
            .frame(frame(PANEL, 0, 0));
            if tall {
                editor.exact_size((ctx.content_rect().height() * 0.65).min(max_editor))
            } else {
                editor.default_size(h)
            }
            .show(ui, |ui| {
                paint_brushed_surface(ui, ui.max_rect(), 0., 0.72, false);
                self.editor(ui, &doc);
            });
            egui::CentralPanel::default()
                .frame(frame(INK, 0, 0))
                .show(ui, |ui| self.studio_view(ui, &doc));
            self.dropped_files(&ctx);
            self.studio_sound_lab_modal(&ctx);
            self.richting_window(&ctx);
            bottom
        } else {
            let start = egui::CentralPanel::default()
                .frame(frame(DARK, 0, 0))
                .show(ui, |ui| {
                    paint_brushed_surface(ui, ui.max_rect(), 0., 0.42, false);
                    self.obsidian_page(ui)
                });
            workspace = start.inner.unwrap_or(egui::Rect::NOTHING);
            status_bar.response.rect.top()
        };
        if self.master_picker_visible() {
            self.master_lenses_popup(&ctx);
        }
        self.dialogs(&ctx);
        self.show_info_view(&ctx, workspace, bottom_bar_top);
        let paste_notes = self.piano.paste_shortcut(&ctx);
        if !library_keys
            && self.editor_keys(&ctx)
            && self.main_mode == MainMode::Studio
            && let Some(doc) = self.studio_document()
        {
            if self.piano_focus && self.editor == Editor::Notes {
                self.piano_keys(&ctx, &doc, paste_notes);
            } else {
                self.arrangement_keys(&ctx, &doc);
            }
        }
        self.shortcuts(&ctx);
        self.finish_audition(&ctx);
        let metronome = self
            .doc
            .as_ref()
            .filter(|_| self.pulse && self.metronome)
            .map(|doc| bar_beats(&doc.project));
        if self.sent_metronome != Some(metronome) {
            self.sent_metronome = Some(metronome);
            self.audio(AudioCommand::Metronome(metronome));
        }
        if let Some(count) = self.take.as_ref().and_then(|take| take.count.as_ref()) {
            ctx.request_repaint_after(count.next.saturating_duration_since(Instant::now()));
        }
        if self.stage_job.is_some()
            || self.export_job.is_some()
            || self.master_job.is_some()
            || self.audio_capture.is_some()
            || self.monitoring
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}

impl Studio {
    /// WAV files dropped on the window join the project; over a track they become clips there.
    /// A dropped picture opens in Paint, to be heard.
    fn dropped_files(&mut self, ctx: &Context) {
        let (files, at) = ctx.input(|i| {
            (
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        let (images, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|path| dialogs::is_supported_image(path));
        if let Some(image) = images.last() {
            self.paint_image(image.clone());
        }
        if files.is_empty() {
            return;
        }
        let (wavs, other): (Vec<_>, Vec<_>) = files.into_iter().partition(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        });
        if !other.is_empty() {
            self.error("Gebruik WAV voor klank en PNG of JPEG voor beelden in Paint.");
        }
        if wavs.is_empty() {
            return;
        }
        if self.live_agent_draft.is_some() {
            self.notice("Stop Agent Nada om opnamen aan je stuk toe te voegen.");
            return;
        }
        let place = at
            .zip(self.drop_zone.as_ref())
            .and_then(|(at, zone)| zone.place(at))
            .map(|(track, beat)| (track, self.beat(beat).max(0.)));
        self.send(Command::Import(wavs, place));
    }
}

fn title(doc: &Document) -> String {
    doc.dir
        .file_name()
        .map_or_else(|| "Naamloos".into(), |s| s.to_string_lossy().into_owned())
}
