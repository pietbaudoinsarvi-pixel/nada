//! Offline bronze measurements and the continuous eight-dimensional bowl controls.
use crate::{Frame, e8_ontology::RootId, nada_yoga::SHRUTIS_22};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    MeasuredCc0,
    Synthetic,
}

#[derive(Debug, Clone, Copy)]
pub struct MeasuredPair {
    pub order: [u8; 2],
    pub frequencies_hz: [f32; 2],
}

#[derive(Debug, Clone, Copy)]
pub struct Mode {
    pub measured: Option<MeasuredPair>,
    pub ratio: f32,
    pub split_hz: f32,
    pub gain_db: f32,
    /// Time to drop 60 dB in seconds.
    pub t60: f32,
}

impl Mode {
    const fn new(ratio: f32, split_hz: f32, gain_db: f32, t60: f32) -> Self {
        Self {
            measured: None,
            ratio,
            split_hz,
            gain_db,
            t60,
        }
    }

    const fn measured(mut self, order: [u8; 2], frequencies_hz: [f32; 2]) -> Self {
        self.measured = Some(MeasuredPair {
            order,
            frequencies_hz,
        });
        self
    }

    /// The caller supplies the center of this partial. Set natural_scale to 1
    /// for fixed-Hz beating, or played/reference pitch for a scaled replica.
    pub fn doublet(self, center_hz: f32, beat_scale: f32, natural_scale: f32) -> [f32; 2] {
        let half = 0.5 * self.split_hz * beat_scale * natural_scale;
        [center_hz - half, center_hz + half]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Recording {
    pub filename: &'static str,
    pub source_url: &'static str,
    pub sha256: &'static str,
    bytes: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct Specimen {
    pub id: &'static str,
    pub label: &'static str,
    pub provenance: Provenance,
    pub ref_hz: f32,
    pub modes: [Mode; 5],
    pub recordings: &'static [Recording],
}

pub const SPECIMENS: [Specimen; 4] = [
    Specimen {
        id: "tibetan_large_bronze",
        label: "Grote bronzen schaal",
        provenance: Provenance::MeasuredCc0,
        ref_hz: 303.535,
        modes: [
            Mode::new(1.0, 2.91, -1.5, 44.3).measured([2, 0], [302.08, 304.99]),
            Mode::new(2.868, 9.56, -1.2, 39.3).measured([3, 0], [865.8, 875.36]),
            Mode::new(5.391, 15.84, 0.0, 25.5).measured([4, 0], [1628.61, 1644.45]),
            Mode::new(8.474, 0.26, -8.5, 14.4).measured([5, 0], [2572.08, 2572.34]),
            Mode::new(11.927, 11.64, -28.8, 5.8).measured([6, 0], [3614.41, 3626.05]),
        ],
        recordings: &[
            Recording {
                filename: "1110_struck.wav",
                source_url: "https://bigsoundbank.com/tibetan-bowl-struck-s1110.html",
                sha256: "77bd1f1d355a1108e34df6b3ae00428f3d9f5871ea43f7a1c3a1d9606160d242",
                bytes: 2881520,
            },
            Recording {
                filename: "1109_rim.wav",
                source_url: "https://bigsoundbank.com/tibetan-bowl-singing-s1109.html",
                sha256: "a193c64a769eb48454a837bd77c2ee3d9e4c3f057c72296e490d6b16c4507115",
                bytes: 4215734,
            },
        ],
    },
    Specimen {
        id: "tibetan_bright_bronze",
        label: "Heldere bronzen schaal",
        provenance: Provenance::MeasuredCc0,
        ref_hz: 473.81,
        modes: [
            Mode::new(1.0, 1.3, -7.0, 21.0).measured([2, 0], [473.16, 474.46]),
            Mode::new(2.0, 2.5, -22.8, 15.0).measured([2, 1], [946.32, 948.82]),
            Mode::new(2.763, 9.76, 0.0, 18.9).measured([3, 0], [1304.31, 1314.07]),
            Mode::new(5.035, 12.51, -3.7, 11.9).measured([4, 0], [2379.58, 2392.09]),
            Mode::new(7.725, 29.14, -20.3, 6.7).measured([5, 0], [3645.75, 3674.89]),
        ],
        recordings: &[
            Recording {
                filename: "2553_struck2.wav",
                source_url: "https://lasonotheque.org/bol-tibetain-frappe-2-s2553.html",
                sha256: "73b2aa78457b36194431325b4fe07476c93415b4b8d67f96f94a778fbcfd8cd5",
                bytes: 1909548,
            },
            Recording {
                filename: "2554_struck3.wav",
                source_url: "https://lasonotheque.org/bol-tibetain-frappe-3-s2554.html",
                sha256: "6f122359549cfa8d91735f99da0423f4167e6dcfed62f44cf45ab81ec8d62b58",
                bytes: 1308008,
            },
            Recording {
                filename: "2555_struck4.wav",
                source_url: "https://lasonotheque.org/bol-tibetain-frappe-4-s2555.html",
                sha256: "547ab16046e659240a17900cb4bba5889c812b4466bb2e7ca207b6361e174d57",
                bytes: 1898400,
            },
        ],
    },
    Specimen {
        id: "soft_bronze_gong",
        label: "Zachte bronzen gong",
        provenance: Provenance::MeasuredCc0,
        ref_hz: 560.59,
        modes: [
            Mode::new(1.0, 0.0, 0.0, 10.1).measured([2, 0], [560.59, 560.59]),
            Mode::new(1.402, 1.63, -23.7, 11.9).measured([2, 1], [785.22, 786.85]),
            Mode::new(1.995, 0.0, -16.8, 8.3).measured([3, 0], [1118.39, 1118.39]),
            Mode::new(2.615, 0.0, -42.3, 6.2).measured([5, 0], [1465.81, 1465.81]),
            Mode::new(2.799, 2.11, -40.6, 6.6).measured([4, 0], [1568.33, 1570.44]),
        ],
        recordings: &[Recording {
            filename: "1482_gong_soft.wav",
            source_url: "https://bigsoundbank.com/gong-sweet-s1482.html",
            sha256: "e3fe381682cb8a8d004084839cda391d219236145eefb94bd4fe5054941c4162",
            bytes: 1835034,
        }],
    },
    Specimen {
        id: "synthetic_crystal_halo",
        label: "Kristalschaal · synthese",
        provenance: Provenance::Synthetic,
        ref_hz: 261.626,
        modes: [
            Mode::new(1.0, 0.65, 0.0, 24.0),
            Mode::new(2.0, 0.65, -7.0, 21.0),
            Mode::new(2.998, 0.65, -12.0, 16.0),
            Mode::new(4.01, 0.65, -16.0, 13.0),
            Mode::new(5.04, 0.65, -21.0, 9.0),
        ],
        recordings: &[],
    },
];

impl Specimen {
    /// Worker-thread only. A matching filename alone never enables the recording.
    /// Raw WAVs are optional local cache entries, never part of the measured bank.
    fn local_recording(&self) -> Option<(PathBuf, Vec<u8>)> {
        let temp = std::env::temp_dir().join("nada-cc0-bowls");
        let cache = os_cache_dir().map(|dir| dir.join("nada").join("sacred"));
        self.recordings.iter().find_map(|rec| {
            [Some(&temp), cache.as_ref()]
                .into_iter()
                .flatten()
                .find_map(|dir| {
                    // Accept the labelled measurement file and the publisher's original WAV name.
                    let catalog_name = rec
                        .filename
                        .split_once('_')
                        .map(|(id, _)| format!("{id}.wav"));
                    [Some(rec.filename), catalog_name.as_deref()]
                        .into_iter()
                        .flatten()
                        .find_map(|name| {
                            let path = dir.join(name);
                            rec.verified_bytes(&path).map(|bytes| (path, bytes))
                        })
                })
        })
    }

    pub fn verified_recording(&self) -> Option<PathBuf> {
        self.local_recording().map(|(path, _)| path)
    }

    /// The frames come from the same verified bytes, even if the cached file
    /// is replaced while it plays. Decoding only belongs on a worker thread.
    pub fn recording_frames(&self) -> Result<Option<Vec<Frame>>, String> {
        self.local_recording()
            .map(|(path, bytes)| {
                let reader = hound::WavReader::new(std::io::Cursor::new(bytes))
                    .map_err(|e| e.to_string())?;
                crate::audio::decode_wav_reader(reader, &path.to_string_lossy())
            })
            .transpose()
    }
}

impl Recording {
    fn verified_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        use std::{fs::File, io::Read};
        let file = File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() != self.bytes {
            return None;
        }
        let mut bytes = Vec::with_capacity(self.bytes as usize);
        file.take(self.bytes + 1).read_to_end(&mut bytes).ok()?;
        (format!("{:x}", Sha256::digest(&bytes)) == self.sha256).then_some(bytes)
    }
}

fn os_cache_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join("Library/Caches"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join(".cache")))
    }
}

/// Each root component drives exactly one independent, bipolar control.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BowlAxes {
    pub excitation: f32,
    pub shell_material: f32,
    pub ring_time: f32,
    pub beat_speed: f32,
    pub strike_color: f32,
    pub beat_depth: f32,
    pub voice_color: f32,
    pub shimmer_halo: f32,
}

impl BowlAxes {
    /// Accept a root or a point along its spherical path. Beyond a canonical
    /// axis endpoint the physical control stays at its playable limit.
    pub fn decode(coords: [f32; 8]) -> Option<Self> {
        let norm_squared: f32 = coords.iter().map(|v| v * v).sum();
        ((norm_squared - 2.).abs() <= 0.0001).then(|| Self::from_sphere(coords))
    }

    fn from_sphere(coords: [f32; 8]) -> Self {
        let [
            excitation,
            shell_material,
            ring_time,
            beat_speed,
            strike_color,
            beat_depth,
            voice_color,
            shimmer_halo,
        ] = coords.map(|v| v.clamp(-1., 1.));
        Self {
            excitation,
            shell_material,
            ring_time,
            beat_speed,
            strike_color,
            beat_depth,
            voice_color,
            shimmer_halo,
        }
    }

    pub fn morph(from: RootId, to: RootId, t: f32) -> Self {
        Self::from_sphere(interpolate(from, to, t))
    }
}

fn progress(t: f32) -> f32 {
    if t.is_finite() { t.clamp(0., 1.) } else { 0. }
}

pub fn interpolate(from: RootId, to: RootId, t: f32) -> [f32; 8] {
    let a = from.coords_f32();
    let t = progress(t);
    if t == 0. || from == to {
        return a;
    }
    let b = to.coords_f32();
    if t == 1. {
        return b;
    }
    let dot = crate::e8_ontology::dot(from, to);
    if dot == -2 {
        return coxeter_flow(a, t);
    }
    let angle = (f32::from(dot) * 0.5).acos();
    let denom = angle.sin();
    let left = ((1. - t) * angle).sin() / denom;
    let right = (t * angle).sin() / denom;
    std::array::from_fn(|i| left * a[i] + right * b[i])
}

pub fn antipode_silence_gain(t: f32) -> f32 {
    // Smoothstep folds the two halves into an exact, softly approached null.
    let x = (2. * progress(t) - 1.).abs();
    x * x * (3. - 2. * x)
}

// Fourier modes of the canonical CLOCK_ORDER orbit of the first unit axis.
// For each exponent e, normalize sum_j C^j axis * (cos, sin)(2π e j / 30).
// Storing this orthonormal basis keeps cold and hot callback paths lock-free.
#[rustfmt::skip]
const COXETER_PLANES: [[[f32; 8]; 2]; 4] = [
    [
        [0.09689907, -0.6698236, 0.4635057, -0.4635057, 0.2369303, -0.2369303, 0.0, 0.0],
        [0.0, 0.0, -0.1191177, -0.1191177, -0.1927365, -0.1927365, -0.2176389, -0.9219331],
    ],
    [
        [0.1594106, -0.5448836, -0.1191177, 0.1191177, -0.569786, 0.569786, 0.0, 0.0],
        [0.0, 0.0, -0.3833613, -0.3833613, 0.2369303, 0.2369303, 0.7499679, -0.1770434],
    ],
    [
        [0.700436, -0.2265753, -0.3833613, 0.3833613, 0.2864623, -0.2864623, 0.0, 0.0],
        [0.0, 0.0, 0.3521471, 0.3521471, 0.569786, 0.569786, -0.07361879, -0.3118542],
    ],
    [
        [0.6889037, 0.4506683, 0.3521471, -0.3521471, -0.1927365, 0.1927365, 0.0, 0.0],
        [0.0, 0.0, 0.4635057, 0.4635057, -0.2864623, -0.2864623, 0.6202916, -0.146431],
    ],
];

// A fractional power of the E8 Coxeter element. Every 1/15 of this
// half-orbit advances one canonical clock step. Each plane rotates uniformly;
// their sum stays on the sphere even for roots spanning several planes.
fn coxeter_flow(start: [f32; 8], t: f32) -> [f32; 8] {
    let project = |axis: [f32; 8]| start.iter().zip(axis).map(|(a, b)| a * b).sum::<f32>();
    let mut result = [0.; 8];
    for ([u, v], exponent) in COXETER_PLANES.into_iter().zip([1., 7., 11., 13.]) {
        let (sin, cos) = (std::f32::consts::PI * t * exponent).sin_cos();
        let x = project(u);
        let y = project(v);
        let a = x * cos - y * sin;
        let b = x * sin + y * cos;
        for i in 0..8 {
            result[i] += a * u[i] + b * v[i];
        }
    }
    result
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SacredTuning {
    EigenToon,
    #[default]
    NadaYoga,
    KosmischOctaaf,
    #[serde(rename = "klankschaal_cb")]
    KlankschaalCB,
}

const C3: f32 = 130.812_79;
pub const COUSTO_HZ: [f32; 7] = [194.18, 210.42, 126.22, 136.10, 141.27, 221.23, 172.06];

impl SacredTuning {
    pub const ALL: [Self; 4] = [
        Self::EigenToon,
        Self::NadaYoga,
        Self::KosmischOctaaf,
        Self::KlankschaalCB,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::EigenToon => "Eigen toon",
            Self::NadaYoga => "Nada Yoga · 22-Shruti",
            Self::KosmischOctaaf => "Kosmisch octaaf",
            Self::KlankschaalCB => "Klankschaal C–B",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::EigenToon => "Op C3 hoor je de eigen toon van het gekozen profiel.",
            Self::NadaYoga => "Vanaf C3 hoor je de 22 reine toonstappen rond de grondtoon.",
            Self::KosmischOctaaf => {
                "Zeven tonen uit Cousto’s kosmische model, met het aardjaar op 136,10 Hz."
            }
            Self::KlankschaalCB => {
                "Speel van C3 tot B3 in twaalf gelijke stappen, met A4 op 440 Hz."
            }
        }
    }

    /// MIDI 48 is the first degree. Adjacent keys address adjacent degrees
    /// so the two variants of a shruti are separately playable.
    pub fn frequency(self, midi: u8, ref_hz: f32) -> f32 {
        let offset = i32::from(midi) - 48;
        match self {
            Self::EigenToon => ref_hz * (offset as f32 / 12.).exp2(),
            Self::KlankschaalCB => C3 * (offset as f32 / 12.).exp2(),
            Self::NadaYoga => {
                let degree = offset.rem_euclid(22) as usize;
                C3 * SHRUTIS_22[degree].ratio() as f32 * 2.0_f32.powi(offset.div_euclid(22))
            }
            Self::KosmischOctaaf => {
                COUSTO_HZ[offset.rem_euclid(7) as usize] * 2.0_f32.powi(offset.div_euclid(7))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e8_ontology::{antipode, coxeter_next, roots};

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.00015, "{a} vs {b}");
    }

    #[test]
    fn all_240_roots_and_their_interpolations_decode_on_the_sphere() {
        for from in roots() {
            assert!(BowlAxes::decode(from.coords_f32()).is_some());
            for to in roots() {
                assert_eq!(interpolate(from, to, 0.), from.coords_f32());
                assert_eq!(interpolate(from, to, 1.), to.coords_f32());
                let point = interpolate(from, to, 0.375);
                assert!(BowlAxes::decode(point).is_some());
                if from != to && to != antipode(from) {
                    let measured_cos = from
                        .coords_f32()
                        .iter()
                        .zip(point)
                        .map(|(a, b)| a * b)
                        .sum::<f32>()
                        * 0.5;
                    let arc = (crate::e8_ontology::dot(from, to) as f32 * 0.5).acos();
                    close(measured_cos, (0.375 * arc).cos());
                }
            }
        }
        assert!(BowlAxes::decode([0.; 8]).is_none());
        assert!(BowlAxes::decode([f32::NAN; 8]).is_none());
    }

    #[test]
    fn antipode_flow_follows_every_canonical_clock_step_and_arrives_continuously() {
        for start in roots() {
            let end = antipode(start);
            let mut step = start;
            for k in 0..=15 {
                let at = interpolate(start, end, k as f32 / 15.);
                for (a, b) in at.into_iter().zip(step.coords_f32()) {
                    close(a, b)
                }
                step = coxeter_next(step);
            }
            let near_end = interpolate(start, end, 1. - f32::EPSILON);
            for (a, b) in near_end.into_iter().zip(end.coords_f32()) {
                close(a, b);
            }
        }
        assert_eq!(antipode_silence_gain(0.5), 0.);
        assert_eq!(antipode_silence_gain(0.), 1.);
        assert_eq!(antipode_silence_gain(1.), 1.);
    }

    #[test]
    fn beating_stays_in_hertz_through_an_octave() {
        for mode in SPECIMENS[0].modes {
            let f = SPECIMENS[0].ref_hz * mode.ratio;
            let [a, b] = mode.doublet(f, 0.8, 1.);
            let [c, d] = mode.doublet(2. * f, 0.8, 1.);
            assert!(((b - a) - (d - c)).abs() < 0.001);
            assert!(((a + b) * 0.5 - f).abs() < 0.001);
            let [e, g] = mode.doublet(2. * f, 0.8, 2.);
            assert!(((g - e) - 2. * (b - a)).abs() < 0.001);
        }
    }

    #[test]
    fn four_tunings_give_the_reference_pitches_and_each_shruti() {
        let reference = SPECIMENS[0].ref_hz;
        close(SacredTuning::EigenToon.frequency(48, reference), 303.535);
        close(
            SacredTuning::KlankschaalCB.frequency(48, reference),
            130.81278,
        );
        close(
            SacredTuning::KlankschaalCB.frequency(59, reference),
            246.94165,
        );
        close(SacredTuning::KlankschaalCB.frequency(69, reference), 440.);
        for (i, hz) in COUSTO_HZ.iter().enumerate() {
            close(
                SacredTuning::KosmischOctaaf.frequency(48 + i as u8, reference),
                *hz,
            );
        }
        close(
            SacredTuning::KosmischOctaaf.frequency(51, reference),
            136.10,
        );
        assert_eq!(SacredTuning::default(), SacredTuning::NadaYoga);
        for (i, shruti) in SHRUTIS_22.iter().enumerate() {
            close(
                SacredTuning::NadaYoga.frequency(48 + i as u8, reference),
                C3 * shruti.ratio() as f32,
            );
        }
        close(SacredTuning::NadaYoga.frequency(70, reference), C3 * 2.);
        close(SacredTuning::NadaYoga.frequency(26, reference), C3 / 2.);
    }

    #[test]
    fn sacred_native_tuning_survives_project_intonation_and_keeps_explicit_bends() {
        let render = |kind, project_tuning, follow: Option<f64>, cents: i32| {
            let text = format!(
                "key='C'\ntuning='{project_tuning}'\norder=['bowl']\n[tracks.bowl.instrument]\n\
                 kind='{kind}'\nparams={{tuning='kosmisch_octaaf'}}\n[[tracks.bowl.clips]]\n\
                 kind='notes'\nstart_beats=0\nlength_beats=1\nnotes='0 D#3{cents:+}c 1 0.8'"
            );
            let mut project = crate::Project::parse(&text).unwrap();
            project.tracks.get_mut("bowl").unwrap().shruti_follow = follow;
            let mut out = vec![[0.; 2]; 4096];
            crate::Engine::prepare(&project, Path::new("."), None)
                .unwrap()
                .render(&mut out);
            out
        };
        for kind in ["kielwater", "kantelglas", "mondzijde", "na_je_hand"] {
            let reference = render(kind, "12tet", None, 0);
            let native = render(kind, "22_shruti", None, 0);
            assert!(
                reference.iter().any(|f| f[0].abs() > 0.001),
                "{kind} silent"
            );
            assert!(
                reference == native,
                "{kind} acquired an extra project offset"
            );
            assert!(
                render(kind, "22_shruti", Some(1.), 0) != native,
                "{kind} ignored project follow"
            );
            assert!(
                render(kind, "22_shruti", None, -25) != native,
                "{kind} lost note bend"
            );
        }
    }

    #[test]
    fn manifest_and_compiled_bank_agree() {
        let manifest: toml::Value =
            toml::from_str(include_str!("../assets/sacred/manifest.toml")).unwrap();
        let specimens = manifest["specimens"].as_array().unwrap();
        assert_eq!(specimens.len(), SPECIMENS.len());
        for (meta, spec) in specimens.iter().zip(SPECIMENS) {
            assert_eq!(meta["id"].as_str(), Some(spec.id));
            close(meta["ref_hz"].as_float().unwrap() as f32, spec.ref_hz);
            for (m, compiled) in meta["modes"].as_array().unwrap().iter().zip(spec.modes) {
                for (key, value) in [
                    ("ratio", compiled.ratio),
                    ("split_hz", compiled.split_hz),
                    ("t60_s", compiled.t60),
                    ("gain_db", compiled.gain_db),
                ] {
                    close(m[key].as_float().unwrap() as f32, value);
                }
            }
            for (i, rec) in spec.recordings.iter().enumerate() {
                let src = &meta["recordings"][i];
                assert_eq!(src["sha256"].as_str(), Some(rec.sha256));
                assert_eq!(src["url"].as_str(), Some(rec.source_url));
                assert_eq!(src["filename"].as_str(), Some(rec.filename));
                assert!(
                    rec.sha256
                        .starts_with(src["sha256_prefix"].as_str().unwrap())
                );
            }
        }
        assert!(SPECIMENS[3].recording_frames().unwrap().is_none());
    }

    #[test]
    fn local_recording_must_match_size_and_sha256() {
        let rec = Recording {
            filename: "test.wav",
            source_url: "",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let path = std::env::temp_dir().join(format!("nada-bowl-hash-{}.wav", std::process::id()));
        for (contents, valid) in [("abc", true), ("abd", false), ("abcd", false)] {
            std::fs::write(&path, contents).unwrap();
            assert_eq!(rec.verified_bytes(&path).is_some(), valid);
        }
        std::fs::remove_file(path).unwrap();
    }
}
