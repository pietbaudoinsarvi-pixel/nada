//! Authentic Midwest Emo open-tuning chord structures (FACGCE, DAEAC#E, m11, biting maj7/min2
//! clusters), analog upper/lower overtone stacks into Neural Amp, and chopped chord samplers.

use crate::project::{AudioClip, Clip, Device, NoteClip, Project, Setting, Track};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmoRigStyle {
    /// Aggressive biting Midwest Emo / post-hardcore open-tuning cluster wall into Neural Amp.
    MidwestEmoWall,
    /// Sparkling FACGCE maj9 / add9 Midwest Emo strummed chords through tube Neural Amp + Memory.
    FacgceTwinkle,
    /// Dense analog upper+lower harmonic maj9/m11 overtone stack slammed into Neural Amp + Mirror.
    AnalogOvertoneNeural,
}

impl EmoRigStyle {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "emo-wall" | "emo_wall" | "cluster" | "punk-emo" | "math-rock" | "math" => {
                Ok(Self::MidwestEmoWall)
            }
            "facgce" | "facgce-chords" | "emo-chords" | "twinkle" => Ok(Self::FacgceTwinkle),
            "analog-wall" | "analog" | "overtones" => Ok(Self::AnalogOvertoneNeural),
            _ => Err(format!(
                "unknown rig {raw:?}; choose emo-wall, facgce, or analog-wall"
            )),
        }
    }
}

fn unique_track_name(project: &Project, base: &str) -> String {
    if !project.tracks.contains_key(base) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if !project.tracks.contains_key(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Add an authentic Midwest Emo chord structure or analog overtone neural-amp track.
pub fn add_emo_rig(project: &mut Project, style: EmoRigStyle) -> String {
    let num = |v: f64| Setting::Number(v);
    let choice = |s: &str| Setting::Choice(s.into());

    match style {
        EmoRigStyle::MidwestEmoWall => {
            let name = unique_track_name(project, "emo_wall");
            let guitar = Device {
                kind: "guitar".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("emo_drive")),
                    ("voicing".into(), choice("cluster_bite")),
                    ("strum_ms".into(), num(18.0)),
                    ("grit".into(), num(0.18)),
                    ("pick_pos".into(), num(0.17)),
                    ("twang".into(), num(0.76)),
                    ("ring".into(), num(0.55)),
                    ("damping".into(), num(0.26)),
                    ("body_res".into(), num(0.58)),
                    ("decay_ms".into(), num(2300.0)),
                    ("cutoff_hz".into(), num(9600.0)),
                    ("stereo_width".into(), num(0.26)),
                ]),
                ..Device::default()
            };
            let amp = Device {
                name: Some("emo_amp".into()),
                kind: "neural_amp".into(),
                model_a: Some("tweed_grit".into()),
                model_b: Some("high_gain_wavenet".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(5.5)),
                    ("morph".into(), num(0.42)),
                    ("route".into(), choice("parallel")),
                    ("sag".into(), num(0.36)),
                    ("mutate".into(), num(0.0)),
                    ("feedback".into(), num(0.08)),
                    ("cabinet".into(), choice("vintage_4x12")),
                    ("tone".into(), num(0.20)),
                    ("output_db".into(), num(-3.0)),
                    ("mix".into(), num(1.0)),
                ]),
                ..Device::default()
            };
            let rust = Device {
                name: Some("rust_edge".into()),
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), choice("rust")),
                    ("age".into(), num(0.22)),
                    ("exposure".into(), num(0.46)),
                    ("heal".into(), num(0.55)),
                    ("mix".into(), num(0.22)),
                ]),
                ..Device::default()
            };
            // Syncopated Midwest Emo / post-hardcore phrase: shifting roots under biting maj7/open-string clusters
            // (Fmaj7#11 -> E/C -> Dm9 -> Cadd9 -> Am11 -> G6add11) with choked accents & ringing swells.
            let notes = "\
0.00  F3  1.25  0.88
1.50  F3  0.32  0.68
2.00  F3  0.32  0.76
2.50  E3  1.35  0.90
4.00  D3  0.85  0.84
5.00  D3  0.30  0.66
5.50  C3  1.35  0.88
7.00  E3  0.80  0.82
8.00  F3  1.25  0.92
9.50  G3  0.40  0.78
10.00 A3  1.80  0.90
12.00 G3  0.85  0.86
13.00 F3  0.40  0.72
13.50 E3  1.35  0.88
15.00 D3  0.85  0.80
"
            .to_owned();
            let track = Track {
                gain_db: -6.5,
                chaos: Some(0.24),
                tide_follow: Some(0.68),
                field_x: Some(0.24),
                field_y: Some(0.48),
                instrument: Some(guitar),
                fx: vec![amp, rust],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(16.0),
                    notes,
                })],
                ..Track::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }

        EmoRigStyle::FacgceTwinkle => {
            let name = unique_track_name(project, "facgce_chords");
            let guitar = Device {
                kind: "guitar".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("midwest_emo")),
                    ("voicing".into(), choice("facgce_maj9")),
                    ("strum_ms".into(), num(26.0)),
                    ("grit".into(), num(0.10)),
                    ("pick_pos".into(), num(0.20)),
                    ("twang".into(), num(0.78)),
                    ("ring".into(), num(0.68)),
                    ("damping".into(), num(0.22)),
                    ("body_res".into(), num(0.54)),
                    ("decay_ms".into(), num(3400.0)),
                    ("cutoff_hz".into(), num(11500.0)),
                    ("stereo_width".into(), num(0.32)),
                ]),
                ..Device::default()
            };
            let amp = Device {
                name: Some("emo_tube".into()),
                kind: "neural_amp".into(),
                model_a: Some("boutique_tube".into()),
                model_b: Some("tweed_grit".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(3.2)),
                    ("morph".into(), num(0.38)),
                    ("route".into(), choice("parallel")),
                    ("sag".into(), num(0.28)),
                    ("cabinet".into(), choice("open_1x12")),
                    ("tone".into(), num(0.22)),
                    ("output_db".into(), num(-2.0)),
                    ("mix".into(), num(1.0)),
                ]),
                ..Device::default()
            };
            let memory = Device {
                name: Some("emo_memory".into()),
                kind: "memory".into(),
                params: BTreeMap::from([
                    ("forgetting".into(), num(0.40)),
                    ("vividness".into(), num(0.74)),
                    ("drift_cents".into(), num(11.0)),
                    ("span_ms".into(), num(540.0)),
                    ("mix".into(), num(0.32)),
                ]),
                ..Device::default()
            };
            // Asymmetric 3+3+2 / 3+2+3 Midwest Emo FACGCE phrasing with open-string overhang
            let notes = "\
0.00  F3  1.45  0.84
1.50  G3  1.40  0.76
3.00  A3  0.90  0.80
4.00  C3  1.45  0.86
5.50  D3  0.90  0.74
6.50  E3  1.40  0.82
8.00  F3  1.45  0.88
9.50  E3  0.45  0.70
10.00 D3  1.85  0.84
12.00 C3  1.40  0.84
13.50 G3  0.90  0.76
14.50 F3  1.45  0.82
"
            .to_owned();
            let track = Track {
                gain_db: -6.0,
                chaos: Some(0.30),
                tide_follow: Some(0.70),
                field_x: Some(0.30),
                field_y: Some(0.58),
                instrument: Some(guitar),
                fx: vec![amp, memory],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(16.0),
                    notes,
                })],
                ..Track::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }

        EmoRigStyle::AnalogOvertoneNeural => {
            let name = unique_track_name(project, "analog_emo_wall");
            let synth = Device {
                kind: "synth".into(),
                params: BTreeMap::from([
                    ("wave_a".into(), choice("saw")),
                    ("wave_b".into(), choice("pulse")),
                    ("osc_mix".into(), num(0.52)),
                    ("detune_cents".into(), num(13.0)),
                    ("sub".into(), num(0.76)),
                    ("noise".into(), num(0.08)),
                    ("unison".into(), num(4.0)),
                    ("spread_cents".into(), num(17.0)),
                    ("cutoff_hz".into(), num(4600.0)),
                    ("resonance".into(), num(1.6)),
                    ("attack_ms".into(), num(5.0)),
                    ("decay_ms".into(), num(240.0)),
                    ("sustain".into(), num(0.78)),
                    ("release_ms".into(), num(160.0)),
                ]),
                ..Device::default()
            };
            let amp = Device {
                name: Some("wall_amp".into()),
                kind: "neural_amp".into(),
                model_a: Some("high_gain_wavenet".into()),
                model_b: Some("broken_silicon".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(4.8)),
                    ("morph".into(), num(0.30)),
                    ("route".into(), choice("series")),
                    ("sag".into(), num(0.32)),
                    ("mutate".into(), num(0.04)),
                    ("feedback".into(), num(0.08)),
                    ("cabinet".into(), choice("vintage_4x12")),
                    ("tone".into(), num(0.16)),
                    ("output_db".into(), num(-4.2)),
                    ("mix".into(), num(1.0)),
                ]),
                ..Device::default()
            };
            let mirror = Device {
                name: Some("wall_mirror".into()),
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), num(260.0)),
                    ("sensitivity".into(), num(0.62)),
                    ("antimatter".into(), num(0.28)),
                    ("mix".into(), num(0.28)),
                ]),
                ..Device::default()
            };
            // Rich Midwest Emo upper+lower overtone voicings (Fmaj9 -> Cadd9/E -> Dm11 -> G6add11)
            // fed through Neural Amp so the maj7/9/11 intermodulation sings and growls.
            let notes = "\
0.00  F2  1.80  0.86
0.00  C3  1.80  0.80
0.00  E3  1.80  0.76
0.00  G3  1.80  0.72
0.00  A3  1.80  0.66
2.00  E2  1.85  0.86
2.00  C3  1.85  0.82
2.00  D3  1.85  0.76
2.00  G3  1.85  0.72
4.00  D2  1.80  0.88
4.00  A2  1.80  0.80
4.00  C3  1.80  0.76
4.00  E3  1.80  0.74
4.00  G3  1.80  0.68
6.00  G2  1.85  0.86
6.00  D3  1.85  0.80
6.00  E3  1.85  0.76
6.00  C4  1.85  0.66
8.00  F2  1.80  0.88
8.00  C3  1.80  0.82
8.00  E3  1.80  0.78
8.00  A3  1.80  0.72
10.00 A2  1.85  0.88
10.00 E3  1.85  0.82
10.00 G3  1.85  0.76
10.00 B3  1.85  0.70
12.00 G2  1.80  0.88
12.00 B2  1.80  0.80
12.00 E3  1.80  0.76
12.00 A3  1.80  0.70
14.00 C2  1.85  0.86
14.00 G2  1.85  0.80
14.00 D3  1.85  0.76
14.00 E3  1.85  0.72
"
            .to_owned();
            let track = Track {
                gain_db: -7.5,
                chaos: Some(0.36),
                tide_follow: Some(0.75),
                field_x: Some(0.36),
                field_y: Some(0.42),
                instrument: Some(synth),
                fx: vec![amp, mirror],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(16.0),
                    notes,
                })],
                ..Track::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }
    }
}

/// Slice any registered project sound into an aggressive math-rock / Midwest Emo chopped
/// chord-sampler collage routed through `neural_amp` + `erosion` (`rust`).
pub fn add_chopped_chord_sampler(
    project: &mut Project,
    sound_name: &str,
    sound_duration_s: f64,
) -> Result<String, String> {
    if !project.sounds.contains_key(sound_name) {
        return Err(format!("no sound named {sound_name:?} in project"));
    }
    let dur = sound_duration_s.max(0.25);
    let track_name = unique_track_name(project, &format!("{sound_name}_chop"));
    let num = |v: f64| Setting::Number(v);
    let choice = |s: &str| Setting::Choice(s.into());

    // Asymmetric Midwest Emo / math-rock slice collage (3+3+2 & 5+3 chops, reverse pulls, +7/+12 harmonic lifts)
    const PATTERN: &[(f64, f64, f64, bool, f64, f64)] = &[
        (0.00, 0.75, 0.00, false, 0.0, 0.0),
        (0.75, 0.25, 0.14, false, 0.0, -2.0),
        (1.00, 0.50, 0.05, false, 0.0, 0.5),
        (1.50, 0.50, 0.30, true, 0.0, -1.0),
        (2.00, 0.75, 0.38, false, 0.0, 0.0),
        (2.75, 0.25, 0.54, false, 7.0, -2.0),
        (3.00, 0.90, 0.20, false, 0.0, 1.0),
        (4.00, 0.50, 0.46, false, -5.0, 0.0),
        (4.50, 0.50, 0.10, false, -5.0, -1.5),
        (5.00, 0.75, 0.62, false, 0.0, 0.5),
        (5.75, 0.25, 0.72, true, 12.0, -3.0),
        (6.00, 1.00, 0.24, false, -2.0, 0.0),
        (7.00, 0.45, 0.50, false, 0.0, -1.0),
        (7.50, 0.45, 0.32, true, 0.0, -0.5),
    ];

    let max_offset = (dur - 0.12).max(0.0);
    let mut clips = Vec::with_capacity(PATTERN.len() * 2);
    for bar_pair in 0..2 {
        let base_beat = (bar_pair * 8) as f64;
        for &(start, len, off_frac, reverse, transpose, gain_db) in PATTERN {
            let offset_s = ((off_frac * max_offset) * 1000.0).round() / 1000.0;
            clips.push(Clip::Audio(AudioClip {
                start_beats: base_beat + start,
                length_beats: len,
                sound: sound_name.to_owned(),
                offset_s: offset_s.min(max_offset),
                loop_on: true,
                gain_db,
                fade_in_ms: 4.0,
                fade_out_ms: 8.0,
                reverse,
                transpose_semitones: transpose,
                tempo_fit: false,
            }));
        }
    }

    let amp = Device {
        name: Some("chop_amp".into()),
        kind: "neural_amp".into(),
        model_a: Some("tweed_grit".into()),
        model_b: Some("high_gain_wavenet".into()),
        params: BTreeMap::from([
            ("input_db".into(), num(5.5)),
            ("morph".into(), num(0.48)),
            ("route".into(), choice("parallel")),
            ("sag".into(), num(0.28)),
            ("cabinet".into(), choice("open_1x12")),
            ("tone".into(), num(0.18)),
            ("output_db".into(), num(-3.0)),
            ("mix".into(), num(0.84)),
        ]),
        ..Device::default()
    };
    let rust = Device {
        name: Some("chop_rust".into()),
        kind: "erosion".into(),
        params: BTreeMap::from([
            ("material".into(), choice("rust")),
            ("age".into(), num(0.24)),
            ("exposure".into(), num(0.48)),
            ("mix".into(), num(0.26)),
        ]),
        ..Device::default()
    };

    let track = Track {
        gain_db: -6.0,
        chaos: Some(0.38),
        tide_follow: Some(0.75),
        field_x: Some(0.42),
        field_y: Some(0.36),
        fx: vec![amp, rust],
        clips,
        ..Track::default()
    };
    project.order.push(track_name.clone());
    project.tracks.insert(track_name.clone(), track);
    Ok(track_name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PercEnsembleStyle {
    /// Layered Indian sacred ensemble: Tabla Bayan (heel-bend Ge), Tabla Dayan (Syahi Na/Tin/Tun),
    /// Ghatam, Mridangam, Dhol + autonomous Tala Kala + Tape Console warmth + Field Cross-Warp!
    IndianSacredEnsemble,
    /// Radically transforming 6-neuron Echo-State percussion swarm: NeuralRitual kit + Kala
    /// mycelium/swarm + Mirror antimatter + Erosion moss + continuous Field Cross-Warp!
    TransformingNeuralSwarm,
    /// Full Western acoustic studio kit (kick, snare, brush snare, hats, toms, ride bell,
    /// tambourine, splash, cowbell, shaker) + organic Kala wood/skin room counterpoint!
    WesternStudioKit,
    /// Otherworldly "never-existed" alien percussion shots (LiquidMercuryDrop, GlassImplosion,
    /// NeuralCymbalFold, SubQuakePulse, QuantumRimFracture, BreathGongHalo) + Kala obsidian!
    AlienShotEnsemble,
}

/// Add a 2-track layered revolutionary Indian / Neural-Organic percussion ensemble wired together
/// with a live STFT Field Cross-Warp link!
pub fn add_neural_percussion_ensemble(
    project: &mut Project,
    style: PercEnsembleStyle,
) -> (String, String) {
    use crate::project::WarpLink;
    let num = |v: f64| Setting::Number(v);
    let choice = |s: &str| Setting::Choice(s.into());

    match style {
        PercEnsembleStyle::IndianSacredEnsemble => {
            let kit_name = unique_track_name(project, "indian_tabla");
            let kala_name = unique_track_name(project, "sacred_kala");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("indian_sacred")),
                    ("punch".into(), num(0.74)),
                    ("tone".into(), num(0.06)),
                    ("room".into(), num(0.36)),
                    ("taiko_depth".into(), num(0.72)),
                    ("neural_morph".into(), num(0.58)),
                ]),
                ..Device::default()
            };
            let warm_amp = Device {
                name: Some("tabla_tape".into()),
                kind: "neural_amp".into(),
                model_a: Some("tape_console".into()),
                model_b: Some("boutique_tube".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(2.2)),
                    ("morph".into(), num(0.28)),
                    ("cabinet".into(), choice("off")),
                    ("output_db".into(), num(-1.0)),
                    ("mix".into(), num(0.42)),
                ]),
                ..Device::default()
            };
            // Expressive 16-beat Teental / Rupak inspired Tabla Bayan + Dayan + Ghatam + Mridangam groove!
            let notes = "\
0.00  58  0.45  0.92
0.00  60  0.30  0.76
0.50  63  0.25  0.64
1.00  60  0.30  0.80
1.50  66  0.22  0.60
2.00  58  0.45  0.86
2.00  64  0.32  0.78
2.75  62  0.35  0.82
3.25  67  0.25  0.62
3.50  60  0.25  0.74
4.00  65  0.45  0.90
4.50  63  0.25  0.68
5.00  60  0.30  0.84
5.50  62  0.30  0.72
6.00  58  0.45  0.88
6.50  64  0.30  0.80
7.00  60  0.25  0.86
7.50  67  0.25  0.70
";
            let kit_track = Track {
                gain_db: -5.5,
                chaos: Some(0.30),
                tide_follow: Some(0.55),
                field_x: Some(0.26),
                field_y: Some(0.72),
                field_orbit: 0.18,
                instrument: Some(kit),
                fx: vec![warm_amp],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(8.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("cycle")),
                    ("matter".into(), choice("tabla")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.44)),
                    ("tension".into(), num(0.38)),
                    ("alive".into(), num(0.58)),
                ]),
                ..Device::default()
            };
            let grav = Device {
                name: Some("tala_orbit".into()),
                kind: "gravity".into(),
                params: BTreeMap::from([
                    ("mass".into(), num(0.45)),
                    ("orbit".into(), num(0.52)),
                    ("mix".into(), num(0.30)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -9.5,
                chaos: Some(0.50),
                tide_follow: Some(0.60),
                field_x: Some(0.42),
                field_y: Some(0.64),
                field_orbit: 0.26,
                instrument: Some(kala),
                fx: vec![grav],
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.42);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.42,
                cadence_warp: 0.50,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
        PercEnsembleStyle::TransformingNeuralSwarm => {
            let kit_name = unique_track_name(project, "neural_perc");
            let kala_name = unique_track_name(project, "swarm_kala");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("neural_ritual")),
                    ("punch".into(), num(0.80)),
                    ("room".into(), num(0.38)),
                    ("neural_morph".into(), num(0.88)),
                ]),
                ..Device::default()
            };
            let mirror = Device {
                name: Some("perc_mirror".into()),
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), num(210.0)),
                    ("sensitivity".into(), num(0.64)),
                    ("antimatter".into(), num(0.24)),
                    ("mix".into(), num(0.24)),
                ]),
                ..Device::default()
            };
            let notes = "\
0.00  36  0.30  0.90
0.50  63  0.22  0.66
1.00  38  0.25  0.80
1.25  60  0.20  0.70
1.75  58  0.35  0.82
2.50  66  0.22  0.64
3.00  38  0.28  0.86
3.50  74  0.50  0.84
3.75  67  0.20  0.62
";
            let kit_track = Track {
                gain_db: -5.8,
                chaos: Some(0.42),
                tide_follow: Some(0.75),
                field_x: Some(0.22),
                field_y: Some(0.74),
                field_orbit: 0.28,
                instrument: Some(kit),
                fx: vec![mirror],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(4.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("mycelium")),
                    ("matter".into(), choice("obsidian")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.52)),
                    ("tension".into(), num(0.54)),
                    ("alive".into(), num(0.76)),
                ]),
                ..Device::default()
            };
            let moss = Device {
                name: Some("swarm_moss".into()),
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), choice("moss")),
                    ("age".into(), num(0.36)),
                    ("mix".into(), num(0.28)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -9.0,
                chaos: Some(0.64),
                tide_follow: Some(-0.65),
                field_x: Some(0.44),
                field_y: Some(0.62),
                field_orbit: 0.38,
                instrument: Some(kala),
                fx: vec![moss],
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.52);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.56,
                cadence_warp: 0.48,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
        PercEnsembleStyle::WesternStudioKit => {
            let kit_name = unique_track_name(project, "western_studio_kit");
            let kala_name = unique_track_name(project, "studio_perc_bed");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("midwest_emo")),
                    ("punch".into(), num(0.76)),
                    ("room".into(), num(0.40)),
                    ("neural_morph".into(), num(0.32)),
                ]),
                ..Device::default()
            };
            let notes = "\
0.00  36  0.30  0.90
0.50  42  0.18  0.58
1.00  40  0.24  0.72
1.50  54  0.18  0.56
2.00  38  0.30  0.86
2.50  44  0.16  0.58
3.00  53  0.24  0.62
3.50  57  0.18  0.54
4.00  36  0.30  0.92
4.50  55  0.26  0.60
5.00  45  0.26  0.74
5.50  56  0.20  0.58
6.00  38  0.32  0.88
6.50  50  0.26  0.72
7.00  48  0.26  0.70
7.50  52  0.34  0.68
";
            let kit_track = Track {
                gain_db: -6.0,
                chaos: Some(0.18),
                field_x: Some(0.24),
                field_y: Some(0.78),
                instrument: Some(kit),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(8.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("weave")),
                    ("matter".into(), choice("wood")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.36)),
                    ("tension".into(), num(0.46)),
                    ("alive".into(), num(0.55)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -10.5,
                chaos: Some(0.24),
                field_x: Some(0.36),
                field_y: Some(0.74),
                instrument: Some(kala),
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.32);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.28,
                cadence_warp: 0.36,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
        PercEnsembleStyle::AlienShotEnsemble => {
            let kit_name = unique_track_name(project, "alien_perc_shots");
            let kala_name = unique_track_name(project, "alien_obsidian_kala");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("psy_shpongle")),
                    ("punch".into(), num(0.78)),
                    ("room".into(), num(0.48)),
                    ("neural_morph".into(), num(0.86)),
                ]),
                ..Device::default()
            };
            let notes = "\
0.00  71  0.42  0.90
0.75  68  0.34  0.74
1.50  72  0.28  0.78
2.00  69  0.40  0.84
3.00  70  0.50  0.76
4.00  73  1.60  0.88
5.50  68  0.34  0.76
6.50  72  0.28  0.80
7.00  69  0.38  0.82
";
            let kit_track = Track {
                gain_db: -6.2,
                chaos: Some(0.46),
                tide_follow: Some(0.72),
                field_x: Some(0.72),
                field_y: Some(0.68),
                field_orbit: 0.36,
                instrument: Some(kit),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(8.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("mycelium")),
                    ("matter".into(), choice("obsidian")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.44)),
                    ("tension".into(), num(0.58)),
                    ("alive".into(), num(0.82)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -9.4,
                chaos: Some(0.58),
                field_x: Some(0.60),
                field_y: Some(0.62),
                field_orbit: 0.42,
                instrument: Some(kala),
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.54);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.58,
                cadence_warp: 0.46,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Sound;

    #[test]
    fn midwest_emo_rigs_and_chopped_sampler_produce_valid_projects() {
        let mut p = Project::default();
        p.sounds.insert(
            "chord".into(),
            Sound {
                file: "sounds/chord.wav".into(),
                ..Sound::default()
            },
        );
        let a = add_emo_rig(&mut p, EmoRigStyle::MidwestEmoWall);
        let b = add_emo_rig(&mut p, EmoRigStyle::FacgceTwinkle);
        let c = add_emo_rig(&mut p, EmoRigStyle::AnalogOvertoneNeural);
        let d = add_chopped_chord_sampler(&mut p, "chord", 4.0).unwrap();
        assert_eq!(p.order, vec![a, b, c, d]);
        let toml = p.to_text().expect("valid TOML");
        let parsed = Project::parse(&toml).expect("round-trip parse");
        assert_eq!(parsed.tracks.len(), 4);
    }
}
