use crate::{audio::AudioCommand, model::clip_range};
use eframe::egui::Context;
use nada_core::project::{Clip, Note, Sound, parse_notes};
use nada_core::{Assets, Engine, Frame, PROJECT_FILE, Project, SAMPLE_RATE, Session};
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
    by_start: Vec<(usize, f64)>,
    pub low: u8,
    pub high: u8,
}

impl Notes {
    fn new(notes: Vec<Note>) -> Self {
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
        let project = session.project.clone();
        let notes = project
            .tracks
            .iter()
            .map(|(name, track)| {
                let clips = track
                    .clips
                    .iter()
                    .map(|clip| match clip {
                        Clip::Notes(notes) => {
                            Notes::new(parse_notes(&notes.notes).unwrap_or_default())
                        }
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
            assets: session.assets().clone(),
            notes,
            clip_layers,
            clip_layer_count,
            end,
        }
    }
}

pub enum Command {
    Open(PathBuf),
    New(PathBuf),
    Example,
    SaveAs(PathBuf),
    Export(PathBuf),
    Edit(Arc<Document>, Box<Project>),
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
    Loaded(Arc<Document>, bool),
    Status(String),
    Failed(String),
    Sketch(String),
    Preferences(crate::panels::Preferences),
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
        emit(Event::Loaded(document, reset));
        Ok(())
    }

    fn open(&mut self, path: PathBuf, emit: &impl Fn(Event)) -> Result<(), String> {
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
        self.publish(dir, text, true, emit)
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
        self.publish(dir, text.clone(), false, emit)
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
            Command::Open(path) => self.open(path, emit),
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
                self.open(path, emit)
            }
            Command::Example => self.open(example()?, emit),
            Command::SaveAs(path) => {
                let (doc, _) = self.current.as_ref().ok_or("Open a project first.")?;
                copy_project(doc, &path)?;
                self.open(path, emit)
            }
            Command::Export(path) => {
                let (doc, session) = self.current.as_ref().ok_or("Open a project first.")?;
                if let Some(error) = doc
                    .project
                    .sounds
                    .keys()
                    .find_map(|name| doc.assets.media_error(name))
                {
                    return Err(format!(
                        "Restore the missing audio before exporting. {error}"
                    ));
                }
                export(session.engine(None)?, &path)?;
                emit(Event::Status(format!(
                    "Exported {} · {}",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    doc.dir.display()
                )));
                Ok(())
            }
            Command::Edit(base, project) => self.edit(&base, &project, emit),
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

fn export(mut engine: Engine, path: &Path) -> Result<(), String> {
    let end = engine.duration();
    if end > (u32::MAX as u64 - 128) / 8 {
        return Err("The mix exceeds the WAV size limit.".into());
    }
    let file = fs::File::create_new(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut block = [[0.; 2]; 512];
    let mut i = block.len();
    let mut n = block.len();
    let iter = std::iter::from_fn(|| {
        if i == n {
            n = (end - engine.position()).min(block.len() as u64) as usize;
            if n == 0 {
                return None;
            }
            engine.render(&mut block[..n]);
            i = 0;
        }
        let frame = block[i];
        i += 1;
        Some(frame)
    });
    let result = write_wave(file, SAMPLE_RATE, 2, iter);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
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
}
