use crate::{Result, diff::ProjectDiff};
use nada_core::{PROJECT_FILE, Session, commit_if_current, measure::Measurements};
use nada_gen::{
    AnalysisHints, GeneratedSound, GenerationOptions, GenerationRequest, Provider, Shape,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    num::NonZeroU8,
    path::{Path, PathBuf},
};
use toml_edit::{Array, DocumentMut, Item, Table, value};

pub(crate) struct Draft<'a> {
    pub dir: &'a Path,
    pub text: String,
    original: String,
    session: Option<Session>,
    pub generated: Vec<PathBuf>,
}

impl<'a> Draft<'a> {
    pub fn open(dir: &'a Path) -> Result<Self> {
        let path = dir.join(PROJECT_FILE);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            dir,
            original: text.clone(),
            text,
            session: None,
            generated: Vec::new(),
        })
    }

    pub fn replace(&mut self, text: String) -> Result<()> {
        self.session = Some(match &self.session {
            Some(session) => session.refresh(&text)?,
            None => Session::from_text(self.dir, &text)?,
        });
        self.text = text;
        Ok(())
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
        self.replace(text)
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

    pub fn changed(&self) -> bool {
        self.text != self.original
    }

    pub fn pending(&self) -> PendingChange {
        PendingChange {
            dir: self.dir.to_path_buf(),
            original_text: self.original.clone(),
            proposed_text: self.text.clone(),
            generated_files: self.generated.clone(),
            diff: ProjectDiff::between(&self.original, &self.text),
        }
    }

    pub fn failure(&self, error: String) -> String {
        if self.generated.is_empty() {
            error
        } else {
            format!(
                "{error}\nGenerated WAVs remain in sounds/: {}.",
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

    pub fn make_sound(
        &mut self,
        input: SoundRequest,
        options: SoundOptions,
        generate: impl FnOnce(&GenerationRequest) -> nada_gen::Result<Vec<GeneratedSound>>,
    ) -> Result<Vec<ProjectSound>> {
        let root = self
            .dir
            .canonicalize()
            .map_err(|e| format!("Could not open the project folder ({e})."))?;
        let project = &self.session()?.project;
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
        self.replace(doc.to_string())?;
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
    fn shape(&self, source: impl Fn(&str) -> Result<PathBuf>) -> Result<Shape> {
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
    /// WAVs the draft generated. Already in sounds/, referenced only by the draft.
    pub generated_files: Vec<PathBuf>,
    pub diff: ProjectDiff,
}

impl PendingChange {
    /// Keep the draft as one undoable revision. When project.toml changed meanwhile,
    /// the draft's changes are merged into it section by section; when both changed the
    /// same thing, this fails and leaves everything, generated WAVs included, in place.
    pub fn commit(&self) -> Result<bool> {
        let current = self.current()?;
        if current == self.proposed_text {
            return Ok(false);
        }
        if current == self.original_text {
            commit_if_current(&self.dir, &self.original_text, &self.proposed_text)?;
            return Ok(true);
        }
        let merged = crate::diff::merge(&self.original_text, &self.proposed_text, &current)
            .ok_or("project.toml changed during the preview in the same place as the assistant's draft. Keep the draft anyway or discard it.")?;
        if merged == current {
            return Ok(false);
        }
        commit_if_current(&self.dir, &current, &merged)?;
        Ok(true)
    }

    /// Keep the draft exactly, over any edit made meanwhile. That edit stays in the history.
    pub fn force_commit(&self) -> Result<bool> {
        if self.current()? == self.proposed_text {
            return Ok(false);
        }
        nada_core::commit(&self.dir, &self.proposed_text)?;
        Ok(true)
    }

    /// Throw the draft away and delete the WAVs it generated. Use instead of committing.
    /// Any file already referenced by the current `project.toml` is left intact.
    pub fn discard(&self) {
        let root = self.dir.canonicalize().ok();
        let referenced: std::collections::HashSet<PathBuf> = self
            .current()
            .ok()
            .and_then(|text| text.parse::<DocumentMut>().ok())
            .and_then(|doc| {
                let sounds = doc.get("sounds")?.as_table_like()?;
                let root = root.as_ref()?;
                Some(
                    sounds
                        .iter()
                        .filter_map(|(_, item)| item.as_table_like()?.get("file")?.as_str())
                        .filter_map(|rel| root.join(rel).canonicalize().ok())
                        .collect(),
                )
            })
            .unwrap_or_default();
        for file in &self.generated_files {
            let Ok(canonical) = file.canonicalize() else {
                continue;
            };
            if let Some(root) = &root
                && !canonical.starts_with(root)
            {
                continue;
            }
            if referenced.contains(&canonical) {
                continue;
            }
            let _ = fs::remove_file(&canonical);
        }
    }

    fn current(&self) -> Result<String> {
        let path = self.dir.join(PROJECT_FILE);
        fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
    }
}
