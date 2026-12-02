//! Partial edits shared by Agent Nada and the command line.
use crate::{Result, StudioAction};
use nada_core::project::{Project, SpacePreset, TrackSpace};
use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceAction {
    pub track: String,
    pub preset: Option<SpacePreset>,
    #[serde(default)]
    pub off: bool,
    pub angle_deg: Option<f64>,
    pub height_deg: Option<f64>,
    pub distance_m: Option<f64>,
    pub orbit: Option<f64>,
    pub doppler: Option<f64>,
}

impl SpaceAction {
    pub fn places_source(&self) -> bool {
        self.preset.is_some()
            || self.angle_deg.is_some()
            || self.height_deg.is_some()
            || self.distance_m.is_some()
            || self.orbit.is_some()
            || self.doppler.is_some()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if self.track.trim().is_empty() {
            return Err("space.track: kies een spoor.".into());
        }
        if self.off == self.places_source() {
            return Err("space: kies een plek of schakel Richting uit.".into());
        }
        Ok(())
    }

    fn placement(&self, current: Option<TrackSpace>) -> Option<TrackSpace> {
        if self.off {
            return None;
        }
        let base = self
            .preset
            .map(SpacePreset::space)
            .or(current)
            .unwrap_or_default();
        Some(TrackSpace {
            angle_deg: self.angle_deg.unwrap_or(base.angle_deg),
            height_deg: self.height_deg.unwrap_or(base.height_deg),
            distance_m: self.distance_m.unwrap_or(base.distance_m),
            orbit: self.orbit.unwrap_or(base.orbit),
            doppler: self.doppler.unwrap_or(base.doppler),
        })
    }
}

impl StudioAction {
    /// Apply both controls to a candidate project. The caller validates and publishes the draft.
    pub fn apply_space(&self, project: &mut Project) -> Result<Option<String>> {
        let mut summary = Vec::new();
        if let Some(action) = &self.space {
            action.validate()?;
            let track = project
                .tracks
                .get_mut(&action.track)
                .ok_or_else(|| format!("Onbekend spoor {:?}", action.track))?;
            track.space = action.placement(track.space);
            let name = &action.track;
            summary.push(match track.space {
                Some(p) => action
                    .preset
                    .filter(|preset| preset.space() == p)
                    .map_or_else(
                        || {
                            format!(
                                "{name} · {:.0}° · hoogte {:.0}° · {:.2} m",
                                p.angle_deg, p.height_deg, p.distance_m
                            )
                        },
                        |preset| format!("{name} · {}", preset.label_nl()),
                    ),
                None => format!("{name} · Midden (uit)"),
            });
        }
        if let Some(mode) = self.listen_mode {
            project.listen_mode = mode;
            summary.push(format!("Luister via {}", mode.slug()));
        }
        Ok((!summary.is_empty()).then(|| summary.join(" · ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::project::ListenMode;

    #[test]
    fn studio_action_moves_an_existing_track_and_switches_output_independently() {
        let mut project = Project::parse("order = ['koor']\n[tracks.koor]\npan = 0.6").unwrap();
        for action in [
            r#"{"space":{"track":"koor","preset":"rondom"}}"#,
            r#"{"space":{"track":"koor","height_deg":45,"doppler":0.2},"listen_mode":"speakers"}"#,
        ] {
            StudioAction::parse_json(action)
                .unwrap()
                .apply_space(&mut project)
                .unwrap();
        }
        let space = project.tracks["koor"].space.unwrap();
        assert_eq!(
            (
                space.height_deg,
                space.doppler,
                space.orbit,
                space.distance_m
            ),
            (45., 0.2, 0.42, 1.8)
        );
        assert_eq!(project.listen_mode, ListenMode::Speakers);
        assert_eq!(project.tracks["koor"].pan, 0.6);
        for action in [
            r#"{"space":{"track":"koor"}}"#,
            r#"{"space":{"track":"koor","height_deg":91}}"#,
            r#"{"space":{"track":"koor","preset":"boven","off":true}}"#,
            r#"{"space":{"track":"koor","preset":"links"}}"#,
            r#"{"listen_mode":"monitor"}"#,
        ] {
            assert!(StudioAction::parse_json(action).is_err(), "{action}");
        }
        assert!(
            StudioAction::parse_json(r#"{"space":{"track":"ander","off":true}}"#)
                .unwrap()
                .apply_space(&mut project)
                .is_err()
        );
    }
}
