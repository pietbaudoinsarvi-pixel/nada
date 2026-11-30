use super::{Decode, Fields};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use toml::Value;

record!(
    /// The musician's current route through a piece, in their own words.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    GuidePlan {
        understood: String = String::new(), true;
        summary: String = String::new(), true;
        #[serde(skip_serializing_if = "Option::is_none")]
        key: Option<String> = None, false;
        #[serde(skip_serializing_if = "Option::is_none")]
        tempo_bpm: Option<f64> = None, false;
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chords: Vec<String> = Vec::new(), false;
        steps: Vec<PlanStep> = Vec::new(), true;
        #[serde(skip_serializing_if = "Option::is_none")]
        focus: Option<String> = None, false;
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        roles: Vec<PartRole> = Vec::new(), false;
    }
);

record!(
    /// A musical part. Its sound lives on the linked project track.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    PartRole {
        id: String = String::new(), true;
        name: String = String::new(), true;
        job: String = String::new(), true;
        #[serde(skip_serializing_if = "Option::is_none")]
        track: Option<String> = None, false;
    }
);

record!(
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    PlanStep {
        id: String = String::new(), true;
        title: String = String::new(), true;
        task: String = String::new(), true;
        workform: PlanWorkform = PlanWorkform::Custom, true;
        #[serde(skip_serializing_if = "Option::is_none")]
        role: Option<String> = None, false;
        #[serde(skip_serializing_if = "Option::is_none")]
        choice: Option<String> = None, false;
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        skipped: bool = false, false;
    }
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanWorkform {
    Chords,
    Sound,
    Groove,
    Voice,
    Arrangement,
    Field,
    Paint,
    Master,
    #[default]
    Custom,
}

impl Decode for PlanWorkform {
    fn decode(value: &Value, path: &str, errors: &mut Vec<String>) -> Option<Self> {
        value
            .clone()
            .try_into()
            .map_err(|error| {
                errors.push(format!("{path}: {error}"));
            })
            .ok()
    }
}

impl GuidePlan {
    /// Encode the plan as TOML suitable for a project's `[plan]` table.
    pub fn to_text(&self) -> Result<String, String> {
        self.validate()?;
        toml::to_string_pretty(self).map_err(|error| error.to_string())
    }

    pub fn first_open_step(&self) -> Option<&PlanStep> {
        self.steps
            .iter()
            .find(|step| !step.skipped && step.choice.is_none())
    }

    /// Explicit focus can revisit any step. With no focus, start at the first open one.
    pub fn active_step(&self) -> Option<&PlanStep> {
        self.focus
            .as_ref()
            .and_then(|id| self.steps.iter().find(|step| step.id == *id))
            .or_else(|| self.first_open_step())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err("plan.steps: voeg minstens één stap toe".into());
        }
        let mut role_ids = BTreeSet::new();
        for (i, role) in self.roles.iter().enumerate() {
            if role.id.is_empty()
                || !role
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return Err(format!(
                    "plan.roles[{i}].id: gebruik letters A tot Z, cijfers, _ of -"
                ));
            }
            if !role_ids.insert(role.id.as_str()) {
                return Err(format!("plan.roles[{i}].id: dit id is al in gebruik"));
            }
            check_text(&format!("plan.roles[{i}].name"), &role.name)?;
            check_text(&format!("plan.roles[{i}].job"), &role.job)?;
        }
        let mut ids = BTreeSet::new();
        for (i, step) in self.steps.iter().enumerate() {
            if step.id.trim().is_empty() {
                return Err(format!("plan.steps[{i}].id: geef de stap een eigen id"));
            }
            if !ids.insert(step.id.as_str()) {
                return Err(format!("plan.steps[{i}].id: dit id is al in gebruik"));
            }
            check_text(&format!("plan.steps[{i}].title"), &step.title)?;
            check_text(&format!("plan.steps[{i}].task"), &step.task)?;
            if step
                .role
                .as_deref()
                .is_some_and(|id| !role_ids.contains(id))
            {
                return Err(format!(
                    "plan.steps[{i}].role: kies het id van een partij in dit plan"
                ));
            }
            if let Some(choice) = &step.choice {
                check_text(&format!("plan.steps[{i}].choice"), choice)?;
            }
        }
        if self
            .tempo_bpm
            .is_some_and(|bpm| !(20.0..=300.0).contains(&bpm))
        {
            return Err("plan.tempo_bpm: kies een tempo tussen 20 en 300 BPM".into());
        }
        if self.focus.as_deref().is_some_and(|id| !ids.contains(id)) {
            return Err("plan.focus: kies het id van een stap in dit plan".into());
        }
        check_text("plan.understood", &self.understood)?;
        check_text("plan.summary", &self.summary)?;
        if let Some(key) = &self.key {
            check_text("plan.key", key)?;
        }
        for (i, chord) in self.chords.iter().enumerate() {
            check_text(&format!("plan.chords[{i}]"), chord)?;
        }
        Ok(())
    }
}

fn check_text(path: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.contains('\u{2014}') {
        return Err(format!(
            "{path}: gebruik tekst zonder lange gedachtestreepjes"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Project;

    const OLD_PLAN: &str = r#"understood = "Je wilt een zachte puls onder je stem."
summary = "Zang en bas"

[[steps]]
id = "baspartij"
title = "Baspartij"
task = "Laat de bas net na de kick inzetten."
workform = "sound"
"#;

    const ROLES: &str = r#"
[[roles]]
id = "bas"
name = "Bas"
job = "Draagt de grond, laag en hypnotisch."
track = "fluwelen_bas"

[[roles]]
id = "tegenstem"
name = "Tegenstem"
job = "Vult de rust tussen de zangregels."
"#;

    #[test]
    fn old_guide_plan_round_trips_without_new_fields() {
        let plan: GuidePlan = toml::from_str(OLD_PLAN).unwrap();
        assert_eq!(plan.to_text().unwrap(), OLD_PLAN);
        let json = serde_json::to_value(&plan).unwrap();
        assert!(json.get("roles").is_none());
        assert!(json["steps"][0].get("role").is_none());
        assert_eq!(serde_json::from_value::<GuidePlan>(json).unwrap(), plan);
    }

    #[test]
    fn roles_and_step_links_round_trip_through_project_toml_and_json() {
        let source = format!("{OLD_PLAN}role = \"bas\"\n{ROLES}");
        let plan: GuidePlan = toml::from_str(&source).unwrap();
        let json = serde_json::to_value(&plan).unwrap();
        assert_eq!(json["roles"][0]["track"], "fluwelen_bas");
        assert!(json["roles"][1].get("track").is_none());
        assert_eq!(json["steps"][0]["role"], "bas");
        assert_eq!(serde_json::from_value::<GuidePlan>(json).unwrap(), plan);
        assert_eq!(
            toml::from_str::<GuidePlan>(&plan.to_text().unwrap()).unwrap(),
            plan
        );

        let project = Project {
            plan: Some(plan),
            ..Project::default()
        };
        assert_eq!(
            Project::parse(&project.to_text().unwrap()).unwrap(),
            project
        );
    }

    #[test]
    fn invalid_role_records_and_step_links_report_exact_paths() {
        let source = format!("{OLD_PLAN}role = \"bas\"\n{ROLES}");
        for (from, to, path) in [
            ("role = \"bas\"", "role = \"gitaar\"", "plan.steps[0].role"),
            ("id = \"tegenstem\"", "id = \"bas\"", "plan.roles[1].id"),
            ("id = \"tegenstem\"", "id = \" \"", "plan.roles[1].id"),
            ("name = \"Bas\"", "name = \" \"", "plan.roles[0].name"),
            ("Vult de rust", "Vult \u{2014} de rust", "plan.roles[1].job"),
        ] {
            let plan: GuidePlan = toml::from_str(&source.replace(from, to)).unwrap();
            let error = plan.validate().unwrap_err();
            assert!(error.starts_with(&format!("{path}:")), "{error}");
        }
    }

    #[test]
    fn project_rejects_invalid_plan_toml_at_the_field() {
        let source = r#"
[plan]
understood = "Je wilt meer adem vóór de laatste maat."
summary = "Ademruimte"
tempo_bpm = 104
focus = "opbouw"
[[plan.steps]]
id = "opbouw"
title = "Opbouw"
task = "Haal de bas een maat weg vóór de laatste inzet."
workform = "arrangement"
"#;
        let project = Project::parse(source).unwrap();
        let plan = project.plan.as_ref().unwrap();
        assert_eq!(
            plan.active_step().unwrap().workform,
            PlanWorkform::Arrangement
        );
        assert_eq!(
            toml::from_str::<GuidePlan>(&plan.to_text().unwrap()).unwrap(),
            *plan
        );
        for (from, to, path) in [
            ("tempo_bpm = 104", "tempo_bpm = nan", "plan.tempo_bpm"),
            ("focus = \"opbouw\"", "focus = \"intro\"", "plan.focus"),
            ("id = \"opbouw\"", "id = \" \"", "plan.steps[0].id"),
            (
                "workform = \"arrangement\"",
                "workform = \"intro\"",
                "plan.steps[0].workform",
            ),
        ] {
            let error = Project::parse(&source.replace(from, to)).unwrap_err();
            assert!(error.contains(&format!("{path}:")), "{error}");
        }
        let mut empty = project;
        empty.plan.as_mut().unwrap().steps.clear();
        assert!(empty.validate().unwrap_err().starts_with("plan.steps:"));
    }
}
