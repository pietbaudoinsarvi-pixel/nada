use nada_core::{
    journey::{JourneyId, JourneyKey},
    live::InputChannels,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TutorialCheckpoint {
    pub project_dir: PathBuf,
    pub journey_key: JourneyKey,
    pub step_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub completed_steps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstStrikeRecord {
    pub rel_wav_path: String,
    pub captured_at_unix: u64,
}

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
    #[serde(default)]
    pub tutorial_checkpoints: BTreeMap<String, TutorialCheckpoint>,
    #[serde(default)]
    pub tutorial_first_strike: Option<FirstStrikeRecord>,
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
            tutorial_checkpoints: BTreeMap::new(),
            tutorial_first_strike: None,
        }
    }
}
impl Preferences {
    pub fn folder() -> PathBuf {
        nada_gen::config_path()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| std::env::temp_dir().join("nada"))
    }
    fn decode(bytes: &[u8]) -> Result<(Self, bool), serde_json::Error> {
        #[derive(Deserialize)]
        struct Legacy {
            tutorial_resume: Option<(u8, usize)>,
            tutorial_project_dir: Option<PathBuf>,
        }
        let mut prefs: Self = serde_json::from_slice(bytes)?;
        let mut migrated = false;
        if prefs.tutorial_checkpoints.is_empty() {
            let legacy: Legacy = serde_json::from_slice(bytes)?;
            if let (Some((number, step)), Some(dir)) =
                (legacy.tutorial_resume, legacy.tutorial_project_dir)
                && let Some(bead) = JourneyId::from_number(number)
            {
                let key = JourneyKey::from(bead);
                let dir = dir.canonicalize().unwrap_or(dir);
                let cp = TutorialCheckpoint::from_legacy_step(dir, key, step);
                migrated = migrate_legacy_project(&cp);
                prefs.tutorial_checkpoints.insert(key.slug().into(), cp);
            }
        }
        Ok((prefs, migrated))
    }

    pub fn load() -> Self {
        Self::load_from(&Self::folder())
    }

    pub(super) fn load_from(folder: &Path) -> Self {
        let (mut prefs, migrated) = fs::read(folder.join("studio.json"))
            .ok()
            .and_then(|bytes| Self::decode(&bytes).ok())
            .unwrap_or_default();
        if prefs.tutorial_first_strike.is_none() {
            prefs.tutorial_first_strike = crate::journey_sound::strike_record(folder).ok();
        }
        if migrated {
            let _ = prefs.save_to(folder);
        }
        prefs
    }
    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::folder())
    }

    fn save_to(&self, folder: &Path) -> Result<(), String> {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let temp = folder.join(format!(".studio-{}.tmp", std::process::id()));
        fs::write(&temp, bytes)
            .and_then(|()| fs::rename(&temp, folder.join("studio.json")))
            .map_err(|e| e.to_string())
    }
}

fn migrate_legacy_project(cp: &TutorialCheckpoint) -> bool {
    let Ok(text) = fs::read_to_string(cp.project_dir.join(nada_core::PROJECT_FILE)) else {
        return false;
    };
    let Ok(mut project) = nada_core::Project::parse(&text) else {
        return false;
    };
    let untagged = project.journey_key.is_none();
    project.journey_key.get_or_insert(cp.journey_key);
    if crate::tutorial::checkpoint_index(cp, &project).is_none() {
        return false;
    }
    !untagged
        || nada_core::commit_if_current(
            &cp.project_dir,
            &text,
            &format!("journey_key = \"{}\"\n{text}", cp.journey_key.slug()),
        )
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_project_gains_identity_without_changing_its_story_or_notes() {
        let root = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-legacy-checkpoint",
        )
        .unwrap();
        let mut project = nada_core::journey::build_journey(
            JourneyId::Water,
            nada_core::journey::JourneyEdition::Starter,
        )
        .unwrap();
        project.story = Some("Mijn variant voor twee fluiten".into());
        project.journey_key = None;
        let old_text = format!("# mijn aantekening\n{}", project.to_text().unwrap());
        nada_core::new_project_from_text(&root, &old_text).unwrap();
        let json = serde_json::json!({"tutorial_resume":[2,1],"tutorial_project_dir":root});
        let (prefs, migrated) = Preferences::decode(json.to_string().as_bytes()).unwrap();
        assert!(migrated);
        let tagged_text = fs::read_to_string(root.join(nada_core::PROJECT_FILE)).unwrap();
        let mut tagged = nada_core::Project::parse(&tagged_text).unwrap();
        assert_eq!(tagged.journey_key.take(), Some(JourneyId::Water.into()));
        assert_eq!(tagged, project);
        assert!(tagged_text.contains("# mijn aantekening"));
        assert_eq!(
            fs::canonicalize(&prefs.tutorial_checkpoints["2a"].project_dir).unwrap(),
            fs::canonicalize(&root).unwrap()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_journey_keeps_completion_and_maps_a_missing_project_by_meaning() {
        let old = br#"{"tutorial_completed":[true,false,false,false,false,false,false],"tutorial_resume":[2,1],"tutorial_project_dir":"/missing/water","latency_ms":21.5}"#;
        let (prefs, migrated) = Preferences::decode(old).unwrap();
        assert!(!migrated);
        assert!(prefs.tutorial_completed[0]);
        assert_eq!(prefs.tutorial_depth_completed, [false; 7]);
        assert_eq!(prefs.latency_ms, 21.5);
        let point = &prefs.tutorial_checkpoints["2a"];
        assert_eq!(point.project_dir, std::path::Path::new("/missing/water"));
        assert_eq!(point.step_id, "pure-third");
        assert!(point.completed_steps.is_empty());
        let saved = serde_json::to_string(&prefs).unwrap();
        assert!(!saved.contains("tutorial_resume"));
        assert!(!saved.contains("tutorial_project_dir"));
        let (restored, migrated) = Preferences::decode(saved.as_bytes()).unwrap();
        assert!(!migrated);
        assert_eq!(prefs.tutorial_checkpoints, restored.tutorial_checkpoints);
        assert!(restored.tutorial_first_strike.is_none());
    }
}
