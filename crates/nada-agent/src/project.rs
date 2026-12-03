use crate::{Result, diff::ProjectDiff};
use nada_core::{
    GuidePlan, PROJECT_FILE, Project, Session, commit_if_current,
    devices::neural_amp::{RigEntry, find_rig},
    library::PreparedImport,
    measure::Measurements,
    songkits::{SongKitId, blend_essences, drape_songkit_essence},
};
use nada_gen::{
    AnalysisHints, GeneratedSound, GenerationOptions, GenerationRequest, Provider, Shape,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    num::NonZeroU8,
    path::{Path, PathBuf},
};
use toml_edit::{Array, DocumentMut, Item, Table, value};

pub(crate) enum SoundSourceSelection {
    Musician,
    Agent,
}

pub(crate) struct Draft<'a> {
    pub dir: &'a Path,
    pub text: String,
    original: String,
    refining_from: Option<&'a str>,
    session: Option<Session>,
    imported_recordings: BTreeSet<PathBuf>,
    pub generated: Vec<PathBuf>,
    pub wrote_full_project: bool,
}

/// Prepare a whole-piece Soul drape while preserving the original TOML spelling where possible.
pub fn drape_songkit_text(text: &str, id: SongKitId, strength: f64) -> Result<String> {
    let before = Project::parse(text)?;
    let plan = blend_essences(&[(id, 1.0)])?;
    let after = drape_songkit_essence(&before, &plan, strength, &BTreeMap::new())?;
    if after == before {
        return Ok(text.to_owned());
    }
    crate::diff::merge_sequential(&before.to_text()?, &after.to_text()?, text)
        .ok_or("Could not place the Soul drape in the draft.".into())
}

impl<'a> Draft<'a> {
    pub fn open(dir: &'a Path) -> Result<Self> {
        let path = dir.join(PROJECT_FILE);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            dir,
            original: text.clone(),
            refining_from: None,
            text,
            session: None,
            imported_recordings: BTreeSet::new(),
            generated: Vec::new(),
            wrote_full_project: false,
        })
    }

    pub fn refine(change: &'a PendingChange) -> Result<Self> {
        let session = Session::from_text(&change.dir, &change.proposed_text)?;
        Ok(Self {
            dir: &change.dir,
            original: change.original_text.clone(),
            refining_from: Some(&change.proposed_text),
            text: change.proposed_text.clone(),
            session: Some(session),
            imported_recordings: BTreeSet::new(),
            generated: Vec::new(),
            wrote_full_project: change.wrote_full_project,
        })
    }

    pub fn turn_changed(&self) -> bool {
        self.text != self.refining_from.unwrap_or(&self.original)
    }

    pub fn refining(&self) -> bool {
        self.refining_from.is_some()
    }

    fn set_text(&mut self, text: String) -> Result<()> {
        let text = self.preserve_microphone_metadata(text)?;
        self.session = Some(match &self.session {
            Some(session) => session.refresh(&text)?,
            None => Session::from_text(self.dir, &text)?,
        });
        self.text = text;
        Ok(())
    }

    pub fn replace(&mut self, text: String) -> Result<()> {
        self.set_text(text)?;
        self.wrote_full_project = true;
        Ok(())
    }

    pub fn drape_songkit(&mut self, id: SongKitId, strength: f64) -> Result<()> {
        self.set_text(drape_songkit_text(&self.text, id, strength)?)
    }

    pub fn import_library(&mut self, before: &Project, import: &PreparedImport) -> Result<()> {
        let before = before.to_text()?;
        let after = import.project.to_text()?;
        let text = crate::diff::merge_sequential(&before, &after, &self.text)
            .ok_or("Could not place the Library import in the draft.")?;
        let files = import
            .materialize_into(self.dir)
            .map_err(|error| error.to_string())?;
        if let Err(error) = self.set_text(text) {
            for file in files {
                let _ = fs::remove_file(file);
            }
            return Err(error);
        }
        self.imported_recordings.extend(
            import
                .project
                .sounds
                .values()
                .filter(|sound| sound.is_microphone_recording())
                .filter_map(|sound| self.dir.join(&sound.file).canonicalize().ok()),
        );
        self.generated.extend(files);
        Ok(())
    }

    pub fn set_plan(&mut self, plan: &GuidePlan) -> Result<()> {
        let project = Project::parse(&self.text)?;
        let replace_plan = project.plan.as_ref() != Some(plan);
        let key = plan.key.as_ref().filter(|key| **key != project.key);
        let tempo = plan.tempo_bpm.filter(|bpm| *bpm != project.tempo_bpm);
        if !replace_plan && key.is_none() && tempo.is_none() {
            return Ok(());
        }
        let mut document = self
            .text
            .parse::<DocumentMut>()
            .map_err(|error| error.to_string())?;
        if replace_plan {
            let encoded = plan
                .to_text()?
                .parse::<DocumentMut>()
                .map_err(|error| error.to_string())?;
            document["plan"] = crate::diff::fresh_item(&Item::Table(encoded.into_table()));
        }
        if let Some(key) = key {
            document["key"] = value(key.as_str());
        }
        if let Some(tempo) = tempo {
            document["tempo_bpm"] = value(tempo);
        }
        self.set_text(document.to_string())
    }

    pub fn edit(&mut self, replacements: Vec<Replacement>) -> Result<()> {
        if replacements.is_empty() {
            return Err("Supply at least one replacement.".into());
        }
        let mut text = self.text.clone();
        for (i, replacement) in replacements.into_iter().enumerate() {
            let match_start = replacement.old.chars().next().and_then(|first| {
                let start = text.find(&replacement.old)?;
                (!text[start + first.len_utf8()..].contains(&replacement.old)).then_some(start)
            });
            let Some(start) = match_start else {
                return Err(format!(
                    "Replacement {} needs nonempty old text that occurs exactly once.",
                    i + 1
                ));
            };
            text.replace_range(start..start + replacement.old.len(), &replacement.new);
        }
        self.set_text(text)
    }

    pub fn commit(&self) -> Result<bool> {
        if self.text == self.original {
            // A read-only answer can depend on the original, too.
            if fs::read_to_string(self.dir.join(PROJECT_FILE))
                .ok()
                .as_deref()
                != Some(&self.original)
            {
                return Err(
                    "project.toml changed while the assistant was working; reload and retry".into(),
                );
            }
            return Ok(false);
        }
        commit_if_current(self.dir, &self.original, &self.text)?;
        Ok(true)
    }

    pub fn pending(&self) -> PendingChange {
        PendingChange {
            dir: self.dir.to_path_buf(),
            original_text: self.original.clone(),
            proposed_text: self.text.clone(),
            generated_files: self.generated.clone(),
            diff: ProjectDiff::between(&self.original, &self.text),
            wrote_full_project: self.wrote_full_project,
        }
    }

    /// Only media acquired by this turn belong to it. A refinement borrows
    /// the previous proposal's media until the musician keeps or discards it.
    pub fn discard_preview_files(&self) {
        if !self.generated.is_empty() {
            self.pending().discard();
        }
    }

    pub fn failure(&self, error: String) -> String {
        if self.generated.is_empty() {
            error
        } else {
            format!(
                "{error}\nDraft media remain in the project: {}.",
                self.generated
                    .iter()
                    .filter_map(|path| path.file_name())
                    .map(|name| name.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }

    fn session(&mut self) -> Result<&Session> {
        if self.session.is_none() {
            self.session = Some(Session::from_text(self.dir, &self.text)?);
        }
        Ok(self.session.as_ref().unwrap())
    }

    pub fn measure(&mut self, input: Measure) -> Result<String> {
        if [input.start, input.end]
            .into_iter()
            .flatten()
            .any(|beat| !beat.is_finite() || beat < 0.0)
        {
            return Err("Measure needs finite beat positions at or above zero.".into());
        }
        let mut rows = Vec::new();
        let mut range = (0, 0);
        for track in
            std::iter::once(input.track.as_deref()).chain(input.compare_track.as_deref().map(Some))
        {
            let mut engine = self.session()?.engine(track)?;
            let start = input.start.map_or(0, |beat| engine.frames_at(beat));
            let end = input
                .end
                .map_or(engine.duration(), |beat| engine.frames_at(beat));
            if end < start || end >= 1 << 53 {
                return Err(
                    "The end of the measurement must follow the start and fit on the timeline."
                        .into(),
                );
            }
            range = (start, end);
            rows.push((
                track.unwrap_or("mix"),
                Measurements::analyze_range(&mut engine, start, end),
            ));
        }
        let (start, end) = range;
        let names = rows
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join(" vs ");
        let mut report = format!(
            "{names} (frames {start} to {end}, end excluded)\n\
             track\tpeak_dBFS\ttrue_peak_dBTP\tloudness_LUFS\tcrest_dB\twidth_pct\t0-120Hz\t120-500Hz\t500-2000Hz\t2000-24000Hz"
        );
        for (name, m) in &rows {
            let [sub, low, mid, high] = m.band_power_dbfs;
            report += &format!(
                "\n{name}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.1}\t{sub:.2}\t{low:.2}\t{mid:.2}\t{high:.2}",
                m.peak_dbfs, m.true_peak_db, m.loudness_lufs, m.crest_db, m.width_percent,
            );
        }
        if let [(_, a), (_, b)] = &rows[..] {
            let gap = |i: usize| a.band_power_dbfs[i] - b.band_power_dbfs[i];
            report += &format!(
                "\nband gap dB (first minus second; near zero where both are loud means masking)\t\t\t\t\t\t{:.2}\t{:.2}\t{:.2}\t{:.2}",
                gap(0),
                gap(1),
                gap(2),
                gap(3),
            );
        }
        Ok(report)
    }

    /// The Agent may edit and meter a voice locally. A cloud transform of the
    /// take must originate from the musician's own source selection.
    pub fn check_agent_sound_sources(&self, sources: &[(String, PathBuf)]) -> Result<()> {
        if sources.is_empty() {
            return Ok(());
        }
        let draft = Project::parse(&self.text)?;
        let original = Project::parse(&self.original)?;
        const KEEP_LOCAL: &str =
            "Je stemopname blijft lokaal. Maak de PROEF met effecten op het spoor.";
        let mut raw_files = self
            .recording_files(&original, &draft)
            .map_err(|error| format!("{KEEP_LOCAL} {error}"))?;
        let saved_text = fs::read_to_string(self.dir.join(PROJECT_FILE)).map_err(|_| KEEP_LOCAL)?;
        let saved = Project::parse(&saved_text).map_err(|_| KEEP_LOCAL)?;
        self.add_recording_files(&saved, &mut raw_files);
        let shared_files = self.shared_recording_files(&saved);
        for (name, requested_file) in sources {
            let sound = draft.sounds.get(name).ok_or(KEEP_LOCAL)?;
            // A relinked sample must be selected again. Check the file the provider will read.
            let file = self
                .dir
                .join(&sound.file)
                .canonicalize()
                .map_err(|_| KEEP_LOCAL)?;
            if &file != requested_file
                || (raw_files.contains(requested_file)
                    && !(sound.share_microphone && shared_files.contains(requested_file)))
            {
                return Err(KEEP_LOCAL.into());
            }
        }
        Ok(())
    }

    pub fn project_for_library(&self) -> Result<Project> {
        let mut project = Project::parse(&self.text)?;
        let recordings = self.recording_files(&Project::parse(&self.original)?, &project)?;
        for sound in project.sounds.values_mut() {
            if !sound.is_microphone_recording()
                && self
                    .dir
                    .join(&sound.file)
                    .canonicalize()
                    .is_ok_and(|path| recordings.contains(&path))
            {
                sound.mark_microphone_recording();
            }
        }
        Ok(project)
    }

    fn shared_recording_files(&self, original: &Project) -> BTreeSet<PathBuf> {
        original
            .sounds
            .values()
            .filter(|sound| sound.share_microphone)
            .filter_map(|sound| self.dir.join(&sound.file).canonicalize().ok())
            .collect()
    }

    fn preserve_microphone_metadata(&self, text: String) -> Result<String> {
        let Ok(next) = Project::parse(&text) else {
            return Ok(text);
        };
        if next.sounds.is_empty() {
            return Ok(text);
        }
        let original = Project::parse(&self.original)?;
        let previous = Project::parse(&self.text)?;
        let mut recordings = self.recording_files(&original, &previous)?;
        self.add_recording_files(&next, &mut recordings);
        let shared = self.shared_recording_files(&original);
        let mut document = None;
        for (name, sound) in &next.sounds {
            let path = self.dir.join(&sound.file).canonicalize().ok();
            let mark = !sound.is_microphone_recording()
                && path.as_ref().is_some_and(|path| recordings.contains(path));
            let revoke_share =
                sound.share_microphone && path.as_ref().is_none_or(|path| !shared.contains(path));
            if !mark && !revoke_share {
                continue;
            }
            if document.is_none() {
                document = Some(text.parse::<DocumentMut>().map_err(|e| e.to_string())?);
            }
            let entry = document.as_mut().unwrap()["sounds"][name]
                .as_table_like_mut()
                .ok_or("Could not preserve the sound's microphone provenance.")?;
            if mark {
                let mut sound = sound.clone();
                sound.mark_microphone_recording();
                entry.insert("provider", value(sound.provider.unwrap()));
                entry.insert("model", value(sound.model.unwrap()));
            }
            if revoke_share {
                entry.remove("share_microphone");
            }
        }
        Ok(document.map_or(text, |document| document.to_string()))
    }

    fn recording_files(&self, original: &Project, draft: &Project) -> Result<BTreeSet<PathBuf>> {
        let proposal = self.refining_from.map(Project::parse).transpose()?;
        let mut raw_files = self.imported_recordings.clone();
        for project in [original, draft].into_iter().chain(proposal.iter()) {
            self.add_recording_files(project, &mut raw_files);
        }
        let history = nada_core::ProjectHistory::read(self.dir)?;
        for project in history.reachable_projects() {
            self.add_recording_files(&project?, &mut raw_files);
        }
        Ok(raw_files)
    }

    fn add_recording_files(&self, project: &Project, raw_files: &mut BTreeSet<PathBuf>) {
        let legacy_voice = project
            .journey_key
            .is_some_and(|k| k.bead == nada_core::journey::JourneyId::Stem);
        let legacy_takes = project
            .tracks
            .iter()
            .filter(|(name, _)| legacy_voice && name.starts_with("Stemopname"))
            .flat_map(|(_, track)| &track.clips)
            .filter_map(|clip| match clip {
                nada_core::project::Clip::Audio(a) => project.sounds.get(&a.sound),
                _ => None,
            });
        raw_files.extend(
            project
                .sounds
                .values()
                .filter(|sound| sound.is_microphone_source())
                .chain(legacy_takes)
                .filter_map(|sound| self.dir.join(&sound.file).canonicalize().ok()),
        );
    }

    pub fn make_sound(
        &mut self,
        input: SoundRequest,
        options: SoundOptions,
        selection: SoundSourceSelection,
        generate: impl FnOnce(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
    ) -> Result<Vec<ProjectSound>> {
        let root = self
            .dir
            .canonicalize()
            .map_err(|e| format!("Could not open the project folder ({e})."))?;
        let project = &self.session()?.project;
        let mut agent_sources = Vec::new();
        let source = |name: &str| -> Result<PathBuf> {
            let sound = project
                .sounds
                .get(name)
                .ok_or_else(|| format!("No project sound named {name:?}."))?;
            let path = root
                .join(&sound.file)
                .canonicalize()
                .map_err(|e| format!("Could not open sound {name:?} ({e})."))?;
            if !path.starts_with(&root) {
                return Err(format!("Sound {name:?} resolves outside the project."));
            }
            if matches!(selection, SoundSourceSelection::Agent) {
                agent_sources.push((name.to_owned(), path.clone()));
            }
            Ok(path)
        };
        let shape = input.shape(source)?;
        let hints = AnalysisHints {
            bpm: Some(project.tempo_bpm),
            key: project.key.parse().ok(),
        };
        let fit_key = options.fit_key.unwrap_or(false);
        let target_scale = (fit_key && !project.key.trim().is_empty()).then(|| project.key.clone());
        let [numerator, denominator] = project.time_signature;
        let mut doc: DocumentMut = self
            .text
            .parse()
            .map_err(|_| "Could not edit the sound table.")?;
        let sounds = doc.entry("sounds").or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        });
        if let Some(inline) = sounds.as_inline_table() {
            let mut table = inline.clone().into_table();
            if let Some(comment) = inline.decor().suffix().and_then(|raw| raw.as_str())
                && comment.contains('#')
            {
                table.decor_mut().set_suffix(comment.to_owned());
            } else {
                table.set_implicit(true);
            }
            *sounds = Item::Table(table);
        }
        let sounds = sounds
            .as_table_mut()
            .ok_or("Could not edit the sound table.")?;
        let output = root.join("sounds");
        fs::create_dir_all(&output)
            .map_err(|e| format!("Could not create the sounds folder ({e})."))?;
        let output = output
            .canonicalize()
            .map_err(|e| format!("Could not open the sounds folder ({e})."))?;
        if !output.starts_with(&root) {
            return Err("The sounds folder resolves outside the project.".into());
        }
        let mut request = GenerationRequest::new(input.name, input.prompt, shape, output);
        request.provider = input.provider;
        request.options = GenerationOptions {
            seconds: input.seconds,
            seed: input.seed,
            loop_audio: input.loop_audio,
            strength: input.strength,
            blend_ratio: options.blend_ratio,
            density: options.density,
            brightness: options.brightness,
            pitch_shift_semitones: options.pitch_shift_semitones,
            ..GenerationOptions::default()
        };
        request.hints = hints;
        request.beats_per_bar = Some(f64::from(numerator) * 4.0 / f64::from(denominator));
        request.fit_key = fit_key;
        request.target_scale = target_scale;
        self.check_agent_sound_sources(&agent_sources)?;
        let generated = generate(&request).map_err(|e| e.to_string())?;
        self.generated
            .extend(generated.iter().map(|sound| sound.path.clone()));
        let mut results = Vec::new();
        for mut sound in generated {
            let file = sound
                .path
                .file_name()
                .and_then(|file| file.to_str())
                .ok_or("Generated sound has an invalid filename.")?;
            let stem = sound
                .path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .ok_or("Generated sound has an invalid name.")?;
            let ascii: String = stem
                .chars()
                .map(|c| if c.is_ascii() { c } else { '-' })
                .collect();
            let stem = ascii.trim_matches('-');
            let stem = if stem.is_empty() { "sound" } else { stem };
            let mut name = stem.to_owned();
            for suffix in 2.. {
                if !sounds.contains_key(&name) {
                    break;
                }
                name = format!("{stem}-{suffix}");
            }
            let mut entry = Table::new();
            entry.insert("file", value(format!("sounds/{file}")));
            sound.provenance.source_sounds = input.sources.iter().map(PathBuf::from).collect();
            let provenance = &sound.provenance;
            for (field, text) in [
                ("prompt", provenance.prompt.as_str()),
                (
                    "provider",
                    match provenance.provider {
                        Provider::Stability => "stability",
                        Provider::ElevenLabs => "elevenlabs",
                        Provider::Fal => "fal",
                        Provider::Lyria => "lyria",
                        Provider::Auto => "auto",
                    },
                ),
                ("model", provenance.effective_model()),
                ("date", &provenance.generated_at_utc),
            ] {
                entry.insert(field, value(text));
            }
            // The core Sound schema rejects these keys. Keep them with the table as TOML comments.
            let mut metadata = String::new();
            if let Some(seed) = provenance.seed {
                metadata.push_str(&format!("\n# seed = {seed}"));
            }
            if let Some(strength) = provenance.strength {
                metadata.push_str(&format!("\n# strength = {strength:?}"));
            }
            if !input.sources.is_empty() {
                let sources: Array = input.sources.iter().map(String::as_str).collect();
                metadata.push_str(&format!("\n# source_sounds = {sources}"));
            }
            if !metadata.is_empty() {
                entry.decor_mut().set_suffix(metadata);
            }
            if let Some(key) = sound.analysis.keys.first() {
                entry.insert("key", value(key.key.to_string()));
            }
            if let Some(root) = sound.analysis.root_note {
                entry.insert("root_note", value(i64::from(root.midi)));
            }
            // A measured tempo that was fitted is now the project tempo.
            let bpm = if sound.processing.source_bpm.is_some() {
                request.hints.bpm
            } else {
                sound.analysis.tempo.first().map(|candidate| candidate.bpm)
            };
            if let Some(bpm) = bpm {
                entry.insert("source_tempo_bpm", value(bpm));
            }
            sound.path = PathBuf::from(format!("sounds/{file}"));
            sounds.insert(&name, Item::Table(entry));
            results.push(ProjectSound { name, sound });
        }
        self.set_text(doc.to_string())?;
        Ok(results)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Replacement {
    old: String,
    new: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Measure {
    pub track: Option<String>,
    pub compare_track: Option<String>,
    pub start: Option<f64>,
    pub end: Option<f64>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundMode {
    Text,
    Transform,
    Blend,
    Sketch,
    Variations,
}

impl std::str::FromStr for SoundMode {
    type Err = &'static str;

    fn from_str(mode: &str) -> std::result::Result<Self, Self::Err> {
        match mode {
            "text" => Ok(Self::Text),
            "transform" => Ok(Self::Transform),
            "blend" => Ok(Self::Blend),
            "sketch" => Ok(Self::Sketch),
            "variations" => Ok(Self::Variations),
            _ => Err("Expected text, transform, blend, sketch or variations"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundRequest {
    pub mode: SoundMode,
    pub name: String,
    pub prompt: String,
    pub seconds: Option<f64>,
    #[serde(default, rename = "loop")]
    pub loop_audio: bool,
    #[serde(default)]
    pub sources: Vec<String>,
    pub strength: Option<f32>,
    pub count: Option<NonZeroU8>,
    #[serde(default)]
    pub provider: Provider,
    pub seed: Option<u32>,
}

/// Optional generation controls, separate so existing `SoundRequest` literals remain valid.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SoundOptions {
    pub fit_key: Option<bool>,
    pub blend_ratio: Option<f32>,
    pub density: Option<f32>,
    pub brightness: Option<f32>,
    pub pitch_shift_semitones: Option<f32>,
}

impl SoundRequest {
    fn shape(&self, mut source: impl FnMut(&str) -> Result<PathBuf>) -> Result<Shape> {
        let strength = self.strength.unwrap_or(0.5);
        if self.count.is_some() && !matches!(self.mode, SoundMode::Variations) {
            return Err("Count is for variations.".into());
        }
        if self.strength.is_some() && matches!(self.mode, SoundMode::Text) {
            return Err(
                "Strength is for transform, blend, sketch and variations with a source.".into(),
            );
        }
        let count = self.count.unwrap_or(NonZeroU8::MIN.saturating_add(2));
        match (self.mode, self.sources.as_slice()) {
            (SoundMode::Text, []) => Ok(Shape::Text),
            (SoundMode::Transform, [name]) => Ok(Shape::Transform { source: source(name)?, strength }),
            (SoundMode::Sketch, [name]) => Ok(Shape::Sketch { voice: source(name)? }),
            (SoundMode::Blend, [first, second]) => Ok(Shape::Blend { first: source(first)?, second: source(second)?, strength }),
            (SoundMode::Variations, []) => Ok(Shape::Variations { source: None, count }),
            (SoundMode::Variations, [name]) => Ok(Shape::Variations { source: Some(source(name)?), count }),
            _ => Err("Text needs no source, transform and sketch need one, blend needs two, and variations take zero or one.".into()),
        }
    }
}

#[derive(Serialize)]
pub struct ProjectSound {
    pub name: String,
    #[serde(flatten)]
    pub sound: GeneratedSound,
}

/// A finished assistant draft that has not touched the project yet, for A/B listening.
#[derive(Clone, Debug)]
pub struct PendingChange {
    pub dir: PathBuf,
    pub original_text: String,
    pub proposed_text: String,
    /// WAV and NAM files the draft owns in the project until kept or discarded.
    pub generated_files: Vec<PathBuf>,
    pub diff: ProjectDiff,
    /// True when `write_project` replaced the whole document rather than incrementally patching `original_text`.
    pub wrote_full_project: bool,
}

impl PendingChange {
    /// Keep the draft as one undoable revision. When project.toml changed meanwhile,
    /// the draft's changes are merged into it section by section; when both changed the
    /// same thing, this fails and leaves everything, including owned media, in place.
    pub fn commit(&self) -> Result<bool> {
        self.commit_with_base().map(|(changed, _, _)| changed)
    }

    /// Commit atomically and return `(changed, pre_commit_disk_text, post_commit_disk_text)`
    /// from the single validated disk read so callers never suffer a TOCTOU gap.
    pub fn commit_with_base(&self) -> Result<(bool, String, String)> {
        let current = self.current()?;
        if current == self.proposed_text {
            return Ok((false, current.clone(), current));
        }
        if current == self.original_text {
            commit_if_current(&self.dir, &self.original_text, &self.proposed_text)?;
            return Ok((true, current, self.proposed_text.clone()));
        }
        let merged = crate::diff::merge(&self.original_text, &self.proposed_text, &current)
            .ok_or("Je stuk en het voorstel zijn op dezelfde plek gewijzigd. Kies ‘Bewaar AI-versie’ om het voorstel te bewaren of gooi het weg.")?;
        if merged == current {
            return Ok((false, current.clone(), current));
        }
        commit_if_current(&self.dir, &current, &merged)?;
        Ok((true, current, merged))
    }

    /// Rebase this draft onto an exact `committed_text` (returned by [`Self::commit_with_base`]).
    /// `allow_sequential` is `true` only when no concurrent manual disk edit occurred since `original_text`;
    /// otherwise strict `merge` is tried so concurrent manual edits on the same field still raise a conflict on Keep.
    pub fn rebase_onto_text(&mut self, committed_text: &str, allow_sequential: bool) -> Result<()> {
        if committed_text == self.original_text {
            return Ok(());
        }
        if allow_sequential {
            let merged_raw = crate::diff::merge_sequential(
                &self.original_text,
                &self.proposed_text,
                committed_text,
            )
            .ok_or("project.toml changed in the same place as the assistant's new draft. Keep or discard the earlier change separately.")?;
            let merged =
                copy_referenced_old_sounds(Some(&self.dir), &self.original_text, &merged_raw)
                    .unwrap_or(merged_raw);
            nada_core::Project::parse(&merged)?;
            self.diff = crate::ProjectDiff::between(committed_text, &merged);
            self.original_text = committed_text.to_owned();
            self.proposed_text = merged;
            return Ok(());
        }
        if let Some(merged) =
            crate::diff::merge(&self.original_text, &self.proposed_text, committed_text)
            && nada_core::Project::parse(&merged).is_ok()
        {
            self.diff = crate::ProjectDiff::between(committed_text, &merged);
            self.original_text = committed_text.to_owned();
            self.proposed_text = merged;
        }
        Ok(())
    }

    /// Project this draft onto a clean blank document (`new_project` in the same turn):
    /// full `write_project` replacements stay verbatim, whereas incremental `edit_project` /
    /// `make_sound` patches apply only their delta from `original_text` (carrying along any
    /// `[sounds]` entries actively referenced by the kept delta) so old tracks never leak in.
    pub fn project_onto_blank(&self, blank_text: &str) -> Result<String> {
        let next = if self.wrote_full_project {
            self.proposed_text.clone()
        } else {
            let merged_raw =
                crate::diff::merge_sequential(&self.original_text, &self.proposed_text, blank_text)
                    .ok_or("Could not apply draft edits onto the new blank project.")?;
            let stripped = strip_unchanged_old_clips_on_blank(&self.original_text, &merged_raw)
                .unwrap_or(merged_raw);
            copy_referenced_old_sounds(None, &self.original_text, &stripped).unwrap_or(stripped)
        };
        nada_core::Project::parse(&next)?;
        Ok(next)
    }

    /// Rebase this draft onto a newly loaded document (`new_project`, `undo`, or `redo` in the same turn),
    /// copying referenced sounds and owned NAM rigs before unlinking unused draft files
    /// in the previous directory.
    pub fn rebase_onto_loaded_doc(&mut self, new_dir: &Path, new_text: &str) -> Result<()> {
        if new_dir != self.dir {
            let mut next_proposed = self.project_onto_blank(new_text)?;
            let parsed = nada_core::Project::parse(&next_proposed)?;
            let old_root = self.dir.canonicalize().ok();
            let new_root = new_dir
                .canonicalize()
                .map_err(|e| format!("{}: {e}", new_dir.display()))?;
            enum Media<'a> {
                Sound(&'a str),
                Rig(&'a str),
            }
            let mut media: Vec<_> = parsed
                .sounds
                .iter()
                .map(|(name, sound)| (Media::Sound(name.as_str()), sound.file.clone()))
                .collect();
            let rigs: std::collections::BTreeSet<_> = parsed
                .devices()
                .flat_map(|(_, device)| [&device.model_a, &device.model_b])
                .filter_map(Option::as_deref)
                .collect();
            for model in rigs {
                let Some(root) = &old_root else { continue };
                let Ok(RigEntry::File(source)) = find_rig(model, Some(root)) else {
                    continue;
                };
                let Ok(source) = source.canonicalize() else {
                    continue;
                };
                let Ok(relative) = source.strip_prefix(root) else {
                    continue;
                };
                if self
                    .generated_files
                    .iter()
                    .any(|file| file.canonicalize().ok().as_ref() == Some(&source))
                {
                    let relative = relative
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/");
                    media.push((Media::Rig(model), relative));
                }
            }

            // Copy into the new project first, refusing symlinks and disambiguating filenames.
            let mut moved = Vec::new();
            let mut created_in_new = Vec::new();
            let mut created_dirs = Vec::new();
            let mut renamed_sound_files = Vec::new();
            let mut renamed_rigs = BTreeMap::new();
            let copy_res = (|| -> Result<()> {
                for (reference, relative) in &media {
                    let src = self.dir.join(relative);
                    let canon_src = src
                        .canonicalize()
                        .map_err(|e| format!("{}: {e}", src.display()))?;
                    if let Some(root) = &old_root
                        && !canon_src.starts_with(root)
                    {
                        return Err(format!(
                            "Media {:?} resolves outside the original project.",
                            relative
                        ));
                    }

                    // Walk intermediate directories component-by-component, refusing symlinks BEFORE creating anything.
                    let rel_parts: Vec<&str> = relative.split('/').collect();
                    let mut cur_dir = new_dir.to_path_buf();
                    for comp in &rel_parts[..rel_parts.len().saturating_sub(1)] {
                        cur_dir.push(comp);
                        match fs::symlink_metadata(&cur_dir) {
                            Ok(meta) => {
                                if meta.file_type().is_symlink() {
                                    return Err(format!(
                                        "Refusing to follow destination directory symlink {:?}.",
                                        cur_dir.display()
                                    ));
                                }
                                let canon_d = cur_dir
                                    .canonicalize()
                                    .map_err(|e| format!("{}: {e}", cur_dir.display()))?;
                                if !canon_d.starts_with(&new_root) {
                                    return Err(format!(
                                        "Destination folder {:?} resolves outside the new project.",
                                        cur_dir.display()
                                    ));
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                fs::create_dir(&cur_dir)
                                    .map_err(|e| format!("{}: {e}", cur_dir.display()))?;
                                created_dirs.push(cur_dir.clone());
                                let canon_d = cur_dir
                                    .canonicalize()
                                    .map_err(|e| format!("{}: {e}", cur_dir.display()))?;
                                if !canon_d.starts_with(&new_root) {
                                    return Err(format!(
                                        "Created folder {:?} resolved outside the new project.",
                                        cur_dir.display()
                                    ));
                                }
                            }
                            Err(e) => return Err(format!("{}: {e}", cur_dir.display())),
                        }
                    }

                    let leaf_name = *rel_parts.last().unwrap_or(&"sound.wav");
                    let rel_dir_prefix = if rel_parts.len() > 1 {
                        format!("{}/", rel_parts[..rel_parts.len() - 1].join("/"))
                    } else {
                        String::new()
                    };
                    let mut chosen_rel = relative.clone();
                    let mut target = cur_dir.join(leaf_name);

                    if fs::symlink_metadata(&target).is_ok() {
                        if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
                            return Err(format!(
                                "Refusing to follow destination symlink for sound {:?}.",
                                relative
                            ));
                        }
                        let canon_existing = target
                            .canonicalize()
                            .map_err(|e| format!("{}: {e}", target.display()))?;
                        if !canon_existing.starts_with(&new_root) {
                            return Err(format!(
                                "Destination media {:?} resolves outside the new project.",
                                relative
                            ));
                        }
                        let same_bytes = fs::read(&canon_src)
                            .ok()
                            .zip(fs::read(&canon_existing).ok())
                            .is_some_and(|(a, b)| a == b);
                        if same_bytes {
                            if let Media::Rig(model) = reference
                                && *model != chosen_rel
                            {
                                renamed_rigs.insert(*model, chosen_rel);
                            }
                            continue;
                        }
                        // Unrelated file already exists at `target` in `new_dir`: allocate a fresh
                        // sibling filename (`take-2.wav`, …) and point `relative` to it!
                        let p_leaf = Path::new(leaf_name);
                        let stem = p_leaf
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("take");
                        let ext = p_leaf.extension().and_then(|s| s.to_str()).unwrap_or("wav");
                        for suffix in 2u64.. {
                            let cand_leaf = format!("{stem}-{suffix}.{ext}");
                            let cand_target = cur_dir.join(&cand_leaf);
                            if fs::symlink_metadata(&cand_target).is_err() {
                                chosen_rel = format!("{rel_dir_prefix}{cand_leaf}");
                                target = cand_target;
                                break;
                            }
                        }
                    }
                    match reference {
                        Media::Sound(name) if chosen_rel != *relative => {
                            renamed_sound_files.push((*name, chosen_rel));
                        }
                        Media::Rig(model) if *model != chosen_rel => {
                            renamed_rigs.insert(*model, chosen_rel);
                        }
                        _ => (),
                    }

                    let mut input = fs::File::open(&canon_src)
                        .map_err(|e| format!("{}: {e}", canon_src.display()))?;
                    let mut output = fs::File::create_new(&target)
                        .map_err(|e| format!("{}: {e}", target.display()))?;
                    created_in_new.push(target.clone());
                    std::io::copy(&mut input, &mut output)
                        .and_then(|_| output.sync_all())
                        .map_err(|e| format!("{}: {e}", target.display()))?;
                    let canon_target = target
                        .canonicalize()
                        .map_err(|e| format!("{}: {e}", target.display()))?;
                    if !canon_target.starts_with(&new_root) {
                        return Err(format!(
                            "Copied media {:?} resolved outside the new project.",
                            relative
                        ));
                    }
                    moved.push(target);
                }
                if !renamed_sound_files.is_empty()
                    && let Ok(mut doc) = next_proposed.parse::<DocumentMut>()
                {
                    if let Some(sounds_item) = doc.get_mut("sounds") {
                        if let Some(inline) = sounds_item.as_inline_table() {
                            *sounds_item = Item::Table(inline.clone().into_table());
                        }
                        if let Some(sounds_tbl) = sounds_item.as_table_mut() {
                            for (snd_name, new_rel) in renamed_sound_files {
                                if let Some(snd_item) = sounds_tbl.get_mut(snd_name) {
                                    if let Some(inline_s) = snd_item.as_inline_table() {
                                        *snd_item = Item::Table(inline_s.clone().into_table());
                                    }
                                    if let Some(snd_tbl) = snd_item.as_table_mut() {
                                        snd_tbl["file"] = value(new_rel);
                                    }
                                }
                            }
                        }
                    }
                    let updated = doc.to_string();
                    nada_core::Project::parse(&updated)?;
                    next_proposed = updated;
                }

                if !renamed_rigs.is_empty() {
                    let before = Project::parse(&next_proposed)?;
                    let mut after = before.clone();
                    let devices = after
                        .tracks
                        .values_mut()
                        .flat_map(|track| track.instrument.iter_mut().chain(&mut track.fx))
                        .chain(after.returns.values_mut().flat_map(|bus| &mut bus.fx))
                        .chain(&mut after.master.fx);
                    for device in devices {
                        for model in [&mut device.model_a, &mut device.model_b]
                            .into_iter()
                            .flatten()
                        {
                            if let Some(replacement) = renamed_rigs.get(model.as_str()) {
                                model.clone_from(replacement);
                            }
                        }
                    }
                    next_proposed = crate::diff::merge_sequential(
                        &before.to_text()?,
                        &after.to_text()?,
                        &next_proposed,
                    )
                    .ok_or("Could not update the moved amp rig paths in the draft.")?;
                }
                if media
                    .iter()
                    .any(|(reference, _)| matches!(reference, Media::Rig(_)))
                {
                    Session::from_text(new_dir, &next_proposed)?;
                }
                Ok(())
            })();

            if let Err(err) = copy_res {
                for created in created_in_new {
                    let _ = fs::remove_file(created);
                }
                for dir_created in created_dirs.into_iter().rev() {
                    let _ = fs::remove_dir(dir_created);
                }
                return Err(err);
            }

            self.remove_unreferenced_media(self.current().ok().as_deref());
            self.generated_files = moved;
            self.dir = new_dir.to_path_buf();
            self.proposed_text = next_proposed;
            self.diff = crate::ProjectDiff::between(new_text, &self.proposed_text);
            self.original_text = new_text.to_owned();
            return Ok(());
        }
        self.rebase_onto_text(new_text, true)
    }

    /// Discard `self` when installing `next` in its place, transferring ownership of any generated
    /// media still referenced by `next.proposed_text` so `next` keeps those files.
    pub fn discard_transferring(&self, next: &mut Self) {
        let Ok(root) = self.dir.canonicalize() else {
            return;
        };
        let next_root = next.dir.canonicalize().ok();
        let referenced_by_next =
            self.referenced_paths(Some(next.proposed_text.as_str()), next_root.as_deref());
        for file in &self.generated_files {
            let Ok(canonical) = file.canonicalize() else {
                continue;
            };
            if canonical.starts_with(&root)
                && referenced_by_next.contains(&canonical)
                && !next
                    .generated_files
                    .iter()
                    .any(|p| p.canonicalize().ok().as_ref() == Some(&canonical))
            {
                next.generated_files.push(file.clone());
            }
        }
        let committed = self.current().ok();
        let mut protected = self.referenced_paths(committed.as_deref(), Some(&root));
        protected.extend(referenced_by_next);
        self.remove_unprotected_media(&root, &protected);
    }

    fn referenced_paths(&self, text: Option<&str>, root: Option<&Path>) -> HashSet<PathBuf> {
        let (Some(text), Some(root)) = (text, root) else {
            return Default::default();
        };
        if let Ok(project) = Project::parse(text) {
            return Self::project_media_paths(&project, root);
        }
        // An incomplete edit may still contain readable sound paths.
        text.parse::<DocumentMut>()
            .ok()
            .and_then(|doc| {
                let sounds = doc.get("sounds")?.as_table_like()?;
                Some(
                    sounds
                        .iter()
                        .filter_map(|(_, item)| item.as_table_like()?.get("file")?.as_str())
                        .filter_map(|rel| root.join(rel).canonicalize().ok())
                        .collect(),
                )
            })
            .unwrap_or_default()
    }

    fn project_media_paths(project: &Project, root: &Path) -> HashSet<PathBuf> {
        let sounds = project.sounds.values().map(|sound| root.join(&sound.file));
        let rigs = project
            .devices()
            .flat_map(|(_, device)| [&device.model_a, &device.model_b])
            .filter_map(
                |model| match find_rig(model.as_deref()?, Some(root)).ok()? {
                    RigEntry::File(path) => Some(path),
                    RigEntry::BuiltIn(_) => None,
                },
            );
        sounds
            .chain(rigs)
            .filter_map(|path| path.canonicalize().ok())
            .collect()
    }

    /// Keep the draft exactly, over any edit made meanwhile. That edit stays in the history.
    pub fn force_commit(&self) -> Result<bool> {
        if self.current()? == self.proposed_text {
            return Ok(false);
        }
        nada_core::commit(&self.dir, &self.proposed_text)?;
        Ok(true)
    }

    /// Discard the draft and remove its owned media unless the current piece uses them.
    pub fn discard(&self) {
        self.remove_unreferenced_media(self.current().ok().as_deref());
    }

    /// Keep media needed by the committed document or any reachable history revision.
    /// If history cannot be inspected completely, leave the owned files in place.
    pub fn remove_unreferenced_media(&self, committed_text: Option<&str>) {
        let Ok(root) = self.dir.canonicalize() else {
            return;
        };
        let protected = self.referenced_paths(committed_text, Some(&root));
        self.remove_unprotected_media(&root, &protected);
    }

    fn remove_unprotected_media(&self, root: &Path, protected: &HashSet<PathBuf>) {
        let mut unused: HashSet<_> = self
            .generated_files
            .iter()
            .filter_map(|file| file.canonicalize().ok())
            .filter(|file| file.starts_with(root) && !protected.contains(file))
            .collect();
        if unused.is_empty() {
            return;
        }
        let Ok(history) = nada_core::ProjectHistory::read(root) else {
            return;
        };
        for project in history.reachable_projects() {
            let Ok(project) = project else { return };
            for path in Self::project_media_paths(&project, root) {
                unused.remove(&path);
            }
            if unused.is_empty() {
                return;
            }
        }
        for file in unused {
            let _ = fs::remove_file(file);
        }
    }

    fn current(&self) -> Result<String> {
        let path = self.dir.join(PROJECT_FILE);
        fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// When `new_project` is combined with an incremental `edit_project` that modified an existing
/// track (e.g. appending a new clip onto `lead`), drop clips on that track that were unchanged
/// from `original_text` directly on the TOML document (before `Project::parse` requires `[sounds]`)
/// so old audio or note clips never leak into the blank project.
fn strip_unchanged_old_clips_on_blank(original_text: &str, merged_text: &str) -> Option<String> {
    let orig_doc: DocumentMut = original_text.parse().ok()?;
    let orig_tracks = orig_doc.get("tracks")?.as_table_like()?;
    let mut merged_doc: DocumentMut = merged_text.parse().ok()?;
    let mut changed = false;

    for (track_name, orig_tr_item) in orig_tracks.iter() {
        let Some(orig_clips) = orig_tr_item
            .as_table_like()
            .and_then(|t| t.get("clips"))
            .and_then(|c| crate::diff::as_table_list(Some(c)))
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        let Some(merged_tracks_item) = merged_doc.get_mut("tracks") else {
            break;
        };
        let mut promoted_tracks = None;
        if let Some(inline) = merged_tracks_item.as_inline_table() {
            promoted_tracks = Some(inline.clone().into_table());
        }
        if let Some(p) = promoted_tracks {
            *merged_tracks_item = Item::Table(p);
        }
        let Some(merged_tracks_tbl) = merged_tracks_item.as_table_mut() else {
            break;
        };
        let Some(merged_tr_item) = merged_tracks_tbl.get_mut(track_name) else {
            continue;
        };
        if let Some(inline_tr) = merged_tr_item.as_inline_table() {
            *merged_tr_item = Item::Table(inline_tr.clone().into_table());
        }
        let Some(merged_tr_tbl) = merged_tr_item.as_table_mut() else {
            continue;
        };
        let Some(clips_item) = merged_tr_tbl.get("clips").cloned() else {
            continue;
        };
        let Some(mut merged_clips) = crate::diff::as_table_list(Some(&clips_item)) else {
            continue;
        };
        let prefer_inline = matches!(clips_item, Item::Value(toml_edit::Value::Array(_)));
        let mut to_remove = orig_clips;
        merged_clips.retain(|c| {
            if let Some(pos) = to_remove
                .iter()
                .position(|old_c| crate::diff::table_eq(old_c, c))
            {
                to_remove.remove(pos);
                changed = true;
                false
            } else {
                true
            }
        });
        if merged_clips.is_empty() {
            merged_tr_tbl.remove("clips");
        } else {
            merged_tr_tbl["clips"] = crate::diff::tables_to_item(merged_clips, prefer_inline);
        }
    }
    if !changed {
        return None;
    }
    Some(merged_doc.to_string())
}

/// Carry over only `[sounds.<name>]` entries from `original_text` that are actively referenced
/// by tracks/clips in `merged_text` and missing from `merged_text`'s `[sounds]` table. When
/// `require_on_disk_in` is `Some(dir)` (same-directory `undo`/`redo`), only carry entries whose
/// WAV file still resolves inside `dir`.
fn copy_referenced_old_sounds(
    require_on_disk_in: Option<&Path>,
    original_text: &str,
    merged_text: &str,
) -> Option<String> {
    let orig_doc: DocumentMut = original_text.parse().ok()?;
    let orig_sounds = orig_doc.get("sounds")?.as_table_like()?;
    let mut doc: DocumentMut = merged_text.parse().ok()?;
    let mut needed = std::collections::BTreeSet::new();
    if let Some(tracks) = doc.get("tracks").and_then(Item::as_table_like) {
        for (_, tr_item) in tracks.iter() {
            let Some(tr) = tr_item.as_table_like() else {
                continue;
            };
            if let Some(inst) = tr.get("instrument").and_then(Item::as_table_like) {
                if let Some(s) = inst.get("sound").and_then(Item::as_str) {
                    needed.insert(s.to_owned());
                }
                if let Some(corners) = inst.get("corners").and_then(Item::as_array) {
                    for c in corners.iter() {
                        if let Some(s) = c.as_str() {
                            needed.insert(s.to_owned());
                        }
                    }
                }
                if let Some(pads) = inst.get("pads").and_then(Item::as_table_like) {
                    for (_, pad_item) in pads.iter() {
                        if let Some(s) = pad_item
                            .as_table_like()
                            .and_then(|p| p.get("sound"))
                            .and_then(Item::as_str)
                        {
                            needed.insert(s.to_owned());
                        }
                    }
                }
            }
            if let Some(clips_item) = tr.get("clips") {
                if let Some(aot) = clips_item.as_array_of_tables() {
                    for clip in aot.iter() {
                        if let Some(s) = clip.get("sound").and_then(Item::as_str) {
                            needed.insert(s.to_owned());
                        }
                    }
                } else if let Some(arr) = clips_item.as_array() {
                    for v in arr.iter() {
                        if let Some(s) = v
                            .as_inline_table()
                            .and_then(|t| t.get("sound"))
                            .and_then(|v| v.as_str())
                        {
                            needed.insert(s.to_owned());
                        }
                    }
                }
            }
        }
    }
    if needed.is_empty() {
        return None;
    }
    let disk_root = require_on_disk_in.and_then(|d| d.canonicalize().ok());
    let existing: std::collections::BTreeSet<String> = doc
        .get("sounds")
        .and_then(Item::as_table_like)
        .map(|s| s.iter().map(|(k, _)| k.to_owned()).collect())
        .unwrap_or_default();
    let to_copy: Vec<(String, Item)> = needed
        .into_iter()
        .filter(|name| !existing.contains(name))
        .filter_map(|name| {
            let item = orig_sounds.get(&name)?;
            if let Some(dir) = require_on_disk_in {
                let root = disk_root.as_ref()?;
                let rel = item.as_table_like()?.get("file")?.as_str()?;
                let canon = dir.join(rel).canonicalize().ok()?;
                if !canon.starts_with(root) || !canon.is_file() {
                    return None;
                }
            }
            Some((name.clone(), item.clone()))
        })
        .collect();
    if to_copy.is_empty() {
        return None;
    }
    let sounds_slot = doc.entry("sounds").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    if let Some(inline) = sounds_slot.as_inline_table() {
        *sounds_slot = Item::Table(inline.clone().into_table());
    }
    let sounds_tbl = sounds_slot.as_table_mut()?;
    for (name, item) in to_copy {
        sounds_tbl.insert(&name, item);
    }
    Some(doc.to_string())
}
