use crate::{
    audio::AudioCommand,
    model::clip_range,
    voice_mic::{START_SOUND, VoicePhrase, VoiceTake, VoiceTarget, voice_sound},
};
use eframe::egui::Context;
use nada_core::moments::{MomentBank, MomentSlot};
use nada_core::nada_yoga::{ShowcaseKind, build_showcase_project};
use nada_core::project::{Clip, Note, Sound};
use nada_core::{Assets, Frame, PROJECT_FILE, Project, Session};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufWriter, Cursor, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};
use toml_edit::{DocumentMut, Item, TableLike};

pub struct Document {
    pub dir: PathBuf,
    pub text: String,
    pub project: Project,
    pub assets: Assets,
    pub notes: BTreeMap<String, Vec<Notes>>,
    pub clip_layers: BTreeMap<String, Vec<usize>>,
    pub clip_layer_count: BTreeMap<String, usize>,
    pub end: f64,
}

#[derive(Default)]
pub struct Notes {
    pub notes: Vec<Note>,
    /// Cents beside each note, by index; empty when every note sits on its pitch.
    pub cents: Vec<f32>,
    pub ornaments: Vec<nada_core::samaveda::PitchOrnament>,
    by_start: Vec<(usize, f64)>,
    pub low: u8,
    pub high: u8,
}

impl Notes {
    fn new(
        (notes, cents, ornaments): (Vec<Note>, Vec<f32>, Vec<nada_core::samaveda::PitchOrnament>),
    ) -> Self {
        let cents = if cents.iter().all(|c| *c == 0.) {
            Vec::new()
        } else {
            cents
        };
        let mut order: Vec<_> = (0..notes.len()).collect();
        order.sort_by(|&a, &b| notes[a].start_beats.total_cmp(&notes[b].start_beats));
        let mut end = 0_f64;
        let by_start = order
            .into_iter()
            .map(|i| {
                let n = notes[i];
                end = end.max(n.start_beats + n.length_beats);
                (i, end)
            })
            .collect();
        let low = notes.iter().map(|n| n.pitch).min().unwrap_or(60);
        let high = notes.iter().map(|n| n.pitch).max().unwrap_or(72);
        Self {
            notes,
            cents,
            ornaments,
            by_start,
            low,
            high,
        }
    }

    pub(super) fn tuned(&self) -> impl Iterator<Item = nada_core::TunedNote> + '_ {
        self.notes
            .iter()
            .enumerate()
            .map(|(i, n)| nada_core::TunedNote {
                start_beats: n.start_beats,
                pitch: n.pitch,
                length_beats: n.length_beats,
                velocity: n.velocity,
                cents: self.cents.get(i).copied().unwrap_or_default(),
                ornament: self.ornaments.get(i).copied().unwrap_or_default(),
            })
    }

    pub fn visible(&self, start: f64, end: f64) -> impl Iterator<Item = (usize, Note)> + '_ {
        let first = self
            .by_start
            .partition_point(|&(_, max_end)| max_end <= start);
        self.by_start[first..]
            .iter()
            .map(|&(i, _)| (i, self.notes[i]))
            .take_while(move |(_, note)| note.start_beats < end)
            .filter(move |(_, note)| note.start_beats + note.length_beats > start)
    }
}

impl Document {
    pub(super) fn new(dir: PathBuf, text: String, session: &Session) -> Self {
        Self::derive(dir, text, session.project.clone(), session.assets().clone())
    }

    /// This document showing an edit that is still waiting to be saved. The text stays the
    /// file's, so the edit is later saved against what is on disk.
    pub fn with_project(&self, project: Project) -> Self {
        Self::derive(
            self.dir.clone(),
            self.text.clone(),
            project,
            self.assets.clone(),
        )
    }

    /// This document immediately after a synchronous disk commit (e.g. `keep_change`),
    /// updating both the parsed `Project` and the on-disk `text` baseline for follow-up edits.
    pub fn with_committed(&self, text: String, project: Project) -> Self {
        Self::derive(self.dir.clone(), text, project, self.assets.clone())
    }

    fn derive(dir: PathBuf, text: String, project: Project, assets: Assets) -> Self {
        let notes = project
            .tracks
            .iter()
            .map(|(name, track)| {
                let clips = track
                    .clips
                    .iter()
                    .map(|clip| match clip {
                        Clip::Notes(notes) => Notes::new(crate::model::tuned_notes(&notes.notes)),
                        Clip::Audio(_) => Notes::default(),
                    })
                    .collect();
                (name.clone(), clips)
            })
            .collect();
        let clip_layers: BTreeMap<_, _> = project
            .tracks
            .iter()
            .map(|(name, track)| {
                let mut by_start: Vec<_> = track
                    .clips
                    .iter()
                    .enumerate()
                    .map(|(i, clip)| {
                        let (start, length) = clip_range(clip);
                        (start, start + length, i)
                    })
                    .collect();
                by_start.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut ends = Vec::new();
                let mut layers = vec![0; by_start.len()];
                for (start, end, i) in by_start {
                    let slot = ends
                        .iter()
                        .position(|last| *last <= start)
                        .unwrap_or(ends.len());
                    if slot == ends.len() {
                        ends.push(end);
                    } else {
                        ends[slot] = end;
                    }
                    layers[i] = slot;
                }
                (name.clone(), layers)
            })
            .collect();
        let clip_layer_count = clip_layers
            .iter()
            .map(|(name, layers)| (name.clone(), layers.iter().copied().max().unwrap_or(0)))
            .collect();
        let end = project
            .tracks
            .values()
            .flat_map(|t| &t.clips)
            .map(|c| {
                let (s, l) = clip_range(c);
                s + l
            })
            .chain(
                project
                    .sections
                    .values()
                    .map(|s| s.start_beats + s.length_beats),
            )
            .fold(0., f64::max);
        Self {
            dir,
            text,
            project,
            assets,
            notes,
            clip_layers,
            clip_layer_count,
            end,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaunchMode {
    #[default]
    Normal,
    New,
    Chimera,
    Showcase(ShowcaseKind),
    Journey(nada_core::journey::JourneyKey),
    Paint,
    Void,
    StoryGuide,
    StoryStudio,
    Kweek,
}

pub struct EarPair {
    pub frames: Arc<nada_core::live::PreparedTake>,
    pub before_len: usize,
}

fn render_ear_pair(
    session: &Session,
    projects: [&Project; 2],
    anchors: [nada_core::samaveda::EarAnchor; 2],
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<EarPair, String> {
    let check = || {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            Err("De luisterproef is ingetrokken.".to_owned())
        } else {
            Ok(())
        }
    };
    let mut take = nada_core::live::PreparedTake::default();
    let mut before_len = 0;
    let mut power = [0.; 2];
    let mut gains = [1_f64; 2];
    for (i, (project, a)) in projects.into_iter().zip(anchors).enumerate() {
        check()?;
        if a.approach_end <= a.start || a.end < a.approach_end {
            return Err("Deze frase heeft geen gedeelde aanloop.".into());
        }
        let mut engine = session.preview(project)?;
        // Offline render compensates master PDC; a real lead-in primes voices, returns and detectors.
        let lead = (u64::from(nada_core::SAMPLE_RATE) * 2).max(engine.latency_frames() as u64);
        engine.seek_offline(a.start.saturating_sub(lead));
        let mut scratch = [[0.; 2]; 1024];
        while engine.position() < a.start {
            check()?;
            let n = (a.start - engine.position()).min(scratch.len() as u64) as usize;
            engine.render(&mut scratch[..n]);
        }
        let mut sounding = Vec::new();
        let mut peak = nada_core::measure::TruePeakMeter::new();
        while engine.position() < a.end {
            check()?;
            let at = engine.position();
            let n = (a.end - at).min(scratch.len() as u64) as usize;
            let block = &mut scratch[..n];
            engine.render(block);
            for (k, f) in block.iter_mut().enumerate() {
                let t = at + k as u64;
                let edge = ((t - a.start).min(a.end - t - 1) as f32 / 96.).min(1.);
                *f = f.map(|x| x * (edge * edge * (3. - 2. * edge)));
                peak.add_frame(f.map(f64::from));
            }
            let shared = a.approach_end.saturating_sub(at).min(n as u64) as usize;
            sounding.try_reserve(shared).map_err(|e| e.to_string())?;
            sounding.extend_from_slice(&block[..shared]);
            take.append(block)?;
        }
        power[i] = nada_core::measure::approach_power(&sounding);
        let true_peak = peak.finish();
        if true_peak > 0.95 {
            gains[i] = 0.95 / true_peak;
        }
        if i == 0 {
            before_len = take.len();
        }
    }
    if !power.iter().all(|v| v.is_finite() && *v > 0.) {
        return Err(
            "De gedeelde aanloop is stil. Er klinkt nog geen lettergreep om te vergelijken.".into(),
        );
    }
    let target = (power[0] * gains[0].powi(2)).min(power[1] * gains[1].powi(2));
    for (i, range) in [0..before_len, before_len..take.len()]
        .into_iter()
        .enumerate()
    {
        check()?;
        take.apply_gain(range, (target / power[i]).sqrt().min(1.) as f32);
    }
    Ok(EarPair {
        frames: Arc::new(take),
        before_len,
    })
}

pub enum EarCandidate {
    Anchored(
        Box<Project>,
        [nada_core::samaveda::EarAnchor; 2],
        Arc<std::sync::atomic::AtomicBool>,
    ),
    Project(Box<Project>),
    Balance,
}

pub enum Command {
    Open(PathBuf),
    ResumeJourney(crate::preferences::TutorialCheckpoint),
    Close,
    NewStory(Box<Project>, LaunchMode, Option<Arc<[u8]>>),
    NewVoiceJourney(Box<Project>, PathBuf),
    NewKweek(Box<Project>),
    NewLibrary(Box<nada_core::library::PreparedImport>, LaunchMode),
    Example,
    SeedChimera(Option<String>),
    Showcase(ShowcaseKind),
    NewPaint,
    NewVoid,
    SaveAs(PathBuf),
    Edit(Arc<Document>, Box<Project>),
    RecordNotes(Arc<Document>, Box<Project>, crate::model::RecordedNotes),
    SaveRemainder(u64, Arc<Document>, Vec<Frame>),
    ProposeRemainder(u64, Arc<Document>, Option<String>, Vec<Frame>),
    /// Hear a project text that is not on disk, such as the assistant's draft.
    PreviewText(String),
    PreviewProposal(String, Arc<nada_core::live::ProposalToken>),
    LiveAgentPreview {
        base: Arc<Document>,
        doc: Arc<Document>,
        current: Arc<nada_core::live::ProposalToken>,
    },
    ListenChange(
        Option<String>,
        f64,
        u64,
        Option<nada_core::live::ListenReceipt>,
        Arc<nada_core::live::ProposalToken>,
    ),
    /// Move a staged take into sounds/ and add it to the project as one step.
    Keep(Staged),
    /// Copy WAV files into the project, optionally as clips on a track from a beat.
    Import(Vec<PathBuf>, Option<(String, f64)>),
    ImportCraft(PathBuf),
    PrepareEar {
        base: Arc<Document>,
        reference: Option<Box<Project>>,
        candidate: EarCandidate,
        beat: f64,
        tag: u64,
    },
    Preview(Arc<Document>, Box<Project>),
    Restore,
    RestartAudio,
    Undo(bool),
    Refresh,
    Barrier(u64, Box<Command>),
    CloseBarrier(u64),
    EarBarrier(u64, Box<Command>),
    Record(Capture),
    RecordVoice(Arc<Document>, VoiceTarget, VoiceTake, f64, u64),
    SaveVoiceRecovery(VoiceTake),
    SavePreferences(crate::preferences::Preferences),
    SaveJourneyStrike(PathBuf, Arc<[Frame]>),
}

pub struct Capture {
    pub base: Option<Arc<Document>>,
    pub track: Option<String>,
    pub beat: f64,
    pub rate: u32,
    pub channels: u16,
    pub frames: Vec<Frame>,
}

pub enum RecordingDestination {
    Track,
    Notes { track: String, recovered: bool },
    Sketch(String),
    Voice(VoiceTarget, String, Option<VoicePhrase>),
    MissingTrack(PathBuf),
}

pub struct VoiceProposal {
    pub change: Box<nada_agent::PendingChange>,
    pub name: String,
    pub beat: f64,
    pub panic_generation: u64,
    pub path: PathBuf,
}

pub enum Event {
    LiveAgentPreviewFailed(Arc<nada_core::live::ProposalToken>),
    EarPair(u64, Result<EarPair, String>),
    EarBands(u64, [f64; 4]),
    EarPrepared(u64, Result<Box<Project>, String>),
    EarInstalled(u64, Result<(), String>),
    Loaded(Arc<Document>, bool, LaunchMode),
    JourneyResumeUnavailable(nada_core::journey::JourneyKey),
    Status(String),
    Failed(String),
    Barrier(u64, Result<(), String>),
    CraftSound(String),
    RecordingBase(Arc<Document>),
    Recorded(Arc<Document>, RecordingDestination, Option<Box<Project>>),
    VoiceProposed(VoiceProposal),
    Preferences(crate::preferences::Preferences),
    JourneyStrike(Result<crate::preferences::FirstStrikeRecord, String>),
    /// A staged take is now this project sound.
    Kept(PathBuf, String),
    RemainderFailed(u64, String),
    Remainder {
        tag: u64,
        kept: bool,
        name: String,
    },
    RemainderProposed(u64, Option<String>, Box<nada_agent::PendingChange>),
}

/// A generated take waiting in `.nada/staging`, with what the project should remember of it.
#[derive(Clone)]
pub struct Staged {
    pub path: PathBuf,
    pub name: String,
    pub sound: Sound,
    pub frames: Arc<[Frame]>,
}

pub fn spawn(
    ctx: Context,
    audio: Sender<AudioCommand>,
    recv: Receiver<Command>,
) -> Receiver<Event> {
    let (events, replies) = mpsc::channel();
    thread::spawn(move || {
        let emit = |event| {
            let _ = events.send(event);
            ctx.request_repaint();
        };
        emit(Event::Preferences(crate::preferences::Preferences::load()));
        let mut worker =
            Worker::with_project_root(audio, crate::preferences::Preferences::folder());
        if let Some(path) = std::env::var_os("NADA_EXAMPLE_PROJECT") {
            worker.first_light = path.into();
        }
        loop {
            let result = match recv.recv_timeout(Duration::from_millis(250)) {
                Ok(mut command) => {
                    // The latest position is the only preview worth preparing.
                    if matches!(command, Command::Preview(..)) {
                        while let Ok(next) = recv.try_recv() {
                            command = next;
                            if !matches!(command, Command::Preview(..)) {
                                break;
                            }
                        }
                    }
                    worker.run(command, &emit)
                }
                Err(mpsc::RecvTimeoutError::Timeout) => worker.reload(&emit),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if let Err(error) = result {
                let _ = worker.restore();
                emit(Event::Failed(error));
            }
        }
    });
    replies
}

pub(super) struct Worker {
    audio: Sender<AudioCommand>,
    project_root: PathBuf,
    first_light: PathBuf,
    current: Option<(Arc<Document>, Session)>,
    previewed: bool,
    rejected: Option<String>,
}

impl Worker {
    pub(super) fn with_project_root(audio: Sender<AudioCommand>, project_root: PathBuf) -> Self {
        let first_light = project_root.join("First Light");
        Self {
            audio,
            project_root,
            first_light,
            current: None,
            previewed: false,
            rejected: None,
        }
    }

    #[cfg(test)]
    pub(super) fn for_test(audio: Sender<AudioCommand>) -> Self {
        Self::with_project_root(audio, crate::preferences::Preferences::folder())
    }

    fn publish(
        &mut self,
        dir: PathBuf,
        text: String,
        reset: bool,
        mode: LaunchMode,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        let session =
            if let Some((_, current)) = self.current.as_ref().filter(|(doc, _)| doc.dir == dir) {
                current
                    .refresh(&text)
                    .or_else(|_| Session::for_studio(&dir, &text))?
            } else {
                Session::for_studio(&dir, &text)?
            };
        let engine = session.engine(None)?;
        let document = Arc::new(Document::new(dir, text, &session));
        self.audio
            .send(AudioCommand::Engine(Box::new(engine), reset))
            .map_err(|e| e.to_string())?;
        self.previewed = false;
        self.rejected = None;
        self.current = Some((document.clone(), session));
        emit(Event::Loaded(document, reset, mode));
        Ok(())
    }

    fn open(
        &mut self,
        path: PathBuf,
        mode: LaunchMode,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        let dir = if path.file_name().is_some_and(|x| x == PROJECT_FILE) {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_path_buf()
        } else {
            path
        };
        let dir = dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let text = read(&dir)?;
        self.publish(dir, text, true, mode, emit)
    }

    fn reload(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        let Some((current, _)) = &self.current else {
            return Ok(());
        };
        let dir = current.dir.clone();
        let text = match read(&dir) {
            Ok(text) if text == current.text => {
                self.rejected = None;
                return Ok(());
            }
            Ok(text) => text,
            Err(e) => {
                if self.rejected.as_ref() == Some(&e) {
                    return Ok(());
                }
                self.rejected = Some(e.clone());
                return Err(e);
            }
        };
        if self.rejected.as_ref() == Some(&text) {
            return Ok(());
        }
        self.publish(dir, text.clone(), false, LaunchMode::Normal, emit)
            .inspect_err(|_| self.rejected = Some(text))
    }

    /// Explicit UI refresh (`Command::Refresh`): always emits a completion event (`Loaded` or `Status`)
    /// even when disk text already matches `current.text`, so `Studio`'s pending counter never stalls.
    fn refresh(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        let Some((current, _)) = &self.current else {
            emit(Event::Status("No project open".into()));
            return Ok(());
        };
        let current_doc = current.clone();
        let dir = current_doc.dir.clone();
        let text = match read(&dir) {
            Ok(text) if text == current_doc.text => {
                self.rejected = None;
                emit(Event::Loaded(current_doc, false, LaunchMode::Normal));
                return Ok(());
            }
            Ok(text) => text,
            Err(e) => {
                self.rejected = Some(e.clone());
                return Err(e);
            }
        };
        self.publish(dir, text.clone(), false, LaunchMode::Normal, emit)
            .inspect_err(|_| self.rejected = Some(text))
    }

    fn preview_graph(
        &mut self,
        base: &Document,
        project: &Project,
        report_rejection: bool,
    ) -> Result<(), String> {
        let engine = match self
            .active(base)
            .and_then(|session| session.preview(project))
        {
            Ok(engine) => engine,
            Err(error) if report_rejection => return Err(error),
            Err(_) => return Ok(()),
        };
        self.audio
            .send(AudioCommand::Engine(Box::new(engine), false))
            .map_err(|e| e.to_string())?;
        self.previewed = true;
        Ok(())
    }

    fn restore(&mut self) -> Result<(), String> {
        if self.previewed
            && let Some((_, session)) = &self.current
        {
            self.audio
                .send(AudioCommand::Engine(Box::new(session.engine(None)?), false))
                .map_err(|e| e.to_string())?;
            self.previewed = false;
        }
        Ok(())
    }

    fn edit(
        &mut self,
        base: &Document,
        project: &Project,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        if base.project == *project {
            return self.restore();
        }
        self.active(base)?;
        let text = edited_text(base, project)?;
        nada_core::commit_if_current(&base.dir, &base.text, &text)?;
        self.reload(emit)
    }

    fn active(&self, base: &Document) -> Result<&Session, String> {
        self.current
            .as_ref()
            .filter(|(doc, _)| doc.dir == base.dir && doc.text == base.text)
            .map(|(_, session)| session)
            .ok_or_else(|| "Je stuk is tijdens het bewerken gewijzigd. Probeer opnieuw.".into())
    }

    fn record_notes(
        &mut self,
        base: &Document,
        optimistic: Box<Project>,
        take: crate::model::RecordedNotes,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        let save = || {
            let original = read(&base.dir)?;
            let before = Project::parse(&original)?;
            let mut next = before.clone();
            let (track, _) = take.place(&mut next)?;
            let recovered = before
                .tracks
                .get(&take.track)
                .is_none_or(|t| t.instrument.is_none());
            let text = edited_project_text(&original, &before, &next)?;
            nada_core::commit_if_current(&base.dir, &original, &text)?;
            Ok::<_, String>((track, recovered))
        };
        let (track, recovered) = match save() {
            Ok(placement) => placement,
            Err(error) => {
                let mut piece = Project {
                    tempo_bpm: base.project.tempo_bpm,
                    ..Default::default()
                };
                take.place(&mut piece)?;
                let dir = unique_studio_folder(&base.dir, "Herstelopname")?;
                nada_core::new_project_from_text(&dir, &piece.to_text()?)?;
                return Err(format!(
                    "Je notenopname is bewaard in {}. {error}",
                    dir.display()
                ));
            }
        };
        if self
            .current
            .as_ref()
            .is_some_and(|(doc, _)| doc.dir == base.dir)
        {
            let doc = self.fresh(&|_| {})?;
            emit(Event::Recorded(
                doc,
                RecordingDestination::Notes { track, recovered },
                Some(optimistic),
            ));
        }
        Ok(())
    }

    fn add_remainder(
        dir: &Path,
        project: &mut Project,
        frames: &[Frame],
    ) -> Result<(String, PathBuf), String> {
        let saved = crate::dialogs::save_painted_wav_into_project(
            dir,
            project,
            "remainder",
            frames,
            Some("Opgevangen tijdens het spelen"),
        )?;
        let path = dir.join(&saved.sound.file);
        project.sounds.insert(saved.name.clone(), saved.sound);
        Ok((saved.name, path))
    }

    pub(super) fn run(&mut self, command: Command, emit: &impl Fn(Event)) -> Result<(), String> {
        match command {
            Command::Open(path) => self.open(path, LaunchMode::Normal, emit),
            Command::ResumeJourney(cp) => {
                let candidate = cp.project_dir.canonicalize().ok().and_then(|dir| {
                    let text = read(&dir).ok()?;
                    let project = Project::parse(&text).ok()?;
                    crate::tutorial::checkpoint_index(&cp, &project)?;
                    Some((dir, text))
                });
                if let Some((dir, text)) = candidate {
                    self.publish(dir, text, true, LaunchMode::Normal, emit)
                } else {
                    emit(Event::JourneyResumeUnavailable(cp.journey_key));
                    Ok(())
                }
            }
            Command::Close => {
                if self.current.take().is_some() {
                    let engine =
                        nada_core::Engine::prepare(&Project::default(), Path::new("."), None)?;
                    self.audio
                        .send(AudioCommand::Engine(Box::new(engine), true))
                        .map_err(|error| error.to_string())?;
                }
                self.previewed = false;
                self.rejected = None;
                Ok(())
            }
            Command::NewStory(project, mode, voice) => {
                let name = match mode {
                    LaunchMode::Journey(key) => format!(
                        "Reis {} · {}",
                        key.slug().to_uppercase(),
                        key.bead.name_nl()
                    ),
                    _ => "Obsidian".into(),
                };
                let path = unique_studio_folder(&self.project_root, &name)?;
                new_story(&path, &project, voice.as_deref())?;
                self.open(path, mode, emit)
            }
            Command::NewVoiceJourney(mut project, source) => {
                let key = nada_core::journey::JourneyKey::new(
                    nada_core::journey::JourneyId::Stem,
                    nada_core::journey::JourneyLevel::Diepte,
                );
                let path = unique_studio_folder(&self.project_root, "Reis 5B · Stem")?;
                fs::create_dir(&path).map_err(io_error)?;
                let saved = carry_voice_into_journey(&source, &path, &mut project)
                    .and_then(|missing| new_story(&path, &project, None).map(|()| missing));
                let missing = saved.inspect_err(|_| {
                    let _ = fs::remove_dir_all(&path);
                })?;
                self.open(path, LaunchMode::Journey(key), emit)?;
                if missing {
                    emit(Event::Status(
                        "Je stemopname ontbreekt. Je hoort de voorbeeldstem.".into(),
                    ));
                }
                Ok(())
            }
            Command::NewLibrary(prepared, mode) => {
                let path = unique_studio_folder(
                    &self.project_root,
                    if mode == LaunchMode::Kweek {
                        "Kweek"
                    } else {
                        "Bibliotheek"
                    },
                )?;
                fresh_folder(&path)?;
                let result = (|| {
                    prepared
                        .materialize_into(&path)
                        .map_err(|error| error.to_string())?;
                    nada_core::new_project_from_text(&path, &prepared.project.to_text()?)
                })();
                if let Err(error) = result {
                    let _ = fs::remove_dir_all(&path);
                    return Err(error);
                }
                self.open(path, mode, emit)
            }
            Command::NewKweek(project) => {
                let path = unique_studio_folder(&self.project_root, "Kweek")?;
                crate::kweek::open_kweek_project(&project, &path)?;
                self.open(path, LaunchMode::Kweek, emit)
            }
            Command::Example => {
                example(&self.first_light)?;
                self.open(self.first_light.clone(), LaunchMode::Normal, emit)
            }
            Command::SeedChimera(vibe) => {
                let title = crate::vibes::folder_name_for_vibe(vibe.as_deref());
                let path = unique_studio_folder(&self.project_root, &title)?;
                let project = crate::vibes::seed_chimera_universe(
                    vibe.as_deref(),
                    crate::vibes::fresh_salt(),
                );
                nada_core::new_project_from_text(&path, &project.to_text()?)?;
                self.open(path, LaunchMode::Chimera, emit)
            }
            Command::Showcase(kind) => {
                let text = build_showcase_project(kind)?.to_text()?;
                let path = loop {
                    let path = unique_studio_folder(&self.project_root, kind.title())?;
                    match fs::create_dir(&path) {
                        Ok(()) => break path,
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                        Err(error) => return Err(io_error(error)),
                    }
                };
                if let Err(error) = nada_core::new_project_from_text(&path, &text) {
                    let _ = fs::remove_dir_all(&path);
                    return Err(error);
                }
                self.open(path, LaunchMode::Showcase(kind), emit)
            }
            Command::NewPaint => {
                let path = unique_studio_folder(&self.project_root, "Painted")?;
                let mut project = Project::default();
                crate::model::add_track(&mut project, "paint", None);
                nada_core::new_project_from_text(&path, &project.to_text()?)?;
                self.open(path, LaunchMode::Paint, emit)
            }
            Command::NewVoid => {
                let path = unique_studio_folder(&self.project_root, "Void")?;
                let project = Project::default();
                nada_core::new_project_from_text(&path, &project.to_text()?)?;
                self.open(path, LaunchMode::Void, emit)
            }
            Command::SaveAs(path) => {
                let (doc, _) = self.current.as_ref().ok_or("Open a project first.")?;
                copy_project(doc, &path)?;
                self.open(path, LaunchMode::New, emit)
            }
            Command::Edit(base, project) => self.edit(&base, &project, emit),
            Command::RecordNotes(base, project, take) => {
                self.record_notes(&base, project, take, emit)
            }
            Command::ProposeRemainder(tag, base, source, frames) => {
                let propose = (|| {
                    if frames.is_empty() {
                        return Ok(None);
                    }
                    self.active(&base)?;
                    let text = source.as_deref().unwrap_or(&base.text);
                    let before = Project::parse(text)?;
                    let mut project = before.clone();
                    let (_, path) = Self::add_remainder(&base.dir, &mut project, &frames)?;
                    let proposed_text = match edited_project_text(text, &before, &project) {
                        Ok(text) => text,
                        Err(error) => {
                            let _ = fs::remove_file(path);
                            return Err(error);
                        }
                    };
                    Ok(Some(Box::new(nada_agent::PendingChange {
                        dir: base.dir.clone(),
                        diff: nada_agent::ProjectDiff::between(&base.text, &proposed_text),
                        original_text: base.text.clone(),
                        proposed_text,
                        generated_files: vec![path],
                        wrote_full_project: false,
                    })))
                })();
                match propose {
                    Ok(Some(change)) => emit(Event::RemainderProposed(tag, source, change)),
                    Ok(None) => emit(Event::Remainder {
                        tag,
                        kept: false,
                        name: String::new(),
                    }),
                    Err(error) => emit(Event::RemainderFailed(tag, error)),
                }
                Ok(())
            }
            Command::SaveRemainder(tag, base, frames) => {
                let save = (|| {
                    if frames.is_empty() {
                        return Ok(None);
                    }
                    self.active(&base)?;
                    let mut project = base.project.clone();
                    let (name, path) = Self::add_remainder(&base.dir, &mut project, &frames)?;
                    let commit = edited_text(&base, &project).and_then(|text| {
                        nada_core::commit_if_current(&base.dir, &base.text, &text)
                    });
                    if let Err(error) = commit {
                        let _ = fs::remove_file(path);
                        return Err(error);
                    }
                    self.reload(emit)?;
                    Ok(Some(name))
                })();
                match save {
                    Ok(name) => emit(Event::Remainder {
                        tag,
                        kept: name.is_some(),
                        name: name.unwrap_or_default(),
                    }),
                    Err(error) => emit(Event::RemainderFailed(tag, error)),
                }
                Ok(())
            }
            Command::LiveAgentPreview { base, doc, current } => {
                // Superseded queued layers cost only a flag read. Also check after decoding:
                // Stop or a newer layer can arrive during an expensive sample load.
                if current.is_current() {
                    let engine = self
                        .active(&base)
                        .and_then(|session| session.preview(&doc.project));
                    if current.is_current() {
                        match engine {
                            Ok(engine) => {
                                self.audio
                                    .send(AudioCommand::PreviewEngine(Box::new(engine), current))
                                    .map_err(|e| e.to_string())?;
                                self.previewed = true;
                            }
                            Err(_) => emit(Event::LiveAgentPreviewFailed(current)),
                        }
                    }
                }
                Ok(())
            }
            Command::PreviewText(text) => {
                if let Some((doc, _)) = &self.current {
                    let session = Session::for_studio(&doc.dir, &text)?;
                    self.audio
                        .send(AudioCommand::Engine(Box::new(session.engine(None)?), false))
                        .map_err(|e| e.to_string())?;
                    self.previewed = true;
                }
                Ok(())
            }
            Command::PreviewProposal(text, current) => {
                if current.is_current()
                    && let Some((doc, _)) = &self.current
                {
                    let session = Session::for_studio(&doc.dir, &text)?;
                    let engine = Box::new(session.engine(None)?);
                    self.audio
                        .send(AudioCommand::PreviewEngine(engine, current))
                        .map_err(|e| e.to_string())?;
                    self.previewed = true;
                }
                Ok(())
            }
            Command::ListenChange(draft, beat, generation, receipt, current) => {
                if !current.is_current() {
                    return Ok(());
                }
                let (doc, original) = self.current.as_ref().ok_or("Open a project first.")?;
                use nada_core::{
                    journey::{journey_voice_onset, journey_voice_track},
                    live::ListenReceipt,
                };
                let staged = draft
                    .as_ref()
                    .map(|text| Session::for_studio(&doc.dir, text))
                    .transpose()?;
                let session = staged.as_ref().unwrap_or(original);
                let voice = if matches!(receipt, Some(ListenReceipt::Voice(_))) {
                    Some(journey_voice_track(&original.project).ok_or("Het stemspoor ontbreekt.")?)
                } else {
                    None
                };
                let beat = if let Some(name) = voice {
                    session
                        .project
                        .tracks
                        .get(name)
                        .and_then(journey_voice_onset)
                        .ok_or("De stemlijn heeft nog geen klank.")?
                } else {
                    beat
                };
                let engine = session.engine(voice)?;
                let full_mix = if voice.is_some() {
                    Some(Box::new(session.engine(None)?))
                } else {
                    None
                };
                self.audio
                    .send(AudioCommand::ListenChange {
                        engine: Box::new(engine),
                        beat,
                        generation,
                        receipt,
                        current,
                        full_mix,
                    })
                    .map_err(|e| e.to_string())?;
                // Even a return to the original can still be revoked on the audio worker.
                self.previewed = true;
                Ok(())
            }
            Command::Keep(take) => self.keep(take, emit),
            Command::Import(files, place) => self.import(files, place, emit).map(|_| ()),
            Command::ImportCraft(file) => {
                for name in self.import(vec![file], None, emit)? {
                    emit(Event::CraftSound(name));
                }
                Ok(())
            }
            Command::PrepareEar {
                base,
                reference,
                candidate,
                beat,
                tag,
            } => {
                if let EarCandidate::Anchored(project, anchors, cancelled) = &candidate {
                    let result = self.active(&base).and_then(|session| {
                        render_ear_pair(
                            session,
                            [reference.as_deref().unwrap_or(&base.project), project],
                            *anchors,
                            cancelled,
                        )
                    });
                    if !cancelled.load(std::sync::atomic::Ordering::Acquire) {
                        emit(Event::EarPair(tag, result));
                    }
                    return Ok(());
                }
                let result = (|| {
                    let session = self.active(&base)?;
                    let reference = reference.as_deref().unwrap_or(&base.project);
                    let mut candidate = match candidate {
                        EarCandidate::Anchored(..) => unreachable!(),
                        EarCandidate::Project(candidate) => candidate,
                        EarCandidate::Balance => {
                            let mut candidate = Box::new(reference.clone());
                            let report =
                                nada_core::mix_breath::apply_mix_breath(&mut candidate, &base.dir)?;
                            if let Some(bands) = report.band_deltas_db() {
                                emit(Event::EarBands(tag, bands));
                            }
                            candidate
                        }
                    };
                    let level = |project: &Project| -> Result<f64, String> {
                        let mut engine = session.preview(project)?;
                        let at = (beat * 60.0 * f64::from(nada_core::SAMPLE_RATE)
                            / project.tempo_bpm)
                            .round() as u64;
                        engine.seek_offline(at.saturating_sub(u64::from(nada_core::SAMPLE_RATE)));
                        Ok(nada_core::measure::Measurements::analyze_range(
                            &mut engine,
                            at,
                            at.saturating_add(u64::from(nada_core::SAMPLE_RATE) * 3 / 4),
                        )
                        .loudness_lufs)
                    };
                    let correction = level(reference)? - level(&candidate)?;
                    if correction.is_finite() {
                        candidate.master.gain_db =
                            (candidate.master.gain_db + correction).clamp(-96.0, 24.0);
                    }
                    Ok(candidate)
                })();
                emit(Event::EarPrepared(tag, result));
                Ok(())
            }
            Command::Preview(base, project) => self.preview_graph(&base, &project, false),
            Command::Restore => self.restore(),
            Command::RestartAudio => {
                if let Some((_, session)) = &self.current {
                    self.audio
                        .send(AudioCommand::Engine(Box::new(session.engine(None)?), false))
                        .map_err(|e| e.to_string())?;
                }
                Ok(())
            }
            Command::Undo(redo) => {
                let (doc, _) = self.current.as_ref().ok_or("Open a project first.")?;
                if redo {
                    nada_core::redo(&doc.dir)?;
                } else {
                    nada_core::undo(&doc.dir)?;
                }
                self.refresh(emit)
            }
            Command::Refresh => self.refresh(emit),
            Command::EarBarrier(tag, change) => {
                let installed = match *change {
                    Command::Preview(base, project) => self.preview_graph(&base, &project, true),
                    change => self.run(change, emit),
                };
                emit(Event::EarInstalled(tag, installed));
                Ok(())
            }
            Command::Barrier(tag, inner) => {
                let res = self.run(*inner, emit);
                if res.is_err() {
                    let _ = self.restore();
                }
                emit(Event::Barrier(tag, res));
                Ok(())
            }
            Command::CloseBarrier(tag) => {
                emit(Event::Barrier(tag, Ok(())));
                Ok(())
            }
            Command::Record(capture) => self.record(capture, emit),
            Command::RecordVoice(base, target, take, beat, panic_generation) => {
                self.record_voice(&base, target, take, beat, panic_generation, emit)
            }
            Command::SaveVoiceRecovery(take) => {
                let dir = unique_studio_folder(&self.project_root, "Herstelopname")?;
                let mut project = Project::default();
                project
                    .sounds
                    .insert(START_SOUND.into(), voice_sound(START_SOUND));
                new_story(&dir, &project, Some(&voice_wave(&take)?))?;
                emit(Event::Status(format!(
                    "Je opname is bewaard in {}.",
                    dir.display()
                )));
                Ok(())
            }
            Command::SavePreferences(prefs) => prefs.save(),
            Command::SaveJourneyStrike(folder, pcm) => {
                emit(Event::JourneyStrike(crate::journey_sound::write_strike(
                    &folder, &pcm,
                )));
                Ok(())
            }
        }
    }

    /// The open document as it is on disk now, after any outside change.
    fn fresh(&mut self, emit: &impl Fn(Event)) -> Result<Arc<Document>, String> {
        self.reload(emit)?;
        self.current
            .as_ref()
            .map(|(doc, _)| doc.clone())
            .ok_or_else(|| "Open a project first.".into())
    }

    fn keep(&mut self, take: Staged, emit: &impl Fn(Event)) -> Result<(), String> {
        let current = self.fresh(emit)?;
        let mut project = current.project.clone();
        let folder = current.dir.join("sounds");
        fs::create_dir_all(&folder).map_err(io_error)?;
        let base = crate::model::unique(&take.name, |n| {
            project.sounds.contains_key(n) || folder.join(format!("{n}.wav")).exists()
        });
        let target = folder.join(format!("{base}.wav"));
        fs::rename(&take.path, &target)
            .or_else(|_| fs::copy(&take.path, &target).map(|_| ()))
            .map_err(io_error)?;
        project.sounds.insert(
            base.clone(),
            Sound {
                file: format!("sounds/{base}.wav"),
                ..take.sound
            },
        );
        let result = edited_text(&current, &project)
            .and_then(|text| nada_core::commit_if_current(&current.dir, &current.text, &text))
            .and_then(|()| self.reload(emit));
        match result {
            Ok(()) => {
                let _ = fs::remove_file(&take.path);
                emit(Event::Kept(take.path, base));
                Ok(())
            }
            Err(error) => {
                // Put the take back in the tray's folder so nothing is lost.
                let _ = fs::rename(&target, &take.path);
                Err(error)
            }
        }
    }

    fn import(
        &mut self,
        files: Vec<PathBuf>,
        place: Option<(String, f64)>,
        emit: &impl Fn(Event),
    ) -> Result<Vec<String>, String> {
        let current = self.fresh(emit)?;
        let mut project = current.project.clone();
        let mut copied = Vec::new();
        let mut names = Vec::new();
        let mut beat = place.as_ref().map_or(0., |(_, beat)| *beat);
        let result = (|| {
            for file in &files {
                let sound = crate::dialogs::import_wav_into_project(&current.dir, &project, file)?;
                copied.push(current.dir.join(&sound.sound.file));
                if let Some(track) = place
                    .as_ref()
                    .and_then(|(track, _)| project.tracks.get_mut(track))
                {
                    let length = sound.seconds * project.tempo_bpm / 60.;
                    track.clips.push(Clip::Audio(nada_core::project::AudioClip {
                        start_beats: beat,
                        length_beats: length,
                        sound: sound.name.clone(),
                        ..Default::default()
                    }));
                    beat += length;
                }
                names.push(sound.name.clone());
                project.sounds.insert(sound.name, sound.sound);
            }
            let text = edited_text(&current, &project)?;
            nada_core::commit_if_current(&current.dir, &current.text, &text)?;
            self.reload(emit)
        })();
        if result.is_err() {
            for file in copied {
                let _ = fs::remove_file(file);
            }
        } else {
            emit(Event::Status(format!(
                "Added {} sound{}",
                files.len(),
                if files.len() == 1 { "" } else { "s" }
            )));
        }
        result.map(|()| names)
    }

    fn recorded_document(
        &mut self,
        base: &Document,
        emit: &impl Fn(Event),
    ) -> Result<Arc<Document>, String> {
        if self
            .current
            .as_ref()
            .is_none_or(|(doc, _)| doc.dir != base.dir)
        {
            return Err("De opname hoort bij het vorige stuk.".into());
        }
        // Explicit saves must report invalid disk edits even if the watcher reported them already.
        self.rejected = None;
        self.fresh(&|event| match event {
            Event::Loaded(doc, ..) => emit(Event::RecordingBase(doc)),
            event => emit(event),
        })
    }

    fn commit_recording(
        &mut self,
        current: &Document,
        project: &Project,
        wav: &RecordedWave,
    ) -> Result<Arc<Document>, String> {
        self.edit(current, project, &|_| {})
            .map_err(|e| wav.recovery(e))?;
        self.current
            .as_ref()
            .map(|(doc, _)| doc.clone())
            .ok_or_else(|| wav.recovery("Het stuk is gesloten.".into()))
    }

    fn record_voice(
        &mut self,
        base: &Document,
        target: VoiceTarget,
        take: VoiceTake,
        beat: f64,
        panic_generation: u64,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        let names = std::iter::once("stem".to_owned()).chain((2..).map(|i| format!("stem-{i}")));
        let wav = RecordedWave::save(base, names, take.rate, take.channels, &take.frames)?;
        let current = self
            .recorded_document(base, emit)
            .map_err(|e| wav.recovery(e))?;
        let missing_track = target.missing_track(&current.project);
        // A Guide stem adds a fresh layer, so its proposal can use the latest disk revision.
        if !missing_track && target != VoiceTarget::GuideStem {
            self.active(base).map_err(|e| wav.recovery(e))?;
        }
        let mut project = current.project.clone();
        let name = wav.register(&mut project);
        if !missing_track {
            target
                .place_take(&mut project, &name, &take, beat)
                .map_err(|e| wav.recovery(e))?;
        }
        if target == VoiceTarget::GuideStem {
            let text = edited_text(&current, &project).map_err(|e| wav.recovery(e))?;
            let change = nada_agent::PendingChange {
                dir: current.dir.clone(),
                original_text: current.text.clone(),
                diff: nada_agent::ProjectDiff::between(&current.text, &text),
                proposed_text: text,
                generated_files: vec![wav.path.clone()],
                wrote_full_project: false,
            };
            emit(Event::VoiceProposed(VoiceProposal {
                change: Box::new(change),
                name,
                beat,
                panic_generation,
                path: wav.path,
            }));
        } else {
            let doc = self.commit_recording(&current, &project, &wav)?;
            let destination = if missing_track {
                RecordingDestination::MissingTrack(wav.path)
            } else {
                let phrase = match target {
                    VoiceTarget::KweekSpecimen(_) => doc
                        .assets
                        .sound_frames(&name)
                        .map(|frames| VoicePhrase::analyse(&frames)),
                    _ => None,
                };
                RecordingDestination::Voice(target, name, phrase)
            };
            emit(Event::Recorded(doc, destination, None));
        }
        Ok(())
    }

    fn record(&mut self, capture: Capture, emit: &impl Fn(Event)) -> Result<(), String> {
        let Capture {
            base,
            track,
            beat,
            rate,
            channels,
            frames,
        } = capture;
        if frames.is_empty() {
            return Err("Er is geen geluid opgenomen.".into());
        }
        let base = base.ok_or("Er hoort geen stuk bij deze opname.")?;
        let wav = RecordedWave::save(
            &base,
            (1..).map(|i| format!("take-{i:02}")),
            rate,
            channels,
            &frames,
        )?;
        let current = self
            .recorded_document(&base, emit)
            .map_err(|e| wav.recovery(e))?;
        let mut project = current.project.clone();
        let name = wav.register(&mut project);
        let seconds = frames.len() as f64 / f64::from(rate);
        let destination = track
            .as_ref()
            .and_then(|track| project.tracks.get_mut(track));
        let missing_track = track.is_some() && destination.is_none();
        if let Some(destination) = destination {
            destination
                .clips
                .push(Clip::Audio(nada_core::project::AudioClip {
                    start_beats: beat,
                    length_beats: seconds * project.tempo_bpm / 60.,
                    sound: name.clone(),
                    ..Default::default()
                }));
        }
        let doc = self.commit_recording(&current, &project, &wav)?;
        let destination = if missing_track {
            RecordingDestination::MissingTrack(wav.path)
        } else if track.is_none() {
            RecordingDestination::Sketch(name)
        } else {
            RecordingDestination::Track
        };
        emit(Event::Recorded(doc, destination, None));
        Ok(())
    }
}

fn read(dir: &Path) -> Result<String, String> {
    let path = dir.join(PROJECT_FILE);
    fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn edited_text(base: &Document, project: &Project) -> Result<String, String> {
    edited_project_text(&base.text, &base.project, project)
}

pub(crate) fn edited_project_text(
    source: &str,
    before: &Project,
    project: &Project,
) -> Result<String, String> {
    let mut text: DocumentMut = source
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let before: DocumentMut = before
        .to_text()?
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let after: DocumentMut = project
        .to_text()?
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    // Patch changed values into the original so unrelated comments and source notes survive.
    patch_table(text.as_table_mut(), before.as_table(), after.as_table());
    let result = text.to_string();
    if Project::parse(&result).is_ok_and(|parsed| parsed == *project) {
        Ok(result)
    } else {
        project.to_text()
    }
}

fn same_item(a: &Item, b: &Item) -> bool {
    if let (Some(a), Some(b)) = (a.as_table_like(), b.as_table_like()) {
        same_table(a, b)
    } else if let (Some(a), Some(b)) = (a.as_array_of_tables(), b.as_array_of_tables()) {
        a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_table(a, b))
    } else {
        a.to_string() == b.to_string()
    }
}

fn same_table(a: &dyn TableLike, b: &dyn TableLike) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(key, value)| b.get(key).is_some_and(|other| same_item(value, other)))
}

fn patch_table(original: &mut dyn TableLike, before: &dyn TableLike, after: &dyn TableLike) {
    for (key, _) in before.iter() {
        if !after.contains_key(key) {
            original.remove(key);
        }
    }
    for (key, next) in after.iter() {
        let previous = before.get(key);
        if previous.is_some_and(|item| same_item(item, next)) {
            continue;
        }
        if let (Some(previous), Some(current)) = (previous, original.get_mut(key)) {
            if let (Some(a), Some(b), Some(c)) = (
                current.as_table_like_mut(),
                previous.as_table_like(),
                next.as_table_like(),
            ) {
                patch_table(a, b, c);
                continue;
            }
            if let (Some(a), Some(b), Some(c)) = (
                current.as_array_of_tables_mut(),
                previous.as_array_of_tables(),
                next.as_array_of_tables(),
            ) && a.len() == b.len()
                && b.len() == c.len()
            {
                for ((current, previous), next) in a.iter_mut().zip(b.iter()).zip(c.iter()) {
                    patch_table(current, previous, next);
                }
                continue;
            }
            let mut replacement = next.clone();
            if let (Item::Value(old), Item::Value(new)) = (&*current, &mut replacement) {
                *new.decor_mut() = old.decor().clone();
            }
            *current = replacement;
        } else {
            original.insert(key, next.clone());
        }
    }
}

fn io_error(e: std::io::Error) -> String {
    e.to_string()
}

fn copy_project(doc: &Document, path: &Path) -> Result<(), String> {
    let bank = MomentBank::load(&doc.dir);
    let moments: Vec<_> = MomentSlot::ALL
        .into_iter()
        .filter_map(|slot| bank.get(slot))
        .collect();
    let mut files: BTreeSet<_> = doc
        .project
        .sounds
        .values()
        .map(|sound| sound.file.clone())
        .collect();
    for moment in &moments {
        files.extend(
            Project::parse(&moment.toml)?
                .sounds
                .into_values()
                .map(|sound| sound.file),
        );
    }
    let root = doc.dir.canonicalize().map_err(io_error)?;
    let sources = files
        .into_iter()
        .map(|file| {
            let source = root.join(&file).canonicalize().map_err(|error| {
                format!("Klankbestand {file} kan niet worden gekopieerd. {error}")
            })?;
            if !source.starts_with(&root) || !source.is_file() {
                return Err(format!(
                    "Kies voor {file} een klankbestand binnen je projectmap."
                ));
            }
            Ok((source, file))
        })
        .collect::<Result<Vec<_>, String>>()?;

    fresh_folder(path)?;
    for (source, file) in sources {
        let dest = path.join(file);
        fs::create_dir_all(dest.parent().ok_or("Klankenmap ontbreekt.")?).map_err(io_error)?;
        fs::copy(source, dest).map_err(io_error)?;
    }
    if !moments.is_empty() {
        let folder = path.join(".nada").join("moments");
        fs::create_dir_all(&folder).map_err(io_error)?;
        for moment in moments {
            fs::write(folder.join(moment.slot.filename()), &moment.toml).map_err(io_error)?;
        }
    }
    nada_core::new_project_from_text(path, &doc.text)
}

fn fresh_folder(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(io_error)?;
    if fs::read_dir(path).map_err(io_error)?.next().is_some() {
        return Err(format!(
            "{} is niet leeg. Kies een nieuwe map.",
            path.display()
        ));
    }
    Ok(())
}

fn unique_studio_folder(root: &Path, base: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(io_error)?;
    let name = crate::model::unique(base, |n| root.join(n).symlink_metadata().is_ok());
    Ok(root.join(name))
}

/// A living alien starter universe in Free time, newly generated on every call.
#[cfg(test)]
pub fn chimera_seed_project() -> Project {
    crate::vibes::seed_chimera_universe(None, crate::vibes::fresh_salt())
}

fn example(path: &Path) -> Result<(), String> {
    if path.join(PROJECT_FILE).is_file() {
        return Ok(());
    }
    fresh_folder(path)?;
    let folder = path.join("sounds");
    fs::create_dir(&folder).map_err(io_error)?;
    for (file, bytes) in [
        (
            "glass.wav",
            &include_bytes!("../../../examples/first/sounds/glass.wav")[..],
        ),
        (
            "kick.wav",
            &include_bytes!("../../../examples/first/sounds/kick.wav")[..],
        ),
        (
            "brush.wav",
            &include_bytes!("../../../examples/first/sounds/brush.wav")[..],
        ),
        (
            "reed.wav",
            &include_bytes!("../../../examples/first/sounds/reed.wav")[..],
        ),
    ] {
        fs::write(folder.join(file), bytes).map_err(io_error)?;
    }
    let mut project = Project::parse(include_str!("../../../examples/first/project.toml"))?;
    for (source, name) in [
        ("glass", "glas"),
        ("pocket", "zak"),
        ("bass", "bas"),
        ("cloud", "wolk"),
        ("breath", "adem"),
    ] {
        crate::model::rename_channel(&mut project, &crate::Channel::Track(source.into()), name);
    }
    let original = project.to_text()?;
    // Add section markers to the bundled first-run copy.
    let text = format!(
        "{original}\n[sections.begin]\nstart_beats = 0\nlength_beats = 8\n\n[sections.refrein]\nstart_beats = 8\nlength_beats = 8\n"
    );
    nada_core::new_project_from_text(path, &text)
}

pub(super) fn new_story(dir: &Path, project: &Project, voice: Option<&[u8]>) -> Result<(), String> {
    let text = project.to_text()?;
    let path = if let Some(wav) = voice {
        fs::create_dir_all(dir).map_err(io_error)?;
        Some(create_voice_file(
            &dir.canonicalize().map_err(io_error)?,
            START_SOUND,
            |mut file| file.write_all(wav).map_err(io_error),
        )?)
    } else {
        None
    };
    let result = nada_core::new_project_from_text(dir, &text);
    if result.is_err()
        && let Some(path) = path
    {
        let _ = fs::remove_file(path);
    }
    result
}

/// Carry a kept take into its own sounds folder. True means a recording went missing.
fn carry_voice_into_journey(
    source: &Path,
    dest: &Path,
    project: &mut Project,
) -> Result<bool, String> {
    let source_text = match fs::read_to_string(source.join(nada_core::PROJECT_FILE)) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(io_error(err)),
    };
    let original = Project::parse(&source_text)?;
    if original.journey_key != Some(nada_core::journey::JourneyId::Stem.into()) {
        return Ok(false);
    }
    let Some((name, track)) = nada_core::journey::journey_voice_track(&original)
        .and_then(|name| original.tracks.get_key_value(name))
    else {
        return Ok(false);
    };
    let root = source.canonicalize().map_err(io_error)?;
    let mut inputs = std::collections::BTreeMap::new();
    for clip in &track.clips {
        let Clip::Audio(clip) = clip else { continue };
        if inputs.contains_key(&clip.sound) {
            continue;
        }
        let sound = original
            .sounds
            .get(&clip.sound)
            .ok_or("De stemopname mist haar geluidsbron.")?;
        let input = root.join(&sound.file).canonicalize().and_then(|wav| {
            if !wav.starts_with(&root) {
                return Err(std::io::Error::other(
                    "De stemopname ligt buiten je project.",
                ));
            }
            fs::File::open(wav)
        });
        match input {
            Ok(input) => {
                inputs.insert(clip.sound.clone(), (sound.clone(), input));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(error) => return Err(io_error(error)),
        }
    }
    let mut track = track.clone();
    track
        .sends
        .retain(|bus, _| project.returns.contains_key(bus));
    track.automation.retain(|path, _| {
        path.strip_prefix("sends.")
            .and_then(|path| path.strip_suffix(".gain_db"))
            .is_none_or(|bus| track.sends.contains_key(bus))
    });
    for device in track.instrument.iter_mut().chain(&mut track.fx) {
        if device.sidechain.as_ref().is_some_and(|source| {
            source != name && (source == "voorbeeldstem" || !project.tracks.contains_key(source))
        }) {
            device.sidechain = None;
        }
    }
    let mut copied = std::collections::BTreeMap::new();
    for clip in &mut track.clips {
        let Clip::Audio(clip) = clip else { continue };
        if let Some(new_name) = copied.get(&clip.sound) {
            clip.sound.clone_from(new_name);
            continue;
        }
        let (mut sound, mut input) = inputs.remove(&clip.sound).unwrap();
        let new_name = crate::model::unique("eigen_stem", |name| project.sounds.contains_key(name));
        let file = format!("sounds/{new_name}.wav");
        fs::create_dir_all(dest.join("sounds")).map_err(io_error)?;
        let mut output = fs::File::create_new(dest.join(&file)).map_err(io_error)?;
        std::io::copy(&mut input, &mut output).map_err(io_error)?;
        sound.file = file;
        project.sounds.insert(new_name.clone(), sound);
        copied.insert(clip.sound.clone(), new_name.clone());
        clip.sound = new_name;
    }
    project.tracks.remove("voorbeeldstem");
    project.order.retain(|n| n != "voorbeeldstem" && n != name);
    project.order.push(name.clone());
    project.tracks.insert(name.clone(), track);
    project.validate().map(|()| false)
}

struct RecordedWave {
    name: String,
    path: PathBuf,
}

impl RecordedWave {
    fn save(
        base: &Document,
        names: impl Iterator<Item = String>,
        rate: u32,
        channels: u16,
        frames: &[Frame],
    ) -> Result<Self, String> {
        let folder = sounds_folder(&base.dir)?;
        for name in names {
            if base.project.sounds.contains_key(&name) {
                continue;
            }
            let path = folder.join(format!("{name}.wav"));
            let file = match fs::File::create_new(&path) {
                Ok(file) => file,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io_error(e)),
            };
            if let Err(error) =
                write_wave(BufWriter::new(file), rate, channels, frames.iter().copied())
            {
                let _ = fs::remove_file(&path);
                return Err(error);
            }
            return Ok(Self { name, path });
        }
        Err("Geen vrije naam voor je opname gevonden.".into())
    }

    fn register(&self, project: &mut Project) -> String {
        let name = crate::model::unique(&self.name, |s| project.sounds.contains_key(s));
        project.sounds.insert(name.clone(), voice_sound(&self.name));
        name
    }

    fn recovery(&self, error: String) -> String {
        format!("Je opname is bewaard in {}. {error}", self.path.display())
    }
}

fn sounds_folder(dir: &Path) -> Result<PathBuf, String> {
    let folder = dir.join("sounds");
    fs::create_dir_all(&folder).map_err(io_error)?;
    if !folder.canonicalize().map_err(io_error)?.starts_with(dir) {
        return Err("De map sounds moet binnen het stuk staan.".into());
    }
    Ok(folder)
}

fn create_voice_file(
    dir: &Path,
    name: &str,
    write: impl FnOnce(fs::File) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let path = sounds_folder(dir)?.join(format!("{name}.wav"));
    let file = fs::File::create_new(&path).map_err(io_error)?;
    if let Err(error) = write(file) {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

pub(crate) fn voice_wave(take: &VoiceTake) -> Result<Arc<[u8]>, String> {
    let mut wav = Vec::new();
    write_wave(
        Cursor::new(&mut wav),
        take.rate,
        take.channels,
        take.frames.iter().copied(),
    )?;
    Ok(wav.into())
}

fn write_wave(
    writer: impl Write + Seek,
    rate: u32,
    channels: u16,
    samples: impl Iterator<Item = Frame>,
) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::new(writer, spec).map_err(|e| e.to_string())?;
    for frame in samples {
        for sample in &frame[..channels as usize] {
            wav.write_sample(*sample).map_err(|e| e.to_string())?;
        }
    }
    wav.finalize().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_recording_opens_five_b_with_the_example_voice() {
        use nada_core::journey::{
            JourneyEdition, JourneyId, JourneyKey, JourneyLevel, build_journey, build_journey_key,
        };
        let root = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-moved-voice",
        )
        .unwrap();
        let from = root.join("five-a");
        let mut basis = build_journey(JourneyId::Stem, JourneyEdition::Starter).unwrap();
        basis.sounds.insert("zin".into(), voice_sound("zin"));
        basis.order.push("Stemopname".into());
        basis.tracks.insert(
            "Stemopname".into(),
            nada_core::project::Track {
                clips: vec![Clip::Audio(nada_core::project::AudioClip {
                    sound: "zin".into(),
                    length_beats: 1.,
                    ..Default::default()
                })],
                ..Default::default()
            },
        );
        let source = basis.to_text().unwrap();
        nada_core::new_project_from_text(&from, &source).unwrap();
        let (audio, _playback) = mpsc::channel();
        let (send, events) = mpsc::channel();
        let mut worker = Worker::with_project_root(audio, root.clone());
        let key = JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte);
        let depth = build_journey_key(key, JourneyEdition::Starter).unwrap();
        worker
            .run(
                Command::NewVoiceJourney(Box::new(depth.clone()), from.clone()),
                &|event| send.send(event).unwrap(),
            )
            .unwrap();
        let Event::Loaded(doc, true, LaunchMode::Journey(opened_key)) = events.try_recv().unwrap()
        else {
            panic!("5B did not open")
        };
        assert_eq!(opened_key, key);
        assert_eq!(doc.project, depth);
        assert!(doc.project.tracks.contains_key("voorbeeldstem"));
        assert!(
            matches!(events.try_recv(), Ok(Event::Status(message)) if message.contains("voorbeeldstem"))
        );
        assert_eq!(read(&from).unwrap(), source);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recorded_or_example_voice_reaches_depth_even_after_removing_the_basis_folder() {
        use nada_core::journey::{
            JourneyEdition, JourneyId, JourneyKey, JourneyLevel, build_journey, build_journey_key,
        };
        let key = JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte);
        let root = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-voice-journey",
        )
        .unwrap();
        for recorded in [false, true] {
            let from = root.join(format!("five-a-{recorded}"));
            let into = root.join(format!("five-b-{recorded}"));
            let mut basis = build_journey(JourneyId::Stem, JourneyEdition::Starter).unwrap();
            let mut depth = build_journey_key(key, JourneyEdition::Starter).unwrap();
            let track_name = if recorded {
                "Stemopname"
            } else {
                "voorbeeldstem"
            };
            let track = if recorded {
                basis.sounds.insert("zin".into(), voice_sound("zin"));
                nada_core::project::Track {
                    clips: vec![Clip::Audio(nada_core::project::AudioClip {
                        sound: "zin".into(),
                        length_beats: 1.,
                        ..Default::default()
                    })],
                    ..Default::default()
                }
            } else {
                let mut voice = depth.tracks[track_name].clone();
                voice.gain_db = -12.5;
                voice
            };
            let mut track = track;
            if recorded {
                use nada_core::project::{Bus, Device, Setting};
                basis.returns.insert("opnamegalm".into(), Bus::default());
                track.sends.insert("opnamegalm".into(), -9.);
                track.automation.insert(
                    "sends.opnamegalm.gain_db".into(),
                    vec![(0., Setting::Number(-10.))],
                );
                basis.order.push("trigger".into());
                basis.tracks.insert("trigger".into(), Default::default());
                track.fx.push(Device {
                    kind: "compressor".into(),
                    name: Some("duck".into()),
                    sidechain: Some("trigger".into()),
                    ..Default::default()
                });
            }
            basis.order.push(track_name.into());
            basis.tracks.insert(track_name.into(), track.clone());
            nada_core::new_project_from_text(&from, &basis.to_text().unwrap()).unwrap();
            if recorded {
                fs::create_dir_all(from.join("sounds")).unwrap();
                let file = fs::File::create(from.join(&basis.sounds["zin"].file)).unwrap();
                write_wave(file, 48_000, 1, [[0.25f32, 0.25]; 128].into_iter()).unwrap();
            }
            fs::create_dir_all(&into).unwrap();
            carry_voice_into_journey(&from, &into, &mut depth).unwrap();
            fs::remove_dir_all(&from).unwrap();
            new_story(&into, &depth, None).unwrap();
            let opened = nada_core::Session::open(&into).unwrap();
            let transferred = &opened.project.tracks[track_name];
            if recorded {
                assert!(transferred.sends.is_empty());
                assert!(transferred.automation.is_empty());
                assert_eq!(transferred.fx[0].sidechain, None);
                let Clip::Audio(clip) = &transferred.clips[0] else {
                    panic!("missing local recording")
                };
                assert_eq!(
                    opened.assets().sound_frames(&clip.sound).unwrap().len(),
                    128
                );
            } else {
                assert_eq!(transferred, &track);
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn glass_and_anchored_ear_match_source_dsp() {
        use nada_core::{
            SAMPLE_RATE,
            live::Live,
            measure::{approach_power, true_peak},
            samaveda::{SamavikaraOp, apply_samavikara_anchored},
        };
        let text = r#"tempo_bpm=120
order=['stem']
[tracks.stem.instrument]
kind='synth'
[[tracks.stem.clips]]
kind='notes'
start_beats=0
length_beats=12
notes='''0 D4 1 0.8
2 F4 2 0.8
4 G4 2 0.8
6 D4 2 0.8'''"#;
        let session = Session::for_studio(Path::new("."), text).unwrap();
        let base = &session.project;
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        let huge = nada_core::samaveda::EarAnchor {
            start: 0,
            approach_end: 24000,
            end: 1 << 50,
        };
        assert!(render_ear_pair(&session, [base, base], [huge; 2], &cancelled).is_err());
        let active = std::sync::atomic::AtomicBool::new(false);
        let long = nada_core::samaveda::EarAnchor {
            start: 0,
            approach_end: 24000,
            end: 10 * u64::from(SAMPLE_RATE),
        };
        assert_eq!(
            render_ear_pair(&session, [base, base], [long; 2], &active)
                .unwrap()
                .frames
                .len(),
            20 * SAMPLE_RATE as usize
        );
        for op in [Some(SamavikaraOp::Virama), Some(SamavikaraOp::Stobha), None] {
            let mut candidate = base.clone();
            let pair = if let Some(op) = op {
                apply_samavikara_anchored(&mut candidate, "stem", Some(0), op)
                    .unwrap()
                    .1
                    .unwrap()
            } else {
                nada_core::arranger::arrange_project(
                    &mut candidate,
                    nada_core::arranger::VormBoog::SamavedaKoor,
                )
                .unwrap()
                .ear_anchors
                .unwrap()
            };
            candidate.master.gain_db -= 8.;
            let heard = render_ear_pair(&session, [base, &candidate], pair, &active).unwrap();
            let pcm: Vec<_> = heard.frames.samples().collect();
            let (before, after) = pcm.split_at(heard.before_len);
            let approach = |s: &[Frame], a: nada_core::samaveda::EarAnchor| {
                approach_power(&s[..(a.approach_end - a.start) as usize])
            };
            let delta = 10. * (approach(before, pair[0]) / approach(after, pair[1])).log10();
            assert!(delta.abs() <= 0.2, "{op:?}: {delta} dB");
            assert!(true_peak(&pcm) <= 0.951);
            assert_eq!(before.len(), (pair[0].end - pair[0].start) as usize);
            assert_eq!(after.len(), (pair[1].end - pair[1].start) as usize);
            if op == Some(SamavikaraOp::Virama) {
                let gap = (after.len() - before.len()) as f64 / f64::from(SAMPLE_RATE);
                assert!((gap - 0.72).abs() < 0.001);
                let from =
                    (pair[1].approach_end - pair[1].start) as usize + SAMPLE_RATE as usize / 2;
                assert!(
                    approach_power(&after[from..from + 240]) < 1e-5,
                    "pause was boosted"
                );
            }
            if op == Some(SamavikaraOp::Stobha) {
                assert_eq!(pair[0], pair[1]);
            }
            if op.is_none() {
                assert!(pair[1].start > pair[0].start);
            }
            let (mut live, mut output) = Live::null(session.preview(base).unwrap());
            live.play().unwrap();
            live.audition_pair(71, heard.frames.clone()).unwrap();
            let mut block = vec![[0.; 2]; heard.frames.len() - 1];
            output.render(&mut block);
            assert_eq!(live.take_finished_pair(), None);
            assert_eq!(block[4096], pcm[4096]);
            output.render(&mut [[0.; 2]; 1]);
            assert_eq!(live.take_finished_pair(), Some(71));
        }
    }

    #[test]
    fn only_latest_live_layer_reaches_audio_and_restore_recovers_original_engine() {
        let dir = PathBuf::from(".");
        let original = Project::default().to_text().unwrap();
        let session = Session::for_studio(&dir, &original).unwrap();
        let base = Arc::new(Document::new(dir.clone(), original, &session));
        let (audio, installed) = mpsc::channel();
        let mut worker = Worker::with_project_root(audio, dir);
        worker.current = Some((base.clone(), session));
        let text = "order=['bas']\n[tracks.bas.instrument]\nkind='sub808'\n[[tracks.bas.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=4\nnotes='0 D2 3 0.9'";
        let doc = Arc::new(base.with_committed(text.into(), Project::parse(text).unwrap()));
        let preview = |current| Command::LiveAgentPreview {
            base: base.clone(),
            doc: doc.clone(),
            current,
        };
        let current = Arc::new(nada_core::live::ProposalToken::default());
        let no_error = |_| panic!("unexpected worker event");
        let revoked = Arc::new(nada_core::live::ProposalToken::default());
        revoked.revoke();
        worker.run(preview(revoked), &no_error).unwrap();
        assert!(installed.try_recv().is_err());
        worker.run(preview(current.clone()), &no_error).unwrap();
        let AudioCommand::PreviewEngine(mut engine, token) = installed.try_recv().unwrap() else {
            panic!("expected preview engine")
        };
        assert!(Arc::ptr_eq(&token, &current));
        assert_eq!(engine.track_names(), &["bas"]);
        let mut frames = vec![[0.; 2]; 4096];
        engine.render(&mut frames);
        assert!(frames.iter().flatten().any(|s| s.abs() > 0.001));
        current.revoke();
        worker.run(Command::Restore, &no_error).unwrap();
        worker.run(preview(current), &no_error).unwrap();
        let AudioCommand::Engine(engine, false) = installed.try_recv().unwrap() else {
            panic!("expected original engine")
        };
        assert!(engine.track_names().is_empty());
        assert!(installed.try_recv().is_err());
    }

    #[test]
    fn ear_worker_matches_the_two_heard_phrases_without_saving_or_installing() {
        let dir = PathBuf::from(".");
        let text = "order=['keys']\n[master]\ngain_db=-6\n[tracks.keys.instrument]\nkind='synth'\n[[tracks.keys.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=8\nnotes='0 G3 7 0.8'";
        let session = Session::for_studio(&dir, text).unwrap();
        let base = Arc::new(Document::new(dir.clone(), text.to_owned(), &session));
        let mut candidate = base.project.clone();
        candidate.master.gain_db = -18.0;
        let (audio, pending_audio) = mpsc::channel();
        let mut worker = Worker::with_project_root(audio, dir);
        worker.current = Some((base.clone(), session));
        let (events, rx) = mpsc::channel();
        worker
            .run(
                Command::PrepareEar {
                    base: base.clone(),
                    reference: None,
                    beat: 1.0,
                    tag: 55,
                    candidate: EarCandidate::Project(Box::new(candidate)),
                },
                &|event| events.send(event).unwrap(),
            )
            .unwrap();
        let Event::EarPrepared(55, Ok(matched)) = rx.try_recv().unwrap() else {
            panic!("no matched comparison")
        };
        assert!((matched.master.gain_db - base.project.master.gain_db).abs() < 0.05);
        assert!(pending_audio.try_recv().is_err());
        assert_eq!(base.text, text);
        assert!(!worker.previewed);

        // A later rejection belongs only to this ear. An unrelated edit
        // barrier must never receive this failure or roll back the document.
        worker.current = None;
        worker
            .run(
                Command::EarBarrier(56, Box::new(Command::Preview(base.clone(), matched))),
                &|event| events.send(event).unwrap(),
            )
            .unwrap();
        assert!(matches!(rx.try_recv(), Ok(Event::EarInstalled(56, Err(_)))));
        assert!(pending_audio.try_recv().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn save_as_preserves_valid_moments_and_their_unlisted_audio() {
        let root =
            nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-save-as")
                .unwrap();
        let source = root.join("source");
        fs::create_dir_all(source.join("sounds")).unwrap();
        let text = Project::default().to_text().unwrap();
        nada_core::new_project_from_text(&source, &text).unwrap();
        let mut moment = Project::default();
        moment.sounds.insert(
            "old".into(),
            Sound {
                file: "sounds/old.wav".into(),
                ..Default::default()
            },
        );
        let wave = source.join("sounds/old.wav");
        write_wave(
            BufWriter::new(fs::File::create(wave).unwrap()),
            48_000,
            2,
            [[0.1; 2]; 32].into_iter(),
        )
        .unwrap();
        let mut bank = MomentBank::default();
        let entry = bank
            .capture(MomentSlot::A, &moment, Some(&source), None)
            .unwrap();
        fs::write(source.join(".nada/moments/moment_b.toml"), "invalid moment").unwrap();
        let doc = Document::new(
            source.clone(),
            text.clone(),
            &Session::for_studio(&source, &text).unwrap(),
        );
        let target = root.join("copy");
        copy_project(&doc, &target).unwrap();
        let mut copied = MomentBank::load(&target);
        assert_eq!(copied.get(MomentSlot::A), Some(&entry));
        assert!(!target.join(".nada/moments/moment_b.toml").exists());
        assert_eq!(copied.recall(MomentSlot::A).unwrap(), moment);
        assert!(Assets::load(&moment, &target).is_ok());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn fresh_studio_folders_skip_a_dangling_link() {
        let root = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-showcase-path",
        )
        .unwrap();
        std::os::unix::fs::symlink(root.join("missing"), root.join("Adem-reis")).unwrap();
        let path = unique_studio_folder(&root, "Adem-reis").unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(path, root.join("Adem-reis-2"));
    }

    #[test]
    fn a_clip_move_preserves_the_unchanged_project_text() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
        let text = read(&dir).unwrap();
        let session = Session::from_text(&dir, &text).unwrap();
        let doc = Document::new(dir, text.clone(), &session);
        let mut project = doc.project.clone();
        crate::model::set_start(&mut project.tracks.get_mut("breath").unwrap().clips[0], 13.);
        let edited = edited_text(&doc, &project).unwrap();
        let expected = text.replace(
            "start_beats = 12\nlength_beats = 4",
            "start_beats = 13.0\nlength_beats = 4",
        );
        assert_eq!(edited, expected);
    }

    #[test]
    fn chimera_seed_project_parses_and_builds_an_engine() {
        let project = chimera_seed_project();
        let text = project.to_text().expect("serialize chimera seed");
        let parsed = Project::parse(&text).expect("parse chimera seed");
        assert_eq!(
            parsed.tracks["chimera"].instrument.as_ref().unwrap().kind,
            "chimera"
        );
        assert_eq!(parsed.tracks["chimera"].fx.len(), 2);
        assert!(
            parsed.alive > 0.0 && parsed.alive <= 1.0,
            "the summoned phrase breathes on every repeat (alive = {})",
            parsed.alive
        );
        assert!(parsed.returns.contains_key("room"));
        assert!(parsed.sections.is_empty());
        let session = Session::from_text(Path::new("."), &text).expect("session from seed");
        let _engine = session.engine(None).expect("engine from seed");
    }
}
