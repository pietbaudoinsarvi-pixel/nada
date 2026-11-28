//! Nada's public project, revision and playback interfaces.
mod audio;
pub mod devices;
mod engine;
mod history;
pub mod measure;
pub mod project;

pub use audio::Assets;
pub use engine::Engine;
pub use history::{commit, commit_if_current, new_project, redo, undo};
pub use project::{Project, describe};

use std::path::Path;
pub const SAMPLE_RATE: u32 = 48_000;
pub const PROJECT_FILE: &str = "project.toml";

/// A checked document and its immutable, decoded audio. Use one session to
/// prepare transports for playback, exports and individual track measurements.
pub struct Session {
    pub project: Project,
    assets: Assets,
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
            Ok(assets) if errors.is_empty() => Ok(Self { project, assets }),
            Ok(_) => Err(errors.join("\n")),
            Err(e) => {
                errors.push(e);
                Err(errors.join("\n"))
            }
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
