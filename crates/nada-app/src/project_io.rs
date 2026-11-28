use crate::{audio::AudioCommand, model::clip_range};
use eframe::egui::Context;
use nada_core::project::{Clip, Note, Sound};
use nada_core::{Assets, Frame, PROJECT_FILE, Project, Session};
use std::{
    collections::BTreeMap,
    fs,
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
    by_start: Vec<(usize, f64)>,
    pub low: u8,
    pub high: u8,
}

impl Notes {
    fn new((notes, cents): (Vec<Note>, Vec<f32>)) -> Self {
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
            by_start,
            low,
            high,
        }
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
    fn new(dir: PathBuf, text: String, session: &Session) -> Self {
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
    Chimera,
    Paint,
    Void,
}

pub enum Command {
    Open(PathBuf),
    New(PathBuf),
    Example,
    SeedChimera,
    NewPaint,
    NewVoid,
    SaveAs(PathBuf),
    Edit(Arc<Document>, Box<Project>),
    /// Hear a project text that is not on disk, such as the assistant's draft.
    PreviewText(String),
    /// Move a staged take into sounds/ and add it to the project as one step.
    Keep(Staged),
    /// Copy WAV files into the project, optionally as clips on a track from a beat.
    Import(Vec<PathBuf>, Option<(String, f64)>),
    Preview(Arc<Document>, Box<Project>),
    Restore,
    RestartAudio,
    Undo(bool),
    Refresh,
    Record(Capture),
    SavePreferences(crate::panels::Preferences),
}

pub struct Capture {
    pub base: Arc<Document>,
    pub track: Option<String>,
    pub beat: f64,
    pub rate: u32,
    pub channels: u16,
    pub frames: Vec<Frame>,
}

pub enum Event {
    Loaded(Arc<Document>, bool, LaunchMode),
    Status(String),
    Failed(String),
    Sketch(String),
    Preferences(crate::panels::Preferences),
    /// A staged take is now this project sound.
    Kept(PathBuf, String),
}

/// A generated take waiting in `.nada/staging`, with what the project should remember of it.
#[derive(Clone)]
pub struct Staged {
    pub path: PathBuf,
    pub name: String,
    pub sound: Sound,
    pub frames: Arc<[Frame]>,
}

pub fn spawn(ctx: Context, audio: Sender<AudioCommand>) -> (Sender<Command>, Receiver<Event>) {
    let (send, recv) = mpsc::channel();
    let (events, replies) = mpsc::channel();
    thread::spawn(move || {
        let emit = |event| {
            let _ = events.send(event);
            ctx.request_repaint();
        };
        emit(Event::Preferences(crate::panels::Preferences::load()));
        let mut worker = Worker {
            audio,
            current: None,
            previewed: false,
            rejected: None,
        };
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
    (send, replies)
}

struct Worker {
    audio: Sender<AudioCommand>,
    current: Option<(Arc<Document>, Session)>,
    previewed: bool,
    rejected: Option<String>,
}

impl Worker {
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

    fn restore(&mut self) -> Result<(), String> {
        if self.previewed
            && let Some((_, session)) = &self.current
        {
            self.previewed = false;
            self.audio
                .send(AudioCommand::Engine(Box::new(session.engine(None)?), false))
                .map_err(|e| e.to_string())?;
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
            .ok_or_else(|| "The project changed during this edit. Try again.".into())
    }

    fn run(&mut self, command: Command, emit: &impl Fn(Event)) -> Result<(), String> {
        match command {
            Command::Open(path) => self.open(path, LaunchMode::Normal, emit),
            Command::New(path) => {
                let mut project = Project::default();
                crate::model::add_track(
                    &mut project,
                    "Keys",
                    Some(nada_core::project::Device {
                        kind: "synth".into(),
                        ..Default::default()
                    }),
                );
                nada_core::new_project_from_text(&path, &project.to_text()?)?;
                self.open(path, LaunchMode::Normal, emit)
            }
            Command::Example => self.open(example()?, LaunchMode::Normal, emit),
            Command::SeedChimera => {
                let path = unique_studio_folder("Chimera")?;
                let project = chimera_seed_project();
                nada_core::new_project_from_text(&path, &project.to_text()?)?;
                self.open(path, LaunchMode::Chimera, emit)
            }
            Command::NewPaint => {
                let path = unique_studio_folder("Painted")?;
                let mut project = Project::default();
                crate::model::add_track(&mut project, "paint", None);
                nada_core::new_project_from_text(&path, &project.to_text()?)?;
                self.open(path, LaunchMode::Paint, emit)
            }
            Command::NewVoid => {
                let path = unique_studio_folder("Void")?;
                let project = Project::default();
                nada_core::new_project_from_text(&path, &project.to_text()?)?;
                self.open(path, LaunchMode::Void, emit)
            }
            Command::SaveAs(path) => {
                let (doc, _) = self.current.as_ref().ok_or("Open a project first.")?;
                copy_project(doc, &path)?;
                self.open(path, LaunchMode::Normal, emit)
            }
            Command::Edit(base, project) => self.edit(&base, &project, emit),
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
            Command::Keep(take) => self.keep(take, emit),
            Command::Import(files, place) => self.import(files, place, emit),
            Command::Preview(base, project) => {
                if let Ok(session) = self.active(&base)
                    && let Ok(engine) = session.preview(&project)
                {
                    self.audio
                        .send(AudioCommand::Engine(Box::new(engine), false))
                        .map_err(|e| e.to_string())?;
                    self.previewed = true;
                }
                Ok(())
            }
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
                self.reload(emit)
            }
            Command::Refresh => self.reload(emit),
            Command::Record(capture) => self.record(capture, emit),
            Command::SavePreferences(prefs) => prefs.save(),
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
    ) -> Result<(), String> {
        let current = self.fresh(emit)?;
        let mut project = current.project.clone();
        let mut copied = Vec::new();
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
        result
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
            return Err("There was no input to save.".into());
        }
        // A generation or edit may have completed during a take. Add to the current file.
        self.reload(emit)?;
        let (current, _) = self
            .current
            .as_ref()
            .filter(|(doc, _)| doc.dir == base.dir)
            .ok_or("The recording belongs to the previously open project.")?;
        let current = current.clone();
        let mut project = current.project.clone();
        let folder = base.dir.join("sounds");
        fs::create_dir_all(&folder).map_err(io_error)?;
        if !folder
            .canonicalize()
            .map_err(io_error)?
            .starts_with(&base.dir)
        {
            return Err("The sounds directory must be inside the project.".into());
        }
        let (name, file) = (1..)
            .find_map(|i| {
                let name = format!("take-{i:02}");
                let path = folder.join(format!("{name}.wav"));
                if project.sounds.contains_key(&name) {
                    return None;
                }
                match fs::File::create_new(&path) {
                    Ok(file) => Some(Ok((name, file))),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(e) => Some(Err(io_error(e))),
                }
            })
            .expect("take number")?;
        let seconds = frames.len() as f64 / f64::from(rate);
        let path = format!("sounds/{name}.wav");
        let mut published = false;
        let result = (|| {
            write_wave(file, rate, channels, frames.into_iter())?;
            project.sounds.insert(
                name.clone(),
                Sound {
                    file: path.clone(),
                    ..Sound::default()
                },
            );
            if let Some(track) = &track {
                let length = seconds * project.tempo_bpm / 60.;
                project
                    .tracks
                    .get_mut(track)
                    .ok_or("The recording track was removed.")?
                    .clips
                    .push(Clip::Audio(nada_core::project::AudioClip {
                        start_beats: beat,
                        length_beats: length,
                        sound: name.clone(),
                        ..Default::default()
                    }));
            }
            let text = edited_text(&current, &project)?;
            nada_core::commit_if_current(&current.dir, &current.text, &text)?;
            published = true;
            self.reload(emit)
        })();
        if result.is_err() && !published {
            let _ = fs::remove_file(base.dir.join(path));
        }
        if result.is_ok() && track.is_none() {
            emit(Event::Sketch(name));
        }
        result
    }
}

fn read(dir: &Path) -> Result<String, String> {
    let path = dir.join(PROJECT_FILE);
    fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

fn edited_text(base: &Document, project: &Project) -> Result<String, String> {
    let mut text: DocumentMut = base
        .text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let before: DocumentMut = base
        .project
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
    fresh_folder(path)?;
    for sound in doc.project.sounds.values() {
        let dest = path.join(&sound.file);
        fs::create_dir_all(dest.parent().ok_or("Missing sound directory")?).map_err(io_error)?;
        fs::copy(doc.dir.join(&sound.file), dest).map_err(io_error)?;
    }
    nada_core::new_project_from_text(path, &doc.text)
}

fn fresh_folder(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(io_error)?;
    if fs::read_dir(path).map_err(io_error)?.next().is_some() {
        return Err(format!(
            "{} is not empty. Choose a new folder.",
            path.display()
        ));
    }
    Ok(())
}

fn unique_studio_folder(base: &str) -> Result<PathBuf, String> {
    let root = crate::panels::Preferences::folder();
    fs::create_dir_all(&root).map_err(io_error)?;
    let name = crate::model::unique(base, |n| root.join(n).exists());
    Ok(root.join(name))
}

/// A living alien starter universe in Free time: Chimera with Lissajous orbit, Memory, Gravity,
/// a shimmer Reverb return, and spacious haunting notes so pressing Space sounds otherworldly.
/// The phrase loops four times and `alive` lets each repeat breathe a little differently.
pub fn chimera_seed_project() -> Project {
    use nada_core::project::{Bus, Device, NoteClip, Setting, Track};

    let num = |v: f64| Setting::Number(v);
    let choice = |v: &str| Setting::Choice(v.into());

    let chimera = Device {
        kind: "chimera".into(),
        params: BTreeMap::from([
            ("morph_x".into(), num(0.42)),
            ("morph_y".into(), num(0.36)),
            ("orbit_shape".into(), choice("lissajous")),
            ("orbit_depth".into(), num(0.42)),
            ("orbit_rate_hz".into(), num(0.14)),
            ("body_warp".into(), num(0.08)),
            ("breath".into(), num(0.42)),
            ("stereo_spread".into(), num(0.72)),
            ("attack_ms".into(), num(180.)),
            ("release_ms".into(), num(1400.)),
        ]),
        ..Device::default()
    };
    let memory = Device {
        name: Some("memory".into()),
        kind: "memory".into(),
        params: BTreeMap::from([
            ("forgetting".into(), num(0.52)),
            ("vividness".into(), num(0.72)),
            ("drift_cents".into(), num(16.)),
            ("span_ms".into(), num(820.)),
            ("mix".into(), num(0.42)),
        ]),
        ..Device::default()
    };
    let gravity = Device {
        name: Some("gravity".into()),
        kind: "gravity".into(),
        params: BTreeMap::from([
            ("mass".into(), num(0.55)),
            ("orbit".into(), num(0.52)),
            ("doppler".into(), num(0.44)),
            ("damping".into(), num(0.30)),
            ("mix".into(), num(0.48)),
        ]),
        ..Device::default()
    };
    let reverb = Device {
        name: Some("reverb".into()),
        kind: "reverb".into(),
        params: BTreeMap::from([
            ("size".into(), num(0.88)),
            ("decay_s".into(), num(6.2)),
            ("damping".into(), num(0.38)),
            ("shimmer".into(), num(0.34)),
            ("mix".into(), num(1.0)),
        ]),
        ..Device::default()
    };
    let limiter = Device {
        name: Some("limiter".into()),
        kind: "limiter".into(),
        params: BTreeMap::from([
            ("ceiling_db".into(), num(-1.0)),
            ("release_ms".into(), num(120.)),
        ]),
        ..Device::default()
    };

    let mut project = Project {
        tempo_bpm: 72.,
        key: "D Dorian".into(),
        alive: 0.35,
        order: vec!["chimera".into()],
        return_order: vec!["room".into()],
        ..Project::default()
    };
    project.tracks.insert(
        "chimera".into(),
        Track {
            gain_db: -4.,
            instrument: Some(chimera),
            fx: vec![memory, gravity],
            sends: BTreeMap::from([("room".into(), -7.)]),
            clips: vec![Clip::Notes(NoteClip {
                start_beats: 0.,
                length_beats: 64.,
                loop_beats: Some(16.),
                notes: "\
0    D3  5.5  0.62
0.5  A3  5.0  0.54
2    F4  4.5  0.58
4.5  C5  4.0  0.46
6.5  E4  4.5  0.52
8    C3  6.0  0.60
8.5  G3  5.5  0.50
10   A4  4.5  0.54
12.5 D4  3.2  0.48
"
                .into(),
            })],
            ..Track::default()
        },
    );
    project.returns.insert(
        "room".into(),
        Bus {
            gain_db: -2.,
            fx: vec![reverb],
            ..Bus::default()
        },
    );
    project.master.fx.push(limiter);
    project
}

fn example() -> Result<PathBuf, String> {
    let path = std::env::var_os("NADA_EXAMPLE_PROJECT")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::panels::Preferences::folder().join("First Light"));
    if path.join(PROJECT_FILE).is_file() {
        return Ok(path);
    }
    fresh_folder(&path)?;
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
    let original = include_str!("../../../examples/first/project.toml");
    // Add section markers to the bundled first-run copy.
    let text = format!(
        "{original}\n[sections.opening]\nstart_beats = 0\nlength_beats = 8\n\n[sections.refrain]\nstart_beats = 8\nlength_beats = 8\n"
    );
    nada_core::new_project_from_text(&path, &text)?;
    Ok(path)
}

fn write_wave(
    file: fs::File,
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
    let mut wav =
        hound::WavWriter::new(std::io::BufWriter::new(file), spec).map_err(|e| e.to_string())?;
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
        assert_eq!(
            parsed.alive, 0.35,
            "the summoned phrase breathes on every repeat"
        );
        assert!(parsed.returns.contains_key("room"));
        assert!(parsed.sections.is_empty());
        let session = Session::from_text(Path::new("."), &text).expect("session from seed");
        let _engine = session.engine(None).expect("engine from seed");
    }
}
