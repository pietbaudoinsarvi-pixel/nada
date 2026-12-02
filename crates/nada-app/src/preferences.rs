use nada_core::live::InputChannels;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub output: Option<String>,
    pub input: Option<String>,
    pub input_channels: Option<InputChannels>,
    pub midi: Option<String>,
    pub buffer: Option<u32>,
    pub latency_ms: f64,
    pub count_in: bool,
    /// The assistant's provider: auto, anthropic, gemini or openai.
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub recent: Vec<PathBuf>,
    /// Adaptive Guide mentor level (`0` = Verkenner, `1` = Bouwer, `2` = Alchemist).
    pub mentor_level: u8,
    /// Cumulative Guide actions so mentor depth grows gently over time.
    pub mentor_xp: u32,
    pub info_view: bool,
    pub reduced_motion: bool,
    pub organism_keys: bool,
    #[serde(default)]
    pub tutorial_completed: [bool; 7],
    #[serde(default)]
    pub tutorial_depth_completed: [bool; 7],
    pub tutorial_resume: Option<(u8, usize)>,
    /// Saved work belonging to the current journey, including the musician's edits.
    pub tutorial_project_dir: Option<PathBuf>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            output: None,
            input: None,
            input_channels: None,
            midi: None,
            buffer: None,
            latency_ms: 0.,
            count_in: true,
            provider: "auto".into(),
            model: String::new(),
            effort: String::new(),
            recent: Vec::new(),
            mentor_level: 0,
            mentor_xp: 0,
            info_view: true,
            reduced_motion: false,
            organism_keys: false,
            tutorial_completed: [false; 7],
            tutorial_depth_completed: [false; 7],
            tutorial_resume: None,
            tutorial_project_dir: None,
        }
    }
}
impl Preferences {
    pub fn folder() -> PathBuf {
        nada_gen::config_path()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| std::env::temp_dir().join("nada"))
    }
    pub fn load() -> Self {
        fs::read(Self::folder().join("studio.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let folder = Self::folder();
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let temp = folder.join(format!(".studio-{}.tmp", std::process::id()));
        fs::write(&temp, bytes)
            .and_then(|()| fs::rename(&temp, folder.join("studio.json")))
            .map_err(|e| e.to_string())
    }
}
