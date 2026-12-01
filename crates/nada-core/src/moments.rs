//! Whole-piece live snapshot bank (`Momenten`: A / B / C / D universes).
//!
//! Lets musicians capture up to four complete states of their entire song and switch
//! between them seamlessly while audio stays running, making bold experimentation
//! with Agent Nada, Master Lenses, Vormgever, and Nada Yoga completely fearless.

use crate::Project;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MomentSlot {
    A = 0,
    B = 1,
    C = 2,
    D = 3,
}

impl MomentSlot {
    pub const ALL: [Self; 4] = [Self::A, Self::B, Self::C, Self::D];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
        }
    }

    pub fn filename(self) -> &'static str {
        match self {
            Self::A => "moment_a.toml",
            Self::B => "moment_b.toml",
            Self::C => "moment_c.toml",
            Self::D => "moment_d.toml",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "a" | "0" | "1" => Some(Self::A),
            "b" | "2" => Some(Self::B),
            "c" | "3" => Some(Self::C),
            "d" | "4" => Some(Self::D),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MomentEntry {
    pub slot: MomentSlot,
    pub label: String,
    pub toml: String,
    pub track_count: usize,
    pub tempo_bpm: f64,
    pub key: String,
}

impl MomentEntry {
    pub fn summary_nl(&self) -> String {
        let sporen = if self.track_count == 1 {
            "1 spoor".to_string()
        } else {
            format!("{} sporen", self.track_count)
        };
        if self.key.trim().is_empty() {
            format!(
                "Moment {} · {} · {:.0} BPM",
                self.slot.label(),
                sporen,
                self.tempo_bpm
            )
        } else {
            format!(
                "Moment {} · {} · {} · {:.0} BPM",
                self.slot.label(),
                sporen,
                self.key,
                self.tempo_bpm
            )
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MomentBank {
    slots: [Option<MomentEntry>; 4],
    pub active: Option<MomentSlot>,
}

fn moments_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(".nada").join("moments")
}

impl MomentBank {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, slot: MomentSlot) -> Option<&MomentEntry> {
        self.slots[slot.index()].as_ref()
    }

    pub fn is_filled(&self, slot: MomentSlot) -> bool {
        self.slots[slot.index()].is_some()
    }

    pub fn filled_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Load any previously saved moments from `<project_dir>/.nada/moments/`.
    pub fn load(project_dir: &Path) -> Self {
        let mut bank = Self::new();
        let dir = moments_dir(project_dir);
        for slot in MomentSlot::ALL {
            let path = dir.join(slot.filename());
            let Ok(toml) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(project) = Project::parse(&toml) else {
                continue;
            };
            if project.validate().is_err() {
                continue;
            }
            bank.slots[slot.index()] = Some(MomentEntry {
                slot,
                label: format!("Moment {}", slot.label()),
                toml,
                track_count: project.tracks.len(),
                tempo_bpm: project.tempo_bpm,
                key: project.key,
            });
        }
        bank
    }

    /// Capture the current whole piece into `slot` (and persist cleanly if `project_dir` is provided).
    pub fn capture(
        &mut self,
        slot: MomentSlot,
        project: &Project,
        project_dir: Option<&Path>,
        label: Option<String>,
    ) -> Result<MomentEntry, String> {
        project.validate()?;
        let toml = project.to_text()?;
        if let Some(dir) = project_dir {
            let mdir = moments_dir(dir);
            fs::create_dir_all(&mdir).map_err(|e| format!("Kon momentenmap niet maken: {e}"))?;
            let path = mdir.join(slot.filename());
            let tmp = mdir.join(format!("{}.tmp", slot.filename()));
            fs::write(&tmp, &toml).map_err(|e| format!("Kon moment niet schrijven: {e}"))?;
            fs::rename(&tmp, &path).map_err(|e| format!("Kon moment niet opslaan: {e}"))?;
        }
        let entry = MomentEntry {
            slot,
            label: label.unwrap_or_else(|| format!("Moment {}", slot.label())),
            toml,
            track_count: project.tracks.len(),
            tempo_bpm: project.tempo_bpm,
            key: project.key.clone(),
        };
        self.slots[slot.index()] = Some(entry.clone());
        self.active = Some(slot);
        Ok(entry)
    }

    /// Recall a validated `Project` from `slot` for live A/B/C/D hot-swapping.
    pub fn recall(&mut self, slot: MomentSlot) -> Result<Project, String> {
        let Some(entry) = self.slots[slot.index()].as_ref() else {
            return Err(format!("Moment {} is nog leeg.", slot.label()));
        };
        let project = Project::parse(&entry.toml)?;
        project.validate()?;
        self.active = Some(slot);
        Ok(project)
    }

    /// Clear `slot` from disk first (when persisted) and then from memory.
    pub fn clear(&mut self, slot: MomentSlot, project_dir: Option<&Path>) -> Result<(), String> {
        if let Some(dir) = project_dir {
            let path = moments_dir(dir).join(slot.filename());
            if path.exists() {
                fs::remove_file(&path).map_err(|e| format!("Kon moment niet wissen: {e}"))?;
            }
        }
        self.slots[slot.index()] = None;
        if self.active == Some(slot) {
            self.active = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Clip, Device, NoteClip, Track};

    fn sample_piece(tempo_bpm: f64, key: &str) -> Project {
        let mut p = Project {
            tempo_bpm,
            key: key.into(),
            ..Project::default()
        };
        p.tracks.insert(
            "bamboefluit".into(),
            Track {
                instrument: Some(Device {
                    kind: "bansuri".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 4.0,
                    notes: "0 D4 1.8 0.78\n2 A4 1.8 0.80".into(),
                    loop_beats: None,
                })],
                ..Track::default()
            },
        );
        p.order = vec!["bamboefluit".into()];
        p
    }

    #[test]
    fn moment_bank_captures_persists_recalls_and_clears_cleanly() {
        let dir = std::env::temp_dir().join(format!("nada-moments-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p_a = sample_piece(92.0, "D minor");
        let p_b = sample_piece(118.0, "E dorian");

        let mut bank = MomentBank::new();
        let entry_a = bank.capture(MomentSlot::A, &p_a, Some(&dir), None).unwrap();
        let entry_b = bank.capture(MomentSlot::B, &p_b, Some(&dir), None).unwrap();
        assert!(!entry_a.summary_nl().contains('\u{2014}'));
        assert!(!entry_b.summary_nl().contains('\u{2014}'));
        assert_eq!(bank.filled_count(), 2);

        // Reload from disk in a fresh bank.
        let mut reloaded = MomentBank::load(&dir);
        assert_eq!(reloaded.filled_count(), 2);
        let recalled_a = reloaded.recall(MomentSlot::A).unwrap();
        let recalled_b = reloaded.recall(MomentSlot::B).unwrap();
        assert_eq!(recalled_a.tempo_bpm, 92.0);
        assert_eq!(recalled_b.tempo_bpm, 118.0);
        assert_eq!(reloaded.active, Some(MomentSlot::B));

        reloaded.clear(MomentSlot::A, Some(&dir)).unwrap();
        assert!(!reloaded.is_filled(MomentSlot::A));
        assert_eq!(MomentBank::load(&dir).filled_count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
