//! Nada's public project, revision and playback interfaces.
pub mod arranger;
mod audio;
pub mod bowl_latent;
pub mod cadence;
pub mod devices;
mod dsp;
pub mod e8_ontology;
mod engine;
pub mod export;
pub mod field_warp;
mod history;
pub mod human_feel;
pub mod journey;
pub mod library;
pub mod listening_compass;
pub mod live;
pub mod live_memory;
pub mod master;
pub mod masters_play;
pub mod measure;
pub mod mix_breath;
pub mod moments;
pub mod motif_mirror;
pub mod nada_yoga;
pub mod neural_latent;
pub mod orbit_rhythm;
pub mod pocket;
pub mod project;
pub mod rigs;
pub mod room_band;
pub mod samaveda;
pub mod songkits;
pub mod spatial;
pub mod spectral;

pub use audio::{Assets, Frame, Peaks, Waveform, resample_frames};
pub use engine::{ChannelMeter, Engine, depth_light_db};
pub use export::{BitDepth, ExportOptions, ExportResult, TailMode, export_all_stems, export_wav};
pub use history::{
    ProjectHistory, commit, commit_if_current, new_project, new_project_from_text, redo, undo,
};
pub use project::{
    GuidePlan, ListenMode, PartRole, PlanStep, PlanWorkform, Project, SpacePreset, TrackSpace,
    TunedNote, describe,
};

use std::path::{Path, PathBuf};
pub const SAMPLE_RATE: u32 = 48_000;
pub const PROJECT_FILE: &str = "project.toml";

/// A checked document and its immutable, decoded audio. Use one session to
/// prepare transports for playback, exports and individual track measurements.
pub struct Session {
    pub project: Project,
    assets: Assets,
    dir: PathBuf,
}

impl Session {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let path = dir.join(PROJECT_FILE);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(dir, &text)
    }

    pub fn from_text(dir: &Path, text: &str) -> Result<Self, String> {
        let (project, mut errors) = Project::inspect(text)?;
        match Assets::load(&project, dir) {
            Ok(assets) if errors.is_empty() => Ok(Self {
                project,
                assets,
                dir: dir.to_path_buf(),
            }),
            Ok(_) => Err(errors.join("\n")),
            Err(e) => {
                errors.push(e);
                Err(errors.join("\n"))
            }
        }
    }

    /// Open the checked arrangement for editing when an audio file is unavailable.
    /// The studio marks those sounds and the transport leaves them silent.
    pub fn for_studio(dir: &Path, text: &str) -> Result<Self, String> {
        let project = Project::parse(text)?;
        let assets = Assets::load_media(&project, dir, true)?;
        Ok(Self {
            project,
            assets,
            dir: dir.to_path_buf(),
        })
    }

    /// Reload a changed document, reusing unchanged decoded WAVs and fitted regions.
    pub fn refresh(&self, text: &str) -> Result<Self, String> {
        let (project, mut errors) = Project::inspect(text)?;
        match Assets::load_media_reusing(&project, &self.dir, false, Some(&self.assets)) {
            Ok(assets) if errors.is_empty() => Ok(Self {
                project,
                assets,
                dir: self.dir.clone(),
            }),
            Ok(_) => Err(errors.join("\n")),
            Err(e) => {
                errors.push(e);
                Err(errors.join("\n"))
            }
        }
    }

    pub fn assets(&self) -> &Assets {
        &self.assets
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Prepare an edit in memory. Shared audio and fitted regions survive each drag.
    pub fn preview(&self, candidate: &Project) -> Result<Engine, String> {
        if self.assets.matches(candidate) {
            Engine::with_assets(candidate, &self.assets, None)
        } else {
            candidate.validate()?;
            let assets =
                Assets::load_media_reusing(candidate, &self.dir, false, Some(&self.assets))?;
            Engine::with_assets(candidate, &assets, None)
        }
    }

    pub fn engine(&self, track: Option<&str>) -> Result<Engine, String> {
        Engine::with_assets(&self.project, &self.assets, track)
    }
}

/// Read and validate both the document and the WAV files it references.
pub fn load(dir: &Path) -> Result<Project, String> {
    Session::open(dir).map(|session| session.project)
}

/// Publish one completed model edit through the same revision path as text.
pub fn commit_model(dir: &Path, project: &Project) -> Result<(), String> {
    commit(dir, &project.to_text()?)
}
