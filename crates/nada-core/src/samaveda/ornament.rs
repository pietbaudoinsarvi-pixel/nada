//! Per-note contours. All distances are cents and all times are seconds.
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChantSchool {
    KauthumaNoord,
    #[default]
    KauthumaZuid,
    Jaiminiya,
}

impl ChantSchool {
    pub const ALL: [Self; 3] = [Self::KauthumaNoord, Self::KauthumaZuid, Self::Jaiminiya];

    pub fn from_project(project: &crate::Project) -> Self {
        project
            .chant_school
            .as_deref()
            .and_then(Self::from_slug)
            .unwrap_or_default()
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|school| school.slug() == s)
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::KauthumaNoord => "kauthuma_noord",
            Self::KauthumaZuid => "kauthuma_zuid",
            Self::Jaiminiya => "jaiminiya",
        }
    }

    pub const fn label_nl(self) -> &'static str {
        match self {
            Self::KauthumaNoord => "Dicht bij huis",
            Self::KauthumaZuid => "Brede boog",
            Self::Jaiminiya => "Donkere keelstem",
        }
    }

    pub const fn help_nl(self) -> &'static str {
        match self {
            Self::KauthumaNoord => "Drie rustige tonen dicht bij elkaar, met een kleine trilling.",
            Self::KauthumaZuid => {
                "Brede dalende glijtonen met heldere tussenstappen en een kalme trilling."
            }
            Self::Jaiminiya => {
                "Een donkere keelklank met steile dalingen en een felle, snelle trilling."
            }
        }
    }

    /// Seven named positions from Krusta down to Atisvarya. Caturtha is index four.
    pub const fn yama_offsets(self) -> &'static [f32; 7] {
        match self {
            Self::KauthumaNoord => &[701.96, 498.04, 315.64, 182.40, 0., -182.40, -315.64],
            Self::KauthumaZuid => &[701.96, 498.04, 386.31, 203.91, 0., -294.13, -498.04],
            Self::Jaiminiya => &[448., 318., 238., 112., 0., -146., -291.],
        }
    }

    /// Habitual three-, five- or four-tone ambitus, ordered along downward gravity.
    pub fn yamas(self) -> &'static [f32] {
        let map = self.yama_offsets();
        match self {
            Self::KauthumaNoord => &map[2..=4],
            Self::KauthumaZuid => &map[1..=5],
            Self::Jaiminiya => &map[2..=5],
        }
    }

    /// Descent hold fraction, tremor frequency in Hz, and habitual tremor depth in cents.
    pub fn profile(self) -> (f32, f32, f32) {
        match self {
            Self::KauthumaNoord => (0.52, 6.2, 16.),
            Self::KauthumaZuid => (0.46, 6.8, 22.),
            Self::Jaiminiya => (0.24, 9.6, 32.),
        }
    }

    pub fn ornaments(self) -> [PitchOrnament; 4] {
        let map = self.yama_offsets();
        [
            PitchOrnament::Karsana {
                steps: [map[3] - map[2], -map[2], 0.],
                count: 2,
            },
            PitchOrnament::Kampa {
                depth_cents: self.profile().2,
            },
            PitchOrnament::Prenkha { peak_cents: map[3] },
            PitchOrnament::Vinata { drop_cents: -70. },
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PitchOrnament {
    #[default]
    None,
    Karsana {
        steps: [f32; 3],
        count: u8,
    },
    Kampa {
        depth_cents: f32,
    },
    Prenkha {
        peak_cents: f32,
    },
    Vinata {
        drop_cents: f32,
    },
}

// Reflect at 0.5 to prevent cancellation near the end of the C² quintic.
fn smooth5(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    let u = x.min(1. - x);
    let s = u * u * u * (10. + u * (-15. + 6. * u));
    if x < 0.5 { s } else { 1. - s }
}

impl PitchOrnament {
    /// Keep a stepped descent on the project's raga, including its performed cents.
    pub fn in_raga(
        self,
        project: &crate::Project,
        beat: f64,
        pitch: u8,
        performed_cents: f32,
        follow: f32,
    ) -> Self {
        let Self::Karsana { steps, count } = self else {
            return self;
        };
        if project.raga.is_none() {
            return self;
        }
        use crate::nada_yoga::{MelodicDir, ShrutiResolver, permits_pitch};
        let resolver = ShrutiResolver::from_project(project);
        let mut result = [0.; 3];
        let mut n = 0;
        for offset in steps.into_iter().take(usize::from(count).min(3)) {
            let ideal = f32::from(pitch) + (performed_cents + offset) / 100.;
            let Some(target) = (0..pitch)
                .filter(|p| permits_pitch(project, beat, *p))
                .min_by(|a, b| {
                    (f32::from(*a) - ideal)
                        .abs()
                        .total_cmp(&(f32::from(*b) - ideal).abs())
                })
            else {
                break;
            };
            let cents = 100. * (f32::from(target) - f32::from(pitch))
                + resolver.cents_for(target, MelodicDir::Desc, follow)
                - performed_cents;
            if cents < 0. && (n == 0 || cents < result[n - 1]) {
                result[n] = cents;
                n += 1;
            }
        }
        if n == 0 {
            Self::None
        } else {
            Self::Karsana {
                steps: result,
                count: n as u8,
            }
        }
    }

    pub fn is_none(&self) -> bool {
        *self == Self::None
    }

    pub fn from_token(s: &str) -> Option<Self> {
        let (kind, values) = s.strip_prefix('~')?.split_once(':')?;
        let amount = |s: &str, low, high| {
            s.parse::<f32>()
                .ok()
                .filter(|v| (low..=high).contains(v) && *v != 0.)
        };
        match kind {
            "karsana" => {
                let mut steps = [0.; 3];
                let mut count = 0;
                let mut previous = 0.;
                for token in values.split(',') {
                    let step = amount(token, -15100., 0.)?;
                    if step >= previous {
                        return None;
                    }
                    *steps.get_mut(count)? = step;
                    previous = step;
                    count += 1;
                }
                Some(Self::Karsana {
                    steps,
                    count: count as u8,
                })
            }
            "kampa" => Some(Self::Kampa {
                depth_cents: amount(values, 0., 1200.)?,
            }),
            "prenkha" => Some(Self::Prenkha {
                peak_cents: amount(values, 0., 15100.)?,
            }),
            "vinata" => Some(Self::Vinata {
                drop_cents: amount(values, -15100., 0.)?,
            }),
            _ => None,
        }
    }

    /// Optional fifth field of a project note line.
    pub fn token(self) -> String {
        match self {
            Self::None => String::new(),
            Self::Karsana { steps, count } => {
                let values = steps[..usize::from(count.min(3))]
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                format!("~karsana:{values}")
            }
            Self::Kampa { depth_cents } => format!("~kampa:{depth_cents}"),
            Self::Prenkha { peak_cents } => format!("~prenkha:{peak_cents:+}"),
            Self::Vinata { drop_cents } => format!("~vinata:{drop_cents}"),
        }
    }

    pub(crate) fn key(self) -> [u32; 4] {
        match self {
            Self::None => [0; 4],
            Self::Karsana { steps, count } => [
                u32::from(count),
                steps[0].to_bits(),
                steps[1].to_bits(),
                steps[2].to_bits(),
            ],
            Self::Kampa { depth_cents } => [4, depth_cents.to_bits(), 0, 0],
            Self::Prenkha { peak_cents } => [5, peak_cents.to_bits(), 0, 0],
            Self::Vinata { drop_cents } => [6, drop_cents.to_bits(), 0, 0],
        }
    }

    /// Pitch in cents, amplitude multiplier, and timbre softening (0..1).
    /// Descents hold their landing through the release tail. Oscillations return
    /// to rest under a quintic gate so neither phase nor gain jumps at note-off.
    pub fn eval_cents(self, age_s: f32, dur_s: f32, school: ChantSchool) -> (f32, f32, f32) {
        let neutral = (0., 1., 0.);
        if self.is_none() || !age_s.is_finite() || !(dur_s.is_finite() && dur_s > 0.) {
            return neutral;
        }
        let u = (age_s / dur_s).clamp(0., 1.);
        let (alpha, hz, _) = school.profile();
        match self {
            Self::None => neutral,
            Self::Karsana { steps, count } => {
                let count = usize::from(count.min(3));
                if count == 0 {
                    return neutral;
                }
                if u == 1. {
                    return (steps[count - 1], 1., 0.);
                }
                let position = u * count as f32;
                let index = (position as usize).min(count - 1);
                let from = if index > 0 { steps[index - 1] } else { 0. };
                let t = smooth5((position - index as f32 - alpha) / (1. - alpha));
                let sag = if school == ChantSchool::Jaiminiya {
                    14. * (std::f32::consts::PI * t).sin().powi(2)
                } else {
                    0.
                };
                (from + (steps[index] - from) * t - sag, 1., 0.)
            }
            Self::Kampa { depth_cents } => {
                let window = smooth5(u / 0.12) * smooth5((1. - u) / 0.15);
                let phase = TAU * hz * age_s.clamp(0., dur_s);
                // Normalize the actual peak of sin(t) + h*sin(2t) so a requested
                // 32 cents still reaches 32 cents with the stronger second harmonic.
                let (second, norm) = if school == ChantSchool::Jaiminiya {
                    (0.32, 0.868_450_94)
                } else {
                    (0.09, 0.984_640_84)
                };
                let tremor = (phase.sin() + second * (2. * phase).sin()) * norm;
                let motion = window * tremor;
                (depth_cents * motion, 1. + 0.12 * motion, 0.)
            }
            Self::Prenkha { peak_cents } => {
                let cycles = if school == ChantSchool::Jaiminiya {
                    2.
                } else {
                    1.
                };
                let phase = (u * cycles).fract();
                let swing = smooth5(1. - (2. * phase - 1.).abs());
                let dip = if cycles > 1. && u > 0.45 && u < 0.55 {
                    0.09 * smooth5(1. - (u - 0.5).abs() / 0.05)
                } else {
                    0.
                };
                (peak_cents * (swing - dip), 1., 0.)
            }
            Self::Vinata { drop_cents } => {
                let bow = smooth5((u - 0.48) / 0.52);
                (drop_cents * bow, 1. - 0.09 * bow, bow)
            }
        }
    }
}

/// Sample a sounding syllable against its local tonic. The second component is
/// the bow softening used by the instrument on exactly this sample.
pub fn yama_contour(
    school: ChantSchool,
    ornament: PitchOrnament,
    start_cents: f32,
    age_s: f32,
    duration_s: f32,
) -> (f32, f32) {
    let (bend, _, bow) = ornament.eval_cents(age_s, duration_s, school);
    (start_cents + bend, bow)
}

/// A copied gate shared by transport starts, seeks and live edits.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OrnamentGate {
    pub ornament: PitchOrnament,
    pub school: ChantSchool,
    duration_s: f32,
    elapsed_s: f32,
}

impl OrnamentGate {
    pub fn new(
        ornament: PitchOrnament,
        school: ChantSchool,
        start: u64,
        now: u64,
        end: u64,
    ) -> Self {
        Self {
            ornament,
            school,
            duration_s: end.saturating_sub(start) as f32 / crate::SAMPLE_RATE as f32,
            elapsed_s: now.saturating_sub(start) as f32 / crate::SAMPLE_RATE as f32,
        }
    }

    pub fn after_frames(mut self, frames: u64) -> Self {
        self.elapsed_s += frames as f32 / crate::SAMPLE_RATE as f32;
        self
    }

    pub fn pitch_ratio_gain(self, age_frames: u64) -> (f32, f32) {
        if self.ornament.is_none() {
            return (1., 1.);
        }
        let (bend, gain, _) = self.eval(age_frames);
        (2f32.powf(bend / 1200.), gain)
    }

    pub fn eval(self, age_frames: u64) -> (f32, f32, f32) {
        self.ornament.eval_cents(
            self.elapsed_s + age_frames as f32 / crate::SAMPLE_RATE as f32,
            self.duration_s,
            self.school,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Project, SAMPLE_RATE, project::parse_ornamented_notes};
    use std::path::Path;

    #[test]
    fn old_scores_and_fifth_fields_round_trip_without_pitch_loss() {
        let old = parse_ornamented_notes("0 D4-21.51c 1 0.7").unwrap()[0];
        assert_eq!(old.ornament, PitchOrnament::None);
        assert_eq!(old.cents, -21.51);
        assert_eq!(old.to_line().split_whitespace().count(), 4);
        for token in [
            "~karsana:-182,-386",
            "~kampa:24",
            "~prenkha:+204",
            "~vinata:-70",
        ] {
            let score = format!("{} {token}", old.to_line());
            let note = parse_ornamented_notes(&score).unwrap()[0];
            assert_eq!(note.ornament.token(), token);
            assert_eq!(parse_ornamented_notes(&note.to_line()).unwrap()[0], note);
        }
        for bad in [
            "~karsana:-2,-1",
            "~karsana:-1,-2,-3,-4",
            "~vinata:1",
            "~prenkha:-1",
            "~kampa:NaN",
            "~kampa:inf",
            "~kampa:-3",
            "~karsana:",
            "~karsana:0",
        ] {
            assert!(
                parse_ornamented_notes(&format!("0 D4 1 1 {bad}")).is_err(),
                "{bad}"
            );
        }
        assert!(
            !Project::default()
                .to_text()
                .unwrap()
                .contains("chant_school")
        );
        assert!(
            Project::parse("chant_school = 'missing'")
                .unwrap_err()
                .contains("chant_school")
        );
    }

    #[test]
    fn schools_have_descending_cent_maps_and_distinct_curves() {
        let mut signatures = Vec::new();
        for school in ChantSchool::ALL {
            assert_eq!(ChantSchool::from_slug(school.slug()), Some(school));
            let steps = school.yamas();
            assert!((3..=5).contains(&steps.len()));
            assert!(steps.windows(2).all(|s| s[0] > s[1]));
            assert!(steps.contains(&0.));
            signatures.push([0.17, 0.31, 0.44, 0.68, 0.91].map(|u| {
                PitchOrnament::Karsana {
                    steps: [-182., -386., 0.],
                    count: 2,
                }
                .eval_cents(u, 1., school)
                .0
            }));
        }
        assert_ne!(signatures[0], signatures[1]);
        assert_ne!(signatures[0], signatures[2]);
        assert_ne!(signatures[1], signatures[2]);
    }

    #[test]
    fn each_tremor_reaches_its_specified_depth() {
        for school in ChantSchool::ALL {
            let curve = school.ornaments()[1];
            let PitchOrnament::Kampa { depth_cents } = curve else {
                unreachable!()
            };
            let peak = (4000..12000)
                .map(|i| curve.eval_cents(i as f32 / 16000., 1., school).0.abs())
                .fold(0., f32::max);
            assert!((peak - depth_cents).abs() < 0.001);
        }
    }

    #[test]
    fn contours_and_gain_are_continuous_across_gate_edges_and_terraces() {
        let h = 0.0001;
        for school in ChantSchool::ALL {
            for ornament in school.ornaments() {
                let eval = |u| {
                    let (bend, gain, bow) = ornament.eval_cents(u, 1., school);
                    [bend, gain, bow]
                };
                assert_eq!(eval(-1.), [0., 1., 0.]);
                assert_eq!(eval(0.), [0., 1., 0.]);
                let end = eval(1.);
                assert_eq!(end, eval(1.5));
                for u in [0., 1.] {
                    for ((left, mid), right) in
                        eval(u - h).into_iter().zip(eval(u)).zip(eval(u + h))
                    {
                        assert!((left - mid).abs() < 0.001 && (mid - right).abs() < 0.001);
                    }
                }
                for i in 1..1000 {
                    let u = i as f32 / 1000.;
                    let l = eval(u - h);
                    let m = eval(u);
                    let r = eval(u + h);
                    for k in 0..3 {
                        // Bounded second difference detects value and slope jumps,
                        // including at terrace boundaries and pendulum reversals.
                        assert!(
                            (l[k] - 2. * m[k] + r[k]).abs() < 0.012,
                            "{school:?} {ornament:?} at {u}"
                        );
                    }
                }
            }
        }
    }

    fn render(kind: &str, school: ChantSchool, token: &str) -> Vec<[f32; 2]> {
        let source = format!(
            r#"
tempo_bpm = 120
chant_school = "{}"
order = ["stem"]
[tracks.stem.instrument]
kind = "{kind}"
[[tracks.stem.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 D4 1 0.75 {token}"
"#,
            school.slug()
        );
        let project = Project::parse(&source).unwrap();
        let mut engine = Engine::prepare(&project, Path::new("."), None).unwrap();
        let mut frames = vec![[0.; 2]; SAMPLE_RATE as usize * 3 / 4];
        engine.render(&mut frames);
        frames
    }

    #[test]
    fn plucked_strings_and_drones_follow_the_landing_glide() {
        for kind in ["guitar", "tanpura"] {
            let school = ChantSchool::KauthumaZuid;
            let plain = render(kind, school, "");
            let glide = render(kind, school, "~karsana:-204,-498");
            assert_eq!(plain[..2048], glide[..2048], "{kind} onset");
            let delta = plain[12000..22000]
                .iter()
                .zip(&glide[12000..22000])
                .map(|(a, b)| (a[0] - b[0]).abs())
                .fold(0., f32::max);
            assert!(delta > 0.001, "{kind} landing stayed still: {delta}");
        }
    }

    #[test]
    fn both_engines_render_every_contour_through_the_project_scheduler() {
        for kind in ["bansuri", "chimera"] {
            let school = ChantSchool::Jaiminiya;
            let plain = render(kind, school, "");
            for ornament in school.ornaments() {
                let audio = render(kind, school, &ornament.token());
                assert!(
                    audio
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && v.abs() < 1.)
                );
                let changed = audio
                    .iter()
                    .zip(&plain)
                    .map(|(a, b)| (a[0] - b[0]).abs())
                    .fold(0., f32::max);
                assert!(changed > 0.005, "{kind} {ornament:?}: {changed}");
                let tail_step = audio
                    .windows(2)
                    .skip(SAMPLE_RATE as usize / 2 - 4)
                    .take(8)
                    .map(|w| (w[1][0] - w[0][0]).abs())
                    .fold(0., f32::max);
                assert!(tail_step < 0.19, "{kind} {ornament:?}: {tail_step}");
            }
        }
    }
}
