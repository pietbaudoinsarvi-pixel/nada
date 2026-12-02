//! Ready-to-play bodies and the short phrases that introduce their gestures.
use super::{CraftEngine, CraftRhythm, SoundCraftSpec};
use crate::{
    Project,
    project::{Clip, NoteClip, Setting},
};

pub struct BowlPreset {
    pub name: &'static str,
    pub engine: CraftEngine,
    tuning: &'static str,
    settings: &'static [(&'static str, f64)],
    pub gesture: &'static str,
    pub source: &'static str,
    notes: &'static str,
}

const LARGE_BRONZE: &str = "Modalen gemeten aan de grote bronzen schaal van Joseph Sardin · BigSoundBank 1110 en 1109 · CC0-1.0.";
pub const BOWL_PRESETS: &[BowlPreset] = &[
    BowlPreset {
        name: "Brons · aangeslagen",
        engine: CraftEngine::Kielwater,
        tuning: "eigen_toon",
        settings: &[
            ("waterline", 0.),
            ("strike_position", 0.72),
            ("release_ms", 4800.),
        ],
        gesture: "Eén slag op de rand. Luister naar de zweving in het brons.",
        source: LARGE_BRONZE,
        notes: "0 C3 1 0.83",
    },
    BowlPreset {
        name: "Kielwater · waterschaal",
        engine: CraftEngine::Kielwater,
        tuning: "eigen_toon",
        settings: &[
            ("waterline", 0.95),
            ("slosh_hz", 0.8),
            ("release_ms", 3200.),
        ],
        gesture: "De tweede slag vangt de golf. De derde treft hem op de terugweg.",
        source: LARGE_BRONZE,
        notes: "0 C3 0.42 0.78\n0.625 C3 0.52 0.7\n1.875 C3 1.8 0.76",
    },
    BowlPreset {
        name: "Kantelglas · 8D-kristal",
        engine: CraftEngine::Kantelglas,
        tuning: "klankschaal_cb",
        settings: &[("tilt_deg", 72.), ("double_edge", 0.72), ("pickup", 0.83)],
        gesture: "Een open kwint met twee dunne randen om elke toon.",
        source: "Synthese van gesplitste glasmodi met stereoprojectie van de 240 E8-wortels.",
        notes: "0 C3 3.2 0.68\n0.4 G3 2.8 0.57",
    },
    BowlPreset {
        name: "Mondzijde · stem-snaar",
        engine: CraftEngine::Mondzijde,
        tuning: "nada_yoga",
        settings: &[("mouth", 0.52), ("bow_point", 0.21), ("lips_ms", 165.)],
        gesture: "Een open aa sluit na de streek tot een zachte m.",
        source: "Synthese van een gestreken snaar met drie klinkerformanten en een neusholte.",
        notes: "0 C3 2.4 0.78",
    },
    BowlPreset {
        name: "Na je hand · boventoon-stilte",
        engine: CraftEngine::NaJeHand,
        tuning: "nada_yoga",
        settings: &[("transfer_s", 0.5), ("lift_ms", 55.), ("release_ms", 4500.)],
        gesture: "De lage toon wijkt na het loslaten. De hoge kring zingt door.",
        source: "Additieve synthese met dertien fasegekoppelde harmonischen.",
        notes: "0 C3 3.3 0.82",
    },
];

impl BowlPreset {
    pub fn spec(&self) -> SoundCraftSpec {
        SoundCraftSpec {
            engine: self.engine,
            sacred_params: self
                .settings
                .iter()
                .map(|&(key, value)| (key.into(), Setting::Number(value)))
                .chain([("tuning".into(), Setting::Choice(self.tuning.into()))])
                .collect(),
            bridge_contact: 0.,
            space: 0.,
            depth: 0.,
            rhythm: CraftRhythm::FloatingDrone,
            ..Default::default()
        }
    }

    pub fn preview(&self) -> Project {
        let mut project = Project::default();
        let name = super::build_crafted_track(&mut project, &self.spec());
        let track = project
            .tracks
            .get_mut(&name)
            .expect("just built this track");
        track.clips = vec![Clip::Notes(NoteClip {
            notes: self.notes.into(),
            length_beats: 8.,
            ..Default::default()
        })];
        project
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sacred_library_patches_round_trip_and_play_the_advertised_body() {
        for preset in BOWL_PRESETS {
            let project = preset.preview();
            project.validate().unwrap();
            let track = &project.tracks[&project.order[0]];
            let recovered = SoundCraftSpec::from_track(track);
            assert_eq!(recovered.engine, preset.engine);
            assert_eq!(recovered.sacred_params, preset.spec().sacred_params);
            assert!(track.fx.is_empty(), "{}", preset.name);
        }
    }
}
