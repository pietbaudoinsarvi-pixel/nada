use crate::devices::specs;
use std::fmt::Write;

/// A self-contained editing reference, including the same parameter rows used by DSP.
pub fn describe() -> String {
    let mut out = r#"NADA PROJECT REFERENCE

Edit project.toml as one TOML document. A commit validates the entire candidate and saves one revision. Core commits preserve comments and spelling. Project::to_text writes canonical TOML in stable order. An unknown field is an error. Timeline fields ending in _beats use quarter-note beats. Beat zero is the first sample. Beat positions round to the nearest frame at 48000 Hz.

ROOT
tempo_bpm = 120.0       # 1..999
time_signature = [4, 4] # numerator 1..255, denominator a power of two in 1..128
key = ""                # free text, e.g. "D minor", for musical context
# journey_key = "1a" # optional learning journey identity, 1a through 7b
# story = "A quiet return" # optional text about the piece
light = 1.0             # 0..1 night to day. Night dims surface tracks and keeps deep anchors.
alive = 0.0             # 0..1 living loops: each loop repeat after the first breathes a little differently
warp = 0.0              # optional 0..1 audio-reactive neural-attractor Structure ↔ Chaos warp (0 = off)
warp_bars = 16.0        # optional 1..256 bars per primary Structure ↔ Chaos warp cycle
field_gravity = 0.0     # optional 0..1 proximity magnetism in the 2D Field view (nearby tracks warp into each other)
# Optional [[tide]] array: global Order (0.0 grounded) ↔ Chaos (1.0 Nada Shesha) fluctuation wave
# Each entry: beat >= 0, value in 0..1, optional snap = true for a sharp threshold jump on that beat.
# Optional [[links]] array: cross-track STFT spectral sound-warp & cadence/pause gravity links
# Each entry: from = "TRACK_A", to = "TRACK_B", sound_warp = 0..1, cadence_warp = 0..1, bidirectional = false|true.
order = []              # every track name exactly once, in playback/display order
return_order = []       # optional display order, every return once or alphabetical when empty
sounds, tracks and returns are tables keyed by unique names within each table. Names use ASCII letters, digits, _ and -. master is a single bus table. An empty project may omit every root field. Unless marked required, a collection defaults to empty, an optional field to absent, and a knob to its listed default.

TUNING AND GROUND TONE
Optional chant_school selects "kauthuma_noord", "kauthuma_zuid" (default for ornamented notes), or "jaiminiya".
Optional tuning selects "12tet" (default), "22_shruti" (directional pure tuning), or "just_5" (fixed pure tuning). The project key supplies the tonic, defaulting to D. Optional ascent (0..1) chooses a resonance level. Optional raga overrides that level's profile: "bhairav", "malkauns", "bhimpalasi", "desh", "yaman", "marwa", or "bhoopali".
Optional [tanpura] holds ground-tone settings: enabled (boolean, default false), string ("sa_pa", "sa_ma", "sa_ni", inferred from the profile if omitted), jawari (0..1 bridge brightness), and level_db (-60..6). A tanpura instrument track carries the drone in an arrangement.

PLAN
Optional [plan] records the musician's Guide: understood, summary, optional agreed key and tempo_bpm (20..300), optional chords, and optional focus (a step id). Each [[plan.steps]] needs a distinct nonempty id, title, task and workform (chords, sound, groove, voice, arrangement, field, paint, master or custom). A step can have a recorded choice or skipped = true. Use one or more steps in musical order.
Optional [[plan.roles]] records the musical parts. Each role has a unique id (ASCII letters, digits, _ and -), a display name, a job in musical terms, and optionally track = "NAME" to link to a project track. A step can set role to the id of a part in the same plan.

SOUNDS
[sounds.NAME] needs file = "sounds/pluck.wav". Use a path under the project folder with / separators and no . or .. components. Symlinks must resolve inside the project. Mono/stereo integer PCM (8, 16, 24, 32 bit) or 32-bit float WAV, resampled on load. Optional string fields are prompt, provider, model, date and key. Optional root_note is MIDI 0..127 (playback default 60). Optional source_tempo_bpm is 1..999. Tempo fit reads source_tempo_bpm.
Microphone sounds stay local by default, including legacy sounds/take-*.wav. Only the musician can grant cloud use by setting share_microphone = true in the saved project.

SECTIONS
[sections.NAME] marks a named range such as verse or chorus. Set start_beats >= 0 and length_beats > 0 within the timeline, and optionally key = "F minor". Omit key to inherit the project key. Where ranges overlap, the latest starting section applies, with equal starts resolved by alphabetical last name.

TRACKS AND CLIPS
Optional [tracks.NAME.roll_accent] links a split roll lane to source_track. Its clips hold accents at their arrangement positions. Regenerating a roll reuses the source track’s lane and effects.
The project listen_mode accepts "koptelefoon" (default) or "speakers". Optional [tracks.NAME.space] holds angle_deg, height_deg, distance_m, orbit and doppler. Omit the table for ordinary pan and depth. Automate individual coordinates with "space.angle_deg", "space.height_deg", "space.distance_m", "space.orbit" or "space.doppler".

[tracks.NAME] accepts gain_db, pan, mute, solo, depth (optional 0..1, surface to darker and quieter; depths of 0.45 and above retain their level at night), chaos (optional 0..1 base world position), tide_follow (optional -1..1 blend toward project [[tide]]/warp; negative values counter-warp Chaos ↔ Order inversely), field_x (0..1 Structure↔Chaos position in Field), field_y (0..1 Ground↔Ether position in Field), field_orbit (0..1 autonomous orbital drift in Field), shruti_follow (optional 0..1 strength of active pure tuning, defaults to 0 for kit, drums, kala and the four independently tuned bowl instruments, otherwise 1; set 0 for explicitly tuned parts), instrument, clips, fx, sends, automation. Static mute and solo are TOML booleans. Other mixer controls are numbers. Omit instrument for an audio-only track. Clips can overlap and are mixed. Each [[tracks.NAME.clips]] needs kind, start_beats >= 0 and length_beats > 0. Clips and notes must span at least one frame after rounding. The end must fit below 2^53 frames.
  kind = "audio" needs sound = "NAME". Optional offset_s skips source seconds (nearest frame, must be inside the WAV), reverse plays that remaining region backwards, and loop_on repeats it to fill length_beats. gain_db (-96..24), fade_in_ms and fade_out_ms (0..600000) shape the audible region, with linear fades to/from zero. transpose_semitones (-48..48) raises or lowers pitch. tempo_fit uses source_tempo_bpm / tempo_bpm as a duration multiplier. Tempo fitting preserves pitch, and transposing preserves the resulting length. Optional audio clip numbers default to zero and booleans to false.
  kind = "notes" needs an instrument and notes as a multiline TOML string. Each nonblank line contains four whitespace-separated fields and an optional ornament:
    start_beats pitch length_beats velocity [ornament]
  Examples of the final field: ~karsana:-182,-386 (one to three cumulative descending cent offsets), ~kampa:24, ~prenkha:+204, ~vinata:-70. Pitched instruments follow the continuous contour. Bansuri also shapes the air jet and Chimera shapes the vowel formants.
  Note starts are relative to the clip. Optional loop_beats repeats the pattern up to the clip end (last gate is trimmed). With root alive > 0, every repeat after the first shifts each note by up to 10 ms, 9% velocity and 7 cents times alive, and looped audio clips sway up to 0.12 pan and 1.2 dB times alive. Aligned kick and Sub-808 loops with the same period share their timing shift. The shifts are deterministic, never repeat, and leave the first pass exact; alive = 0 repeats identically. Notes must have positive length and fit within loop_beats, or length_beats if omitted. A loop period spans at least one frame. Releases may ring past the clip. Pitch is MIDI 0..127 or a name with optional # or b and an octave (C4 = 60, Db4 = 61), plus an optional continuous cent detune suffix +/-Nc in -1200..1200 (e.g. D4+35c, A4-50c, 60+18.5c) for free microtonal pitch. Velocity is 0..1.

DEVICES AND ROUTING
[tracks.NAME.instrument] needs kind = "sampler", "drums", "texture", "synth", "chimera", "kala", "guitar", "bansuri", "kit", "sub808", "scanned", "tanpura", "kielwater", "kantelglas", "mondzijde" or "na_je_hand". Sampler and texture also need sound = "NAME". In [tracks.NAME.instrument.params], set any knob listed for that kind.
Chimera plays the timbre between four corners of an XY pad (A top left, B top right, C bottom left, D bottom right); morph_x and morph_y place the point between them. Optional corners = ["A", "B", "C", "D"] lists exactly four entries, each a sound name from [sounds] (its harmonics, noise and attack are analysed) or one of the archetypes bowed_glass, throat_choir, bronze_reed, sub_organ, plucked_membrane, vapor_brass, ice_marimba, electric_bow, midwest_guitar, bansuri_flute, lovers_pad, imagine_saw, sadness_piano, breath_voice, shamisen_pluck. A sound name wins over an archetype of the same name. Omitted corners default to ["bowed_glass", "throat_choir", "plucked_membrane", "vapor_brass"].
Sub808 plays a single sine bass one octave below written pitch (MIDI 36 sounds C1). Overlap notes to slide with glide_ms. Punch sets the falling attack, grit adds asymmetric harmonics and release_ms sets the tail. Kit kicks dip the bass briefly. The kit clip knob controls peak rounding. Kala tegenstem sets the pulse in cycles per beat: vrij (free Hz), 1/4, 3/8 (three pulses across two bars), or 3/2.

Guitar is a physical-modeled plucked string & Midwest Emo chord engine with style = midwest_emo (clean FACGCE chime), shamisen (Japanese bachi snap + sawari buzz), warm_bass, or emo_drive (aggressive overdriven post-hardcore / Midwest Emo Telecaster bite); voicing expands any note into rich open-tuning chord voicings (single, facgce_maj9, daeac_add9, emo_m11, biting maj7/min2 cluster_bite, or sub+overtone overtone_wall) with alternating down/up strum_ms pick rake and pre-amp grit ready to slam into neural_amp. Bansuri is an expressive Indian bamboo flute / Japanese shakuhachi with true legato meend pitch-glides on overlapping notes, breath chiff, overblow and delayed vibrato. Kit is a built-in multi-world, Western studio, Indian sacred, and neural-organic percussion engine (style = midwest_emo, imagine_lovers, naruto_taiko, indian_sacred, neural_ritual, psy_shpongle, nacht_808, fluister_groove, metaal_en_glas; neural_morph = 0..1 engages the 6-neuron Echo-State reservoir so hits evolve organically) on full Western GM pitches (36 kick, 37 rim, 38 snare, 39 clap, 40 brush snare, 42 closed hat, 44 pedal hat, 46 open hat, 41/45/48/50 toms, 49/52 crash, 51 ride, 53 ride bell, 54 tambourine, 55 splash, 56 cowbell, 57 shaker; 50/52/56 become O-Daiko/Shime-Daiko/Hyoshigi in naruto_taiko) plus always-available Indian hits (58/59 Tabla Bayan heel-bend Ge, 60/61 Tabla Dayan Syahi Na/Tin, 62 Tabla Dayan Tun, 63 Ghatam clay pot, 64 Mridangam, 65 Dhol, 66 Kanjira, 67 Ghungroo/Manjira), 6 original otherworldly percussion shots (68 LiquidMercuryDrop, 69 GlassImplosion, 70 NeuralCymbalFold, 71 SubQuakePulse, 72 QuantumRimFracture, 73 BreathGongHalo), and universal Japanese hits (74 O-Daiko, 75 Shime-Daiko, 76 Hyoshigi). Kala is a percussion pool of six nodes that plays by itself while the transport runs (autonomous) and answers notes: each MIDI key strikes node pitch % 6 at its own pitch. law picks the time: cycle (a tala with a strong sam and an open khali that tihai cadences resolve onto), weave (two interlocking lanes, 3 against 2 tightening toward 5 against 4 with tension), drop (bouncing stones that accelerate past 20 Hz into a pitched veil), swarm (coupled nodes that flock in and out of sync), mycelium (signals that travel between nodes and slow time where they arrive). matter picks the struck material. Autonomous strikes stop when an offline render reaches the last clip end, so tails decay. For sampler, start < end; when loop_on = true keep start <= loop_start < loop_end <= end, including during automation. Drums map decimal MIDI numbers in [tracks.NAME.instrument.pads."36"] with required sound and optional pad knobs; each note must use a mapped pad.
[[tracks.NAME.fx]] needs name = "NAME" (unique within this chain, same name alphabet) and kind = an effect type. Put its knobs in params = { ... } within that entry. Insert effects process in listed order. Set bypass = true on an effect to skip it while keeping its settings and automation. A compressor may set sidechain = "TRACK" beside kind to detect that track before inserts, gain, mute or solo. Omit it for the compressor’s own input. Symbiosis takes sidechain = "TRACK" the same way as its ecological partner; without one it lives with a delayed echo of its own input. Bridge uses the same optional sidechain to bend its contact gap with a partner’s audio.
neural_amp runs two amp models: optional model_a and model_b beside kind (defaults "boutique_tube" and "tweed_grit"). Each is a stock rig (boutique_tube, tweed_grit, high_gain_wavenet, tape_console, sub_fuzz, broken_silicon) or a .nam capture by file name or stem, found in the project's rigs/ folder, the project folder or ~/.config/nada/rigs/. morph blends A into B. The mixer follows inserts. Pan is stereo balance: center preserves level and either extreme silences the opposite channel. [tracks.NAME.sends] maps return names to gain in dB, e.g. hall = -14.0. Sends follow the track mixer. Omit a send to disconnect it.
[returns.NAME] accepts gain_db, pan, mute, solo, fx and automation. The managed return [returns.kamerband] also accepts room_feel (hout, zaal, mist, gramageya, aranyageya). The dry tracks and processed returns feed [master], with the same fields except solo must stay false. Muted tracks silence dry output and sends. Track solos isolate source tracks. A solo return suppresses dry tracks and other returns. A single-track render isolates the chosen source, honors mute, and includes its sends and the master. Default render duration is the last clip end plus two seconds for tails; an empty arrangement has zero frames. Set an explicit end for longer tails.

AUTOMATION
[tracks.NAME.automation], [returns.NAME.automation] and [master.automation] hold lanes. Each key is one target string. Quote dotted keys. A lane needs one or more [absolute_beat, value] pairs in strictly increasing nonnegative beat order, on distinct frames. Values obey the knob range. The static knob value holds until the first point, the final value holds afterward. Continuous values interpolate linearly between points. Switches, modes and other integer knobs step at points. Use the same words and booleans as the static knobs. Switches also accept 0 or 1. Valid targets:
  "gain_db", "pan", "mute", "solo" (solo on tracks/returns only)
  "space.KNOB" (tracks only, active while the track has a space table)
  "instrument.KNOB", "instrument.pads.MIDI.KNOB" (mapped drum pad)
  "fx.NAME.KNOB" (effect name in this chain)
  "sends.RETURN.gain_db" (the track must already send to RETURN)
Buses support only their own mixer and insert targets.

COMPLETE SYNTH EXAMPLE
tempo_bpm = 112
key = "D minor"
order = ["riff"]
[tracks.riff]
gain_db = -8
[tracks.riff.instrument]
kind = "synth"
params = { cutoff_hz = 1200 }
[[tracks.riff.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = '''
0 D3 1 0.8
2 A3 1.5 0.65
'''
[[tracks.riff.fx]]
name = "echo"
kind = "delay"
params = { mix = 0.2 }
[tracks.riff.sends]
hall = -14
[returns.hall]
[[returns.hall.fx]]
name = "reverb"
kind = "reverb"
params = { mix = 1 }
[tracks.riff.automation]
"instrument.cutoff_hz" = [[0, 1200], [4, 2500]]
"fx.echo.mix" = [[2, 0.2], [4, 0.4]]
[[master.fx]]
name = "limiter"
kind = "limiter"

KNOB TABLES
Ranges include both ends. Brackets give defaults. Times are in ms unless marked otherwise.
"#.to_string();
    for s in specs() {
        writeln!(
            out,
            "\n{} ({})",
            s.name,
            if s.is_instrument() {
                "instrument"
            } else if s.is_effect() {
                "effect"
            } else {
                "routing"
            }
        )
        .unwrap();
        for p in s.params {
            use crate::devices::Control;
            let values = match p.control {
                Control::Choice(words) => {
                    format!("{} [{}]", words.join("|"), words[p.default as usize])
                }
                Control::Switch => format!("false|true [{}]", p.default != 0.),
                _ => format!(
                    "{}..{} {}{} [{}]",
                    p.min,
                    p.max,
                    p.unit,
                    if p.control == Control::Stepped {
                        " integer"
                    } else {
                        ""
                    },
                    p.default
                ),
            };
            writeln!(out, "  {}  {}  {}", p.name, values, p.description).unwrap();
        }
    }
    out
}
