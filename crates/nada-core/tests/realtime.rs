//! Count allocator calls on the rendering thread, including at note-on and clip
//! boundaries. Other test-harness threads and off-thread preparation are excluded.
use nada_core::{Engine, PROJECT_FILE, Project};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    path::Path,
};

thread_local! {
    static CALLS: Cell<Option<usize>> = const { Cell::new(None) };
    static DEALLOCS: Cell<usize> = const { Cell::new(0) };
}
struct Counting;
fn count(dealloc: bool) {
    CALLS.with(|n| {
        if let Some(v) = n.get() {
            n.set(Some(v + 1));
            if dealloc {
                DEALLOCS.set(DEALLOCS.get() + 1);
            }
        }
    });
}

// SAFETY: every allocation and deallocation is delegated unchanged to System.
// The counter lives in const-initialized thread-local storage and never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(false);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(true);
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn prepared_renderer_neither_allocates_nor_frees_across_entire_arrangement() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
    let text = std::fs::read_to_string(dir.join(PROJECT_FILE)).unwrap();
    let text = text.replace("tempo_bpm = 100", "tempo_bpm = 120").replace(
        "sound = \"reed\"\n\n[returns.room]",
        "sound = \"reed\"\ntempo_fit = true\ntranspose_semitones = -12\n\n[returns.room]",
    );
    let p = Project::parse(&text).unwrap();
    let mut engine = Engine::prepare(&p, &dir, None).unwrap();
    let mut block = [[0.; 2]; 251];
    CALLS.set(Some(0));
    while engine.position() < engine.duration() {
        engine.render(&mut block);
    }
    let calls = CALLS.replace(None);
    assert_eq!(calls, Some(0));
}

fn keys(tempo: f64, gain: f64) -> Engine {
    let text = format!(
        "tempo_bpm={tempo}\norder=['keys']\n[tracks.keys]\ngain_db={gain}\n[tracks.keys.instrument]\nkind='synth'\nparams={{attack_ms=0,release_ms=3}}\n[[tracks.keys.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='0 D3 0.5 0.7'\n[tracks.keys.automation]\npan=[[0.3,-1],[0.4,1]]"
    );
    Engine::prepare(&Project::parse(&text).unwrap(), Path::new("."), None).unwrap()
}
fn callback(null: &mut nada_core::live::NullOutput, out: &mut [[f32; 2]]) {
    CALLS.set(Some(0));
    null.render(out);
    assert_eq!(
        CALLS.replace(None),
        Some(0),
        "callback allocated or freed memory"
    );
}

#[test]
fn prepared_beds_loop_at_full_level_and_crossfade_through_zero() {
    let engine = Engine::prepare(&Project::default(), Path::new("."), None).unwrap();
    let (mut live, mut output) = nada_core::live::Live::null(engine);
    let mut attack = vec![[0.; 2]; nada_core::SAMPLE_RATE as usize * 3 / 2 + 800];
    live.audition_prepared_loop(vec![[0.4; 2]; 511].into())
        .unwrap();
    callback(&mut output, &mut attack);
    assert!(attack[0][0].abs() < 1e-4);
    assert!(attack[attack.len() - 600..].iter().all(|f| f[0] > 0.19));
    let mut change = vec![[0.; 2]; nada_core::SAMPLE_RATE as usize / 5 + 1000];
    live.audition_prepared_loop(vec![[-0.4; 2]; 517].into())
        .unwrap();
    callback(&mut output, &mut change);
    assert!(change[0][0] > 0.19);
    assert!(change.last().unwrap()[0] < -0.19);
    assert!(change.iter().any(|f| f[0].abs() < 0.0001));
    assert!(
        change
            .windows(2)
            .all(|pair| (pair[1][0] - pair[0][0]).abs() < 0.001)
    );
    let mut block = [[0.; 2]; 256];
    for i in 0..12 {
        live.audition_prepared_loop(vec![[0.03 * i as f32; 2]; 507].into())
            .unwrap();
        callback(&mut output, &mut block);
    }
    live.panic().unwrap();
    callback(&mut output, &mut block);
    assert!(block[192..].iter().all(|f| *f == [0.; 2]));
}

#[test]
fn transport_cuts_repeating_auditions_and_ignores_new_ones_while_running() {
    let engine = Engine::prepare(&Project::default(), Path::new("."), None).unwrap();
    let (mut live, mut output) = nada_core::live::Live::null(engine);
    let mut block = [[0.0; 2]; 1024];
    let sound = std::sync::Arc::from(vec![[0.4; 2]; 1024]);
    live.audition_loop(std::sync::Arc::clone(&sound)).unwrap();
    callback(&mut output, &mut block);
    assert!(level(&block) > 0.1);

    live.play().unwrap();
    callback(&mut output, &mut block);
    assert_eq!(level(&block[480..]), 0.0);
    live.audition_loop(sound).unwrap();
    callback(&mut output, &mut block);
    assert_eq!(level(&block), 0.0);
}

#[test]
fn panic_stops_audio_allocation_free_even_with_a_saturated_command_queue() {
    let (mut live, mut output) = nada_core::live::Live::null(keys(120.0, 0.0));
    let mut block = [[0.0; 2]; 1024];
    live.play().unwrap();
    callback(&mut output, &mut block);
    assert!(level(&block) > 0.01);

    live.audition_loop(vec![[0.4; 2]; 1024].into()).unwrap();
    for _ in 1..256 {
        live.play().unwrap();
    }
    assert!(live.play().is_err());
    live.panic().unwrap();
    let pos = live.position();
    callback(&mut output, &mut block);
    assert_eq!(live.position(), pos);
    assert_eq!(level(&block), 0.0);

    live.play().unwrap();
    callback(&mut output, &mut block);
    assert!(live.position() > pos);
}
fn level(wave: &[[f32; 2]]) -> f32 {
    wave.iter().flatten().map(|x| x.abs()).fold(0., f32::max)
}

#[test]
fn bridge_sidechain_and_chimera_faces_render_without_allocator_calls() {
    let project = Project::parse(
        r#"
order = ["wood", "voice"]
[tracks.wood]
depth = 0.2
[tracks.wood.instrument]
kind = "synth"
[[tracks.wood.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 A3 .33 .8"
[[tracks.wood.fx]]
name = "contact"
kind = "bridge"
sidechain = "voice"
[tracks.wood.automation]
"fx.contact.pitch_hz" = [[0.0, 220.0], [0.5, 300.0]]
[tracks.voice.instrument]
kind = "chimera"
params = { faces = 8 }
[[tracks.voice.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 A3 .4 .7"
"#,
    )
    .unwrap();
    let mut engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let mut block = [[0.0; 2]; 256];
    let mut peak = 0.0_f32;
    let mut finite = true;
    CALLS.set(Some(0));
    while engine.position() < 30_000 {
        engine.render(&mut block);
        peak = peak.max(level(&block));
        finite &= block.iter().flatten().all(|x| x.is_finite());
    }
    assert_eq!(CALLS.replace(None), Some(0));
    assert!(finite && peak > 0.01);
}

#[test]
fn null_keyboard_meters_and_transport_share_an_allocation_free_callback() {
    use nada_core::live::Live;
    let (mut live, mut null) = Live::null(keys(120., 0.));
    let mut frames = [[0.; 2]; 512];
    callback(&mut null, &mut frames);
    assert_eq!(level(&frames), 0.);
    live.note_on("keys", 64, 0.9).unwrap();
    callback(&mut null, &mut frames);
    assert!(level(&frames) > 0.05);
    assert_eq!(live.position(), 0);
    assert_eq!(live.take_peak(None).unwrap(), [level(&frames); 2]);
    assert_eq!(live.take_peak(Some("keys")).unwrap(), [level(&frames); 2]);
    assert_eq!(live.take_peak(None).unwrap(), [0.; 2]);
    live.swap(keys(120., -3.)).unwrap();
    callback(&mut null, &mut frames);
    callback(&mut null, &mut frames);
    assert!(
        level(&frames) > 0.03,
        "a held key survives the project swap"
    );
    live.note_off("keys", 64).unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(level(&frames[145..]), 0.);
    live.seek(7200).unwrap();
    live.loop_range(Some(7200..7500)).unwrap();
    live.play().unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(live.position(), 7412);
    assert!(level(&frames) > 0.03);
    live.stop().unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(live.position(), 7412);
    assert_eq!(level(&frames[240..]), 0.);
    live.loop_range(None).unwrap();
    live.seek(18000).unwrap();
    live.play().unwrap();
    live.note_on("keys", 69, 1.).unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(live.position(), 18512);
    assert!(level(&frames) > 0.03);
    assert!(
        frames[240..].iter().all(|f| f[0] == 0.),
        "held pan automation follows the seek"
    );
    live.note_off("keys", 69).unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(level(&frames[145..]), 0.);
    assert!(live.note_on("absent", 60, 1.).is_err());
    assert!(live.note_on("keys", 128, 1.).is_err());
}

#[test]
fn tempo_edit_preserves_beat_and_the_phase_of_a_held_note() {
    let mut first = keys(120., 0.);
    let mut reference = [[0.; 2]; 1500];
    first.render(&mut reference);
    let (mut live, mut null) = nada_core::live::Live::null(keys(120., 0.));
    live.play().unwrap();
    let mut intro = [[0.; 2]; 600];
    callback(&mut null, &mut intro);
    live.swap(keys(240., -18.)).unwrap();
    let mut result = [[0.; 2]; 800];
    callback(&mut null, &mut result);
    assert_eq!(live.position(), 1100);
    assert!((result[0][0] - intro[599][0]).abs() < 1e-7);
    let gain = 10f32.powf(-18. / 20.);
    for (n, f) in result.iter().enumerate().skip(240) {
        for (actual, before) in f.iter().zip(reference[600 + n]) {
            assert!((before * gain - actual).abs() < 1e-6, "frame {n}");
        }
    }
}

#[test]
fn named_null_output_runs_without_a_system_device() {
    let mut live = nada_core::live::Live::open(keys(120., 0.), Some("null")).unwrap();
    live.play().unwrap();
    let begin = std::time::Instant::now();
    while live.position() == 0 && begin.elapsed() < std::time::Duration::from_secs(1) {
        std::thread::yield_now();
    }
    assert!(live.position() > 0);
    live.check().unwrap();
}

#[test]
fn stopping_and_changing_tempo_at_the_loop_boundary_preserves_its_first_beat() {
    let (mut live, mut null) = nada_core::live::Live::null(keys(120., 0.));
    live.seek(500).unwrap();
    live.loop_range(Some(200..600)).unwrap();
    live.play().unwrap();
    callback(&mut null, &mut [[0.; 2]; 100]);
    assert_eq!(live.position(), 200);
    live.stop().unwrap();
    callback(&mut null, &mut [[0.; 2]; 1]);
    assert_eq!(live.position(), 200);
    live.swap_with_history(keys(240., -3.)).unwrap();
    live.play().unwrap();
    callback(&mut null, &mut [[0.; 2]; 30]);
    assert_eq!(live.position(), 130);
    callback(&mut null, &mut [[0.; 2]; 170]);
    assert_eq!(live.position(), 100);
    live.loop_range(Some(80..150)).unwrap();
    live.loop_range(Some(90..150)).unwrap();
    callback(&mut null, &mut [[0.; 2]; 50]);
    assert_eq!(live.position(), 90);
}

#[test]
fn short_loop_wrap_cost_ignores_distant_notes_and_resumes_the_full_schedule() {
    use nada_core::{
        live::Live,
        project::{Clip, NoteClip},
    };
    use std::time::{Duration, Instant};

    let measure = |distant: usize| {
        let mut project = Project::parse(
            "order=['keys']\n[tracks.keys.instrument]\nkind='synth'\nparams={attack_ms=0,release_ms=3}",
        ).unwrap();
        let track = project.tracks.get_mut("keys").unwrap();
        track.clips.push(Clip::Notes(NoteClip {
            length_beats: 1.,
            notes: "0.025 69 .1 .9".into(),
            ..Default::default()
        }));
        if distant != 0 {
            track.clips.push(Clip::Notes(NoteClip {
                start_beats: 32.,
                length_beats: 4.,
                notes: "0 60 .1 .8\n".repeat(distant),
                ..Default::default()
            }));
        }
        let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
        let (mut live, mut stream) = Live::null(engine);
        live.loop_range(Some(0..4)).unwrap();
        live.play().unwrap();
        let mut block = [[0.; 2]; 2048];
        callback(&mut stream, &mut block[..4]);
        let time = (0..3)
            .map(|_| {
                let start = Instant::now();
                callback(&mut stream, &mut block);
                start.elapsed()
            })
            .min()
            .unwrap();
        assert_eq!(live.position(), 0);
        assert_eq!(level(&block), 0.);
        live.loop_range(None).unwrap();
        callback(&mut stream, &mut block);
        assert!(level(&block) > 0.02, "the note after the loop must play");
        time
    };

    let sparse = measure(0);
    let dense = measure(99_999);
    assert!(
        dense < sparse * 6 + Duration::from_millis(4),
        "{dense:?} with distant notes, {sparse:?} without"
    );
}

#[test]
fn dense_140_bpm_loop_wraps_without_heap_calls_or_a_softened_downbeat() {
    let mut notes = String::from("0 C3 1.5 0.6\n1 D5 0.1 0.7\n");
    for step in 0..32 {
        for pitch in ["D4", "F4", "A4", "D5"] {
            notes.push_str(&format!("{} {pitch} 0.07 0.7\n", 1.25 + step as f64 / 8.));
        }
    }
    let project = Project::parse(&format!(
        r#"
tempo_bpm = 140
tuning = "22_shruti"
order = ["beat", "keys"]
[sounds.attack]
file = "attack.wav"
[[tracks.beat.clips]]
kind = "audio"
sound = "attack"
start_beats = 1
length_beats = 0.1
[tracks.keys]
gain_db = -36
[tracks.keys.instrument]
kind = "synth"
[[tracks.keys.clips]]
kind = "notes"
start_beats = 0
length_beats = 6
loop_beats = 5.5
notes = """{notes}"""
"#
    ))
    .unwrap();
    let assets =
        nada_core::Assets::from_recording("attack", "attack.wav", vec![[0.6; 2]; 512].into())
            .unwrap();
    let engine = Engine::with_assets(&project, &assets, None).unwrap();
    let latency = engine.latency_frames();
    let (mut live, mut output) = nada_core::live::Live::null(engine);
    let at = |beat: f64| (beat * 60. * f64::from(nada_core::SAMPLE_RATE) / 140.).round() as u64;
    let range = at(1.)..at(5.);
    let lap = (range.end - range.start) as usize;
    live.seek(range.start).unwrap();
    live.loop_range(Some(range.clone())).unwrap();
    live.play().unwrap();
    let mut rendered = vec![[0.; 2]; 4 * lap + latency + 128];

    DEALLOCS.set(0);
    CALLS.set(Some(0));
    for block in rendered.chunks_mut(251) {
        output.render(block);
    }
    let calls = CALLS.replace(None).unwrap();
    let deallocs = DEALLOCS.get();
    assert_eq!((calls - deallocs, deallocs), (0, 0), "(allocs, deallocs)");
    assert!(rendered.iter().flatten().all(|sample| sample.is_finite()));
    assert_eq!(live.position(), range.start + latency as u64 + 128);
    for wrap in 1..=4 {
        let seam = wrap * lap + latency;
        assert!(rendered[seam - 1][0].abs() < 0.03);
        assert!(rendered[seam][0].abs() < 0.03);
        let downbeat = &rendered[seam + 64..seam + 112];
        assert!(
            downbeat.iter().all(|frame| frame[0] > 0.43),
            "wrap {wrap}: softened downbeat at {seam}, got {:?}",
            downbeat[0]
        );
    }
}

#[test]
fn audition_uses_the_same_output_and_retires_audio_outside_the_callback() {
    use std::sync::Arc;
    let (mut live, mut null) = nada_core::live::Live::null(keys(120., 0.));
    let mut block = [[0.; 2]; 128];
    live.audition(Some(Arc::from(vec![[0.4, -0.8]; 224])))
        .unwrap();
    callback(&mut null, &mut block);
    assert_eq!(block[0], [0.; 2]);
    assert_eq!(block[64], [0.2, -0.4]);
    assert_eq!(live.position(), 0);
    assert_eq!(live.take_peak(None), Some([0.2, 0.4]));
    callback(&mut null, &mut block);
    assert_eq!(block[31], [0.2, -0.4]);
    assert!(block[95][0] < 0.001);
    assert_eq!(block[96], [0.; 2]);
    live.audition(None).unwrap();
    callback(&mut null, &mut block);
    assert!(block.iter().all(|f| *f == [0.; 2]));
    live.check().unwrap();
}

#[test]
fn structural_edit_retains_the_arrangement_note_without_allocating() {
    fn engine(edited: bool, inserted: bool) -> Engine {
        let mut text = String::from(
            "order=['keys']
[tracks.keys.instrument]
kind='synth'
params={wave_a='sine',osc_mix=0}
[[tracks.keys.clips]]
kind='notes'
start_beats=0
length_beats=1
notes='''0 C4 0.5 0.6
",
        );
        if edited {
            text.push_str("0.15 G4 0.2 0.3\n");
        }
        text.push_str(
            "'''
[[tracks.keys.fx]]
name='echo'
kind='delay'
params={sync=false,time_ms=18,mix=0.4}
",
        );
        if inserted {
            text.push_str(
                "[[tracks.keys.fx]]
name='new'
kind='saturation'
params={mix=0}
",
            );
        }
        Engine::prepare(&Project::parse(&text).unwrap(), Path::new("."), None).unwrap()
    }
    let mut reference = [[0.; 2]; 8000];
    engine(true, false).render(&mut reference);
    let (mut live, mut null) = nada_core::live::Live::null(engine(false, false));
    live.play().unwrap();
    let mut actual = [[0.; 2]; 8000];
    callback(&mut null, &mut actual[..1500]);
    live.swap(engine(true, true)).unwrap();
    callback(&mut null, &mut actual[1500..]);
    assert_eq!(&actual[1740..], &reference[1740..]);
    live.check().unwrap();
}

#[test]
fn telemetry_monitor_sustain_and_pitch_bend_are_allocation_free() {
    use nada_core::live::Live;
    let text = r#"
tempo_bpm = 120
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
params = { wave_a = "sine", osc_mix = 0, attack_ms = 0, release_ms = 5, cutoff_hz = 18000 }
[[tracks.lead.fx]]
name = "comp"
kind = "compressor"
params = { threshold_db = -20, ratio = 4, attack_ms = 0.5, release_ms = 40, sc_hp_hz = 0 }
[[master.fx]]
name = "lim"
kind = "limiter"
params = { ceiling_db = -6, release_ms = 40 }
"#;
    let engine = Engine::prepare(&Project::parse(text).unwrap(), Path::new("."), None).unwrap();
    let (mut live, mut null) = Live::null(engine);
    let mut frames = [[0.; 2]; 512];

    // 1. Sustain pedal (CC64) holds a released note until pedal lifts, with zero allocations.
    live.sustain("lead", true).unwrap();
    live.note_on("lead", 69, 1.0).unwrap();
    callback(&mut null, &mut frames);
    live.note_off("lead", 69).unwrap();
    callback(&mut null, &mut frames);
    assert!(
        level(&frames) > 0.05,
        "sustain pedal must hold released note"
    );

    // Telemetry: peak, RMS and compressor GR dB reported lock-free.
    let m = live.take_meter(Some("lead")).unwrap();
    assert!(m.peak[0] > 0.05 && m.rms[0] > 0.01);
    assert!(m.gr_db < -1.0, "expected track GR < -1 dB, got {}", m.gr_db);
    let comp_gr = live.take_effect_gr_db(Some("lead"), "comp").unwrap();
    assert!(comp_gr < -1.0, "expected comp GR < -1 dB, got {comp_gr}");

    // 2. Pitch bend works allocation-free while note is sustained.
    live.pitch_bend("lead", 12.0).unwrap();
    callback(&mut null, &mut frames);
    assert!(level(&frames) > 0.05);

    // Releasing sustain pedal ends the held note.
    live.sustain("lead", false).unwrap();
    callback(&mut null, &mut frames);
    callback(&mut null, &mut frames);
    assert_eq!(level(&frames), 0.0);

    // 3. Live input monitoring passthrough mixes into master allocation-free.
    let mut mon_tx = live.attach_monitor().unwrap();
    live.set_monitor(true);
    live.set_monitor_gain(0.5);
    for _ in 0..512 {
        mon_tx.push([0.4, -0.6]).unwrap();
    }
    callback(&mut null, &mut frames);
    assert!((frames[256][0] - 0.2).abs() < 1e-5);
    assert!((frames[256][1] + 0.3).abs() < 1e-5);
    live.detach_monitor().unwrap();
    callback(&mut null, &mut frames);
    live.check().unwrap();
}

fn neural_fx(edit: &str) -> Engine {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
    let text = include_str!("data/neural_fx.toml").replace("morph_x = 0.3", edit);
    Engine::prepare(&Project::parse(&text).unwrap(), &dir, None).unwrap()
}

#[test]
fn chimera_neural_amp_and_experimental_effects_render_without_allocating() {
    let mut engine = neural_fx("morph_x = 0.3");
    let mut block = [[0.; 2]; 251];
    CALLS.set(Some(0));
    while engine.position() < engine.duration() {
        engine.render(&mut block);
    }
    assert_eq!(CALLS.replace(None), Some(0));
}

#[test]
fn live_chimera_keys_pedal_bend_and_knob_edits_are_allocation_free() {
    use nada_core::live::Live;
    let (mut live, mut null) = Live::null(neural_fx("morph_x = 0.3"));
    let mut frames = [[0.; 2]; 512];
    live.note_on("lead", 62, 0.9).unwrap();
    live.note_on("lead", 65, 0.8).unwrap();
    callback(&mut null, &mut frames);
    callback(&mut null, &mut frames);
    assert!(level(&frames) > 0.01, "chimera answers the keyboard");
    live.sustain("lead", true).unwrap();
    live.note_off("lead", 62).unwrap();
    live.pitch_bend("lead", -2.0).unwrap();
    callback(&mut null, &mut frames);
    // A knob edit keeps the same engine, so the held chord rings on.
    live.swap(neural_fx("morph_x = 0.9")).unwrap();
    callback(&mut null, &mut frames);
    callback(&mut null, &mut frames);
    assert!(
        level(&frames) > 0.01,
        "held chimera notes survive a knob edit"
    );
    live.play().unwrap();
    for _ in 0..40 {
        callback(&mut null, &mut frames);
    }
    live.sustain("lead", false).unwrap();
    live.note_off("lead", 65).unwrap();
    live.stop().unwrap();
    callback(&mut null, &mut frames);
    live.check().unwrap();
}

#[test]
fn remainder_tape_writes_are_allocation_free_and_capture_exact_tail() {
    use nada_core::live::{Live, REMAINDER_CAPACITY};
    let (mut live, mut null) = Live::null(neural_fx("morph_x = 0.3"));
    let mut frames = [[0.; 2]; 1024];

    // Render >4 seconds through the real-time callback (forcing ring wrap-around)
    // while asserting ZERO heap allocations or deallocations on every callback.
    live.loop_range(Some(0..96_000)).unwrap();
    live.play().unwrap();
    let total_blocks = REMAINDER_CAPACITY / frames.len() + 24;
    let mut recent = Vec::new();
    for b in 0..total_blocks {
        if b == total_blocks - 16 {
            live.stop().unwrap();
        }
        callback(&mut null, &mut frames);
        if b + 64 >= total_blocks {
            recent.extend_from_slice(&frames);
        }
    }

    // Off the audio thread, snapshot the last 1 second of master output + dissolving tails.
    let captured = live.capture_remainder(1.0);
    assert!(
        !captured.is_empty() && captured.len() <= 48_000,
        "captured {} frames",
        captured.len()
    );
    assert_eq!(captured[0], [0.0, 0.0]);
    assert_eq!(*captured.last().unwrap(), [0.0, 0.0]);
    assert!(captured.iter().flatten().all(|x| x.is_finite()));

    // Verify interior samples match the exact chronological master output.
    let tail_start = recent.len() - captured.len();
    for offset in (1000..captured.len().saturating_sub(1000)).step_by(257) {
        assert_eq!(
            captured[offset],
            recent[tail_start + offset],
            "chronological mismatch at frame {offset}"
        );
    }
    live.check().unwrap();
}

fn kala(law: &str, alive: f64, tegenstem: &str) -> Engine {
    let text = format!(
        "tempo_bpm=120\nalive={alive}\norder=['pool']\n[tracks.pool.instrument]\nkind='kala'\nparams={{law='{law}',matter='bronze',speed_hz=6,density=1,tegenstem='{tegenstem}'}}\n[[tracks.pool.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=8\nloop_beats=1\nnotes=\"0 C3 0.25 0.8\\n0.5 G3 0.25 0.6\""
    );
    Engine::prepare(&Project::parse(&text).unwrap(), Path::new("."), None).unwrap()
}

#[test]
fn kala_renders_offline_and_live_with_stones_snapshots_and_edits_allocation_free() {
    use nada_core::live::Live;
    for (law, lock) in [
        ("cycle", "vrij"),
        ("weave", "vrij"),
        ("drop", "vrij"),
        ("swarm", "vrij"),
        ("mycelium", "vrij"),
        ("weave", "3/8"),
        ("swarm", "3/2"),
    ] {
        let mut engine = kala(law, 0.7, lock);
        let mut block = [[0.; 2]; 251];
        CALLS.set(Some(0));
        while engine.position() < engine.duration() {
            engine.render(&mut block);
        }
        assert_eq!(CALLS.replace(None), Some(0), "{law} {lock} offline");
    }
    let (mut live, mut null) = Live::null(kala("cycle", 0.7, "vrij"));
    let mut frames = [[0.; 2]; 512];
    live.drop_stone("pool", 0.3, 0.8, 1.0).unwrap();
    live.note_on("pool", 60, 0.9).unwrap();
    assert!(
        live.take_kala_snapshot("pool").is_none(),
        "nothing watched yet"
    );
    callback(&mut null, &mut frames);
    assert!(level(&frames) > 0.01, "a stone and a key both sound");
    let snapshot = live.take_kala_snapshot("pool").expect("watched pool");
    assert!(
        snapshot.ripples.iter().any(|r| r.age < 1.0),
        "the stone ripples"
    );
    live.play().unwrap();
    live.pitch_bend("pool", 1.0).unwrap();
    for _ in 0..40 {
        callback(&mut null, &mut frames);
    }
    live.swap(kala("weave", 0.4, "3/8")).unwrap();
    live.note_off("pool", 60).unwrap();
    for _ in 0..20 {
        callback(&mut null, &mut frames);
        live.drop_stone("pool", 0.6, 0.2, 0.7).unwrap();
    }
    assert!(
        level(&frames) > 0.001,
        "the pool plays on after a knob edit"
    );
    live.stop().unwrap();
    callback(&mut null, &mut frames);
    assert!(live.drop_stone("pool", 1.5, 0.2, 0.7).is_err());
    live.check().unwrap();
}

#[test]
fn kala_knob_edits_preserve_live_state_and_snapshots_switch_tracks_cleanly() {
    use nada_core::live::Live;
    let project = |decay_a: f64, kind_a: &str| {
        let params_a = if kind_a == "kala" {
            format!("params={{law='cycle',matter='bronze',decay_ms={decay_a},autonomous=false}}")
        } else {
            "params={attack_ms=0}".into()
        };
        let text = format!(
            "tempo_bpm=120\norder=['a','b','keys']\n\
             [tracks.a.instrument]\nkind='{kind_a}'\n{params_a}\n\
             [tracks.b.instrument]\nkind='kala'\nparams={{law='mycelium',matter='water',autonomous=false}}\n\
             [tracks.keys.instrument]\nkind='synth'\n"
        );
        Engine::prepare(&Project::parse(&text).unwrap(), Path::new("."), None).unwrap()
    };

    let (mut live, mut null) = Live::null(project(1400.0, "kala"));
    let mut frames = [[0.; 2]; 512];

    // Drop a stone on Kala track A and start watching A.
    live.drop_stone("a", 0.25, 0.75, 0.95).unwrap();
    assert!(live.take_kala_snapshot("a").is_none());
    callback(&mut null, &mut frames);
    let before = live.take_kala_snapshot("a").expect("snapshot of a");
    assert!(before.ripples[0].age < 0.2);
    assert!((before.ripples[0].x - 0.25).abs() < 1e-5);

    // Turning a Kala knob preserves the live KalaEngine (active ripple + ringing strike).
    live.swap(project(1800.0, "kala")).unwrap();
    callback(&mut null, &mut frames);
    assert!(
        level(&frames) > 0.01,
        "ringing strike survives Kala knob edit"
    );
    let after = live
        .take_kala_snapshot("a")
        .expect("no flicker on knob edit");
    assert!(
        after.ripples[0].age > before.ripples[0].age && after.ripples[0].age < 1.0,
        "active ripple survives Kala knob edit"
    );
    assert!((after.ripples[0].x - 0.25).abs() < 1e-5);

    // Switching to another Kala track B drops A's snapshot and streams B's distinct pool.
    live.drop_stone("b", 0.8, 0.2, 0.9).unwrap();
    assert!(
        live.take_kala_snapshot("b").is_none(),
        "must not leak track a's snapshot as track b"
    );
    callback(&mut null, &mut frames);
    let snap_b = live.take_kala_snapshot("b").expect("snapshot of b");
    assert!((snap_b.ripples[0].x - 0.8).abs() < 1e-5);

    // Switching to a non-Kala track returns None immediately without leaking stale state.
    assert!(live.take_kala_snapshot("keys").is_none());
    callback(&mut null, &mut frames);
    assert!(live.take_kala_snapshot("keys").is_none());

    // Replacing Kala track A with a Synth never leaks A's old snapshot even before next block.
    assert!(live.take_kala_snapshot("a").is_none());
    callback(&mut null, &mut frames);
    assert!(live.take_kala_snapshot("a").is_some());
    live.swap(project(1400.0, "synth")).unwrap();
    assert!(
        live.take_kala_snapshot("a").is_none(),
        "replaced Kala track must never return stale snapshot"
    );
    callback(&mut null, &mut frames);
    assert!(live.take_kala_snapshot("a").is_none());
    live.check().unwrap();
}

#[test]
fn e8_runs_through_live_root_and_morph_edits_without_allocating_and_panics_immediately() {
    use nada_core::live::Live;

    let prepare = |root, morph, mix| {
        let text = format!(
            "tempo_bpm=120\norder=['keys']\n             [tracks.keys.instrument]\nkind='synth'\nparams={{attack_ms=0,release_ms=90}}\n             [[tracks.keys.fx]]\nname='world'\nkind='e8'\n             params={{root={root},target_root=239,morph={morph},mix={mix},turing=1,chimera=1}}"
        );
        Engine::prepare(&Project::parse(&text).unwrap(), Path::new("."), None).unwrap()
    };
    let (mut live, mut null) = Live::null(prepare(112, 0.0, 0.55));
    let mut frames = [[0.0; 2]; 512];
    live.note_on("keys", 57, 0.8).unwrap();
    live.note_on("keys", 64, 0.8).unwrap();
    for _ in 0..30 {
        callback(&mut null, &mut frames);
        assert!(
            frames
                .iter()
                .flatten()
                .all(|s| s.is_finite() && s.abs() <= 4.0)
        );
    }
    assert!(level(&frames) > 0.01);
    live.swap(prepare(112, 1.0, 0.7)).unwrap();
    for _ in 0..4 {
        callback(&mut null, &mut frames);
    }
    live.swap(prepare(112, 0.5, 0.0)).unwrap();
    for _ in 0..4 {
        callback(&mut null, &mut frames);
    }
    live.swap(prepare(115, 0.0, 0.55)).unwrap();
    for _ in 0..4 {
        callback(&mut null, &mut frames);
    }
    assert!(level(&frames) > 0.01);
    live.panic().unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(frames, [[0.0; 2]; 512]);
    live.check().unwrap();
}

#[test]
fn visual_hops_publish_master_e8_bridge_and_release_without_allocator_calls() {
    use nada_core::live::{AUDIBLE_BRIDGE, AUDIBLE_E8, Live, VISUAL_HOP, VISUAL_RUNNING};
    let project = Project::parse(
        r#"
light = 0.65
order = ["sing", "idle"]
[tracks.sing]
depth = 0.23
[tracks.sing.instrument]
kind = "synth"
params = { wave_a = "sine", osc_mix = 0, attack_ms = 0, release_ms = 5 }
[[tracks.sing.fx]]
name = "world"
kind = "e8"
params = { root = 15, mix = 0.55, turing = 1, chimera = 1 }
[[tracks.sing.fx]]
name = "felt"
kind = "bridge"
[tracks.idle.instrument]
kind = "synth"
"#,
    )
    .unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let (mut live, mut null) = Live::null(engine);
    live.watch_visual_track(Some("sing"));
    assert_eq!(live.visual_telemetry().release_frame, u64::MAX);
    live.note_on("sing", 69, 0.95).unwrap();
    let mut block = [[0.0; 2]; 251];
    callback(&mut null, &mut block);
    assert_eq!(live.visual_telemetry().frame, 0);
    callback(&mut null, &mut block[..5]);
    assert_eq!(live.visual_telemetry().frame, VISUAL_HOP as u64);
    for _ in 0..30 {
        callback(&mut null, &mut block);
    }
    let held = live.visual_telemetry();
    assert_eq!(
        held.flags & (AUDIBLE_E8 | AUDIBLE_BRIDGE),
        AUDIBLE_E8 | AUDIBLE_BRIDGE
    );
    assert_eq!(held.light_depth, [0.65, 0.23]);
    assert!(held.slow.into_iter().any(|x| x > 0.01));
    assert!(held.v.into_iter().all(|v| (0.0..=1.0).contains(&v)));
    assert!(
        held.master
            .into_iter()
            .any(|[e, p, c]| e > 0.01 && p.abs() < 1e-3 && c > 0.99)
    );
    live.note_off("sing", 69).unwrap();
    for _ in 0..16 {
        callback(&mut null, &mut block);
    }
    let released = live.visual_telemetry();
    assert!(
        (held.frame..released.frame).contains(&released.release_frame),
        "{released:?}"
    );
    live.watch_visual_track(Some("idle"));
    live.play().unwrap();
    for _ in 0..3 {
        callback(&mut null, &mut block);
    }
    let fallback = live.visual_telemetry();
    assert_ne!(fallback.watch_generation, released.watch_generation);
    assert_eq!(fallback.flags, VISUAL_RUNNING | AUDIBLE_E8 | AUDIBLE_BRIDGE);
    assert_eq!(fallback.release_frame, released.release_frame);
}

#[test]
fn tanpura_with_shruti_renders_edits_and_panics_without_allocator_calls() {
    use nada_core::live::Live;

    let project = Project::parse(
        r#"
key = "C"
tuning = "22_shruti"
order = ["bed"]
[tracks.bed.instrument]
kind = "tanpura"
params = { autonomous = false, cycle_s = 2.8 }
[[tracks.bed.clips]]
kind = "notes"
start_beats = 0
length_beats = 2
loop_beats = 1
notes = """
0 C3 0.4 0.8
0.5 E3 0.4 0.7
"""
"#,
    )
    .unwrap();
    let prepare = |p: &Project| Engine::prepare(p, Path::new("."), None).unwrap();
    let mut engine = prepare(&project);
    let mut block = [[0.0; 2]; 2048];
    let mut peak: f32 = 0.0;
    CALLS.set(Some(0));
    while engine.position() < engine.duration() {
        engine.render(&mut block);
        peak = peak.max(level(&block));
    }
    assert_eq!(CALLS.replace(None), Some(0));
    assert!(peak > 0.01);

    let (mut live, mut output) = Live::null(prepare(&project));
    live.note_on("bed", 52, 0.8).unwrap();
    callback(&mut output, &mut block);
    assert!(level(&block) > 0.001);
    let mut edited = project;
    edited.tuning = Some("just_5".into());
    edited.tracks.get_mut("bed").unwrap().shruti_follow = Some(0.5);
    live.swap(prepare(&edited)).unwrap();
    live.note_on("bed", 52, 0.75).unwrap();
    callback(&mut output, &mut block);
    assert!(level(&block) > 0.001);

    live.panic().unwrap();
    callback(&mut output, &mut block);
    assert_eq!(level(&block), 0.0);
    live.check().unwrap();
}

#[test]
fn chant_contours_render_and_swap_mid_gate_without_allocation() {
    use nada_core::live::Live;

    let prepare = |kind, token| {
        let text = format!(
            r#"
chant_school = "jaiminiya"
order = ["stem"]
[tracks.stem.instrument]
kind = "{kind}"
[[tracks.stem.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
loop_beats = 2
notes = """
0 A4 1 0.8 {token}
1 A3 0.4 0.7 ~kampa:24
1.4 D4 0.3 0.6 ~prenkha:+204
1.7 G3 0.3 0.5 ~vinata:-70
"""
"#
        );
        Engine::prepare(&Project::parse(&text).unwrap(), Path::new("."), None).unwrap()
    };
    for kind in ["bansuri", "chimera", "guitar", "tanpura"] {
        let (mut live, mut output) = Live::null(prepare(kind, ""));
        live.play().unwrap();
        let mut block = [[0.; 2]; 512];
        for _ in 0..24 {
            callback(&mut output, &mut block);
        }
        live.swap(prepare(kind, "~karsana:-700,-1200")).unwrap();
        for _ in 0..180 {
            callback(&mut output, &mut block);
            assert!(block.iter().flatten().all(|v| v.is_finite()));
        }
        live.check().unwrap();
    }
}

#[test]
fn edited_and_sought_sustains_sound_the_elapsed_contour() {
    let source = r#"
order = ["stem"]
[tracks.stem.instrument]
kind = "synth"
params = { wave_a = "sine", osc_mix = 0, attack_ms = 0, release_ms = 0, cutoff_hz = 20000 }
[[tracks.stem.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 A4 4 0.75"
"#;
    let prepare =
        |text| Engine::prepare(&Project::parse(text).unwrap(), Path::new("."), None).unwrap();
    let edited = source.replace("0 A4 4 0.75", "0 A4 4 0.75 ~karsana:-1200,-1300");
    // Just after the first terrace, the note is an octave below A4. A new
    // attack here would be 440 Hz, as would incorrectly inheriting the old voice.
    let at = 50_000;
    let (mut live, mut output) = nada_core::live::Live::null(prepare(source));
    live.seek(at).unwrap();
    live.play().unwrap();
    callback(&mut output, &mut [[0.; 2]; 256]);
    live.swap(prepare(&edited)).unwrap();
    let mut after = [[0.; 2]; 4800];
    callback(&mut output, &mut after);
    let mut sought = prepare(&edited);
    sought.seek_offline(at + 256);
    let mut seek = [[0.; 2]; 4800];
    sought.render(&mut seek);
    for frames in [&after, &seek] {
        let crossings = frames[480..]
            .windows(2)
            .filter(|pair| pair[0][0] <= 0. && pair[1][0] > 0.)
            .count();
        let hz = crossings as f32 * 48_000. / (frames.len() - 480) as f32;
        assert!((200.0..240.).contains(&hz), "{hz}");
    }
}

#[test]
fn addressed_causal_probes_follow_warm_inserts_and_freeze_without_allocating() {
    use nada_core::live::{Live, PROBE_SIGNAL, ProbeFamily, ProbeOwner, VISUAL_HOP};
    let project = Project::parse(
        r#"
order = ["bed"]
[tracks.bed.instrument]
kind = "tanpura"
params = { autonomous = false, cycle_s = 2.8 }
[[tracks.bed.fx]]
kind = "memory"
name = "memory"
[[tracks.bed.fx]]
kind = "gravity"
name = "gravity"
[[tracks.bed.fx]]
kind = "erosion"
name = "erosion"
[[tracks.bed.fx]]
kind = "mirror"
name = "mirror"
[[tracks.bed.fx]]
kind = "symbiosis"
name = "symbiosis"
[[tracks.bed.fx]]
kind = "bridge"
name = "bridge"
[[tracks.bed.fx]]
kind = "e8"
name = "e8"
"#,
    )
    .unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let (mut live, mut output) = Live::null(engine);
    live.spectrum_enabled(false);
    live.note_on("bed", 50, 0.9).unwrap();
    let mut frames = [[0.0; 2]; VISUAL_HOP];
    for _ in 0..24 {
        callback(&mut output, &mut frames);
    }
    let families = [
        ProbeFamily::Tanpura,
        ProbeFamily::Memory,
        ProbeFamily::Gravity,
        ProbeFamily::Erosion,
        ProbeFamily::Mirror,
        ProbeFamily::Symbiosis,
        ProbeFamily::Bridge,
        ProbeFamily::E8,
    ];
    for (i, family) in families.into_iter().enumerate() {
        let tag = live.watch_probe(Some(ProbeOwner::Track(0)), i.checked_sub(1));
        callback(&mut output, &mut frames);
        let snap = live.visual_telemetry();
        let p = snap.probe;
        assert_eq!(p.tag, tag);
        assert_eq!(p.family, family as u8);
        assert_eq!(p.flags & PROBE_SIGNAL, PROBE_SIGNAL);
        assert!(p.trace[..15].iter().flatten().all(|&x| x == 0.0));
        assert!(p.trace[15][1] > 0.0);
        assert!(p.trace[15][3] > 0.0);
        assert!(p.state.iter().all(|x| (0.0..=1.0).contains(x)));
        assert_eq!(snap.master, [[0.; 3]; 16]);
    }
    live.watch_probe(Some(ProbeOwner::Track(0)), None);
    live.panic().unwrap();
    callback(&mut output, &mut frames);
    let stopped = live.visual_telemetry().probe;
    callback(&mut output, &mut frames);
    assert_eq!(live.visual_telemetry().probe, stopped);
    assert_eq!(stopped.flags, 0);
    live.watch_probe(None, None);
    callback(&mut output, &mut frames);
    assert_eq!(live.visual_telemetry().probe.tag, 0);
}

#[test]
fn causal_probe_keeps_an_early_hop_attack_and_freezes_during_a_silent_glimpse() {
    use nada_core::live::{GLIMPSE_FRAMES, Live, PROBE_SIGNAL, ProbeOwner, VISUAL_HOP};
    let project = Project::parse(
        r#"
order = ["pulse"]
[sounds.attack]
file = "attack.wav"
[[tracks.pulse.clips]]
kind = "audio"
sound = "attack"
start_beats = 0
length_beats = 1
[[tracks.pulse.fx]]
kind = "eq"
name = "tone"
"#,
    )
    .unwrap();
    let mut samples = vec![[0.; 2]; VISUAL_HOP * 8];
    samples[VISUAL_HOP + 16..VISUAL_HOP + 112].fill([0.25; 2]);
    let assets = nada_core::Assets::from_recording("attack", "attack.wav", samples.into()).unwrap();
    let engine = Engine::with_assets(&project, &assets, None).unwrap();
    let (mut live, mut output) = Live::null(engine);
    let owner = ProbeOwner::Track(0);
    live.watch_probe(Some(owner), Some(0));
    live.play().unwrap();
    live.glimpse(owner, 0, GLIMPSE_FRAMES, false).unwrap();
    let mut block = [[0.; 2]; VISUAL_HOP];
    callback(&mut output, &mut block);
    callback(&mut output, &mut block);
    assert!(level(&block[..128]) > 0.1);
    assert_eq!(level(&block[128..]), 0.);
    let attack = live.visual_telemetry().probe;
    assert_ne!(attack.flags & PROBE_SIGNAL, 0);
    assert!(attack.trace[15][0] > 0.01);
    callback(&mut output, &mut block);
    let silent = live.visual_telemetry().probe;
    assert!(silent.ear_phase > attack.ear_phase);
    assert_eq!(silent.flags & PROBE_SIGNAL, 0);
    assert_eq!(silent.trace, attack.trace);
}

#[test]
fn audible_lattice_and_bridge_on_separate_tracks_publish_in_one_hop() {
    use nada_core::live::{AUDIBLE_BRIDGE, AUDIBLE_E8, GLIMPSE_FRAMES, Live, ProbeOwner};
    let project = Project::parse(
        r#"
order = ["stars", "wood", "plain"]
[tracks.stars.instrument]
kind = "synth"
[[tracks.stars.fx]]
kind = "e8"
name = "e8"
[tracks.wood.instrument]
kind = "synth"
[[tracks.wood.fx]]
kind = "bridge"
name = "bridge"
[tracks.plain.instrument]
kind = "synth"
"#,
    )
    .unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let (mut live, mut output) = Live::null(engine);
    live.note_on("stars", 60, 0.9).unwrap();
    live.note_on("wood", 45, 0.9).unwrap();
    let mut block = [[0.0; 2]; 256];
    for _ in 0..12 {
        callback(&mut output, &mut block);
    }
    let flags = live.visual_telemetry().flags;
    assert_eq!(
        flags & (AUDIBLE_E8 | AUDIBLE_BRIDGE),
        AUDIBLE_E8 | AUDIBLE_BRIDGE
    );
    live.watch_visual_track(Some("wood"));
    callback(&mut output, &mut block);
    assert_eq!(
        live.visual_telemetry().flags & (AUDIBLE_E8 | AUDIBLE_BRIDGE),
        AUDIBLE_E8 | AUDIBLE_BRIDGE
    );
    live.note_on("plain", 52, 0.9).unwrap();
    live.watch_visual_track(Some("plain"));
    callback(&mut output, &mut block);
    assert_eq!(
        live.visual_telemetry().flags & (AUDIBLE_E8 | AUDIBLE_BRIDGE),
        AUDIBLE_E8 | AUDIBLE_BRIDGE
    );
    live.glimpse(ProbeOwner::Track(1), 0, GLIMPSE_FRAMES, false)
        .unwrap();
    for _ in 0..10 {
        callback(&mut output, &mut block);
    }
    assert_eq!(
        live.visual_telemetry().flags & (AUDIBLE_E8 | AUDIBLE_BRIDGE),
        AUDIBLE_E8
    );
}

#[test]
fn replacing_a_running_glimpse_bounds_the_sample_step() {
    use nada_core::live::{GLIMPSE_FRAMES, Live, ProbeOwner};
    let project = Project::parse(
        r#"
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
params = { wave_a = "sine", osc_mix = 0, attack_ms = 0, cutoff_hz = 20000 }
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 A1 4 0.8"
[[tracks.lead.fx]]
kind = "eq"
name = "bass"
params = { low_db = -24 }
"#,
    )
    .unwrap();
    let (mut live, mut output) =
        Live::null(Engine::prepare(&project, Path::new("."), None).unwrap());
    let owner = ProbeOwner::Track(0);
    live.watch_probe(Some(owner), Some(0));
    live.play().unwrap();
    let mut block = [[0.; 2]; 256];
    callback(&mut output, &mut block);
    let outgoing = live.glimpse(owner, 0, GLIMPSE_FRAMES, false).unwrap();
    for _ in 0..10 {
        callback(&mut output, &mut block);
    }
    assert_eq!(live.visual_telemetry().probe.wet, 0.0);
    let mut last = block[255];
    for _ in 0..512 {
        if last[0].abs() > 0.16 {
            break;
        }
        callback(&mut output, std::slice::from_mut(&mut last));
    }
    assert!(last[0].abs() > 0.16, "{last:?}");
    let position = live.position();
    live.glimpse(owner, 0, GLIMPSE_FRAMES, false).unwrap();
    callback(&mut output, &mut block);
    let max_step = std::iter::once(last)
        .chain(block)
        .zip(block)
        .flat_map(|(a, b)| a.into_iter().zip(b).map(|(x, y)| (x - y).abs()))
        .fold(0.0, f32::max);
    assert!(max_step < 0.01, "replacement sample step: {max_step}");
    assert!(live.glimpse_finished(outgoing));
    assert_eq!(live.position(), position + 256);
}

#[test]
fn glimpse_follows_a_moved_warm_insert_returns_to_cue_and_clears_on_panic() {
    use nada_core::live::{GLIMPSE_FRAMES, Live, ProbeOwner};

    let engine = |insert_first: bool| {
        let mut p = Project::parse(
            r#"
order = ['lead']
[tracks.lead.instrument]
kind = 'synth'
[[tracks.lead.clips]]
kind = 'notes'
start_beats = 0
length_beats = 8
notes = '0 A3 7 0.75'
[[tracks.lead.fx]]
kind = 'memory'
name = 'echo'
"#,
        )
        .unwrap();
        if insert_first {
            p.tracks.get_mut("lead").unwrap().fx.insert(
                0,
                nada_core::project::Device {
                    kind: "eq".into(),
                    name: Some("tone".into()),
                    ..Default::default()
                },
            );
        }
        Engine::prepare(&p, Path::new("."), None).unwrap()
    };
    let (mut live, mut out) = Live::null(engine(false));
    let owner = ProbeOwner::Track(0);
    live.watch_probe(Some(owner), Some(0));
    let cue = 1403;
    live.seek(cue).unwrap();
    let ticket = live.glimpse(owner, 0, GLIMPSE_FRAMES, false).unwrap();
    let mut frames = [[0.; 2]; 256];
    for _ in 0..10 {
        callback(&mut out, &mut frames);
    }
    let dry = live.visual_telemetry().probe;
    assert!(dry.ear_phase > 0.0 && dry.ear_phase < 0.1);
    assert_eq!(dry.wet, 0.0);

    live.hold_glimpse(true).unwrap();
    live.swap(engine(true)).unwrap();
    live.watch_probe(Some(owner), Some(1));
    callback(&mut out, &mut frames);
    let moved = live.visual_telemetry().probe;
    assert!(moved.ear_phase > dry.ear_phase && moved.ear_phase < 0.1);
    for _ in 0..300 {
        callback(&mut out, &mut frames);
    }
    assert_eq!(live.visual_telemetry().probe.wet, 1.0);
    assert!(!live.glimpse_finished(ticket));
    live.hold_glimpse(false).unwrap();
    for _ in 0..30 {
        callback(&mut out, &mut frames);
    }
    assert!(live.glimpse_finished(ticket));
    assert_eq!(live.position(), cue);
    assert_eq!(live.visual_telemetry().probe.ear_phase, 0.0);

    live.play().unwrap();
    let ticket = live.glimpse(owner, 1, 960, false).unwrap();
    for _ in 0..4 {
        callback(&mut out, &mut frames);
    }
    assert!(live.glimpse_finished(ticket));
    assert_eq!(live.position(), cue + 1024);
    let ticket = live.glimpse(owner, 1, GLIMPSE_FRAMES, true).unwrap();
    callback(&mut out, &mut frames);
    live.panic().unwrap();
    callback(&mut out, &mut frames);
    assert!(live.glimpse_finished(ticket));
    assert_eq!(live.visual_telemetry().probe.ear_phase, 0.0);
    assert_eq!(level(&frames), 0.0);
}

#[test]
fn instrument_probes_read_the_sounding_orbit_and_struck_reservoir() {
    use nada_core::live::{Live, ProbeFamily, ProbeOwner};
    let project = Project::parse(
        r#"
order = ["hybrid","drum"]
[tracks.hybrid.instrument]
kind = "chimera"
params = {orbit_rate_hz = 1.7, orbit_depth = 0.9}
[tracks.drum.instrument]
kind = "kit"
params = {neural_morph = 0.9}
"#,
    )
    .unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let (mut live, mut output) = Live::null(engine);
    let mut block = [[0.0; 2]; 256];
    live.watch_probe(Some(ProbeOwner::Track(0)), None);
    live.note_on("hybrid", 57, 0.9).unwrap();
    for _ in 0..10 {
        callback(&mut output, &mut block);
    }
    let hybrid = live.visual_telemetry().probe;
    assert_eq!(hybrid.family, ProbeFamily::Chimera as u8);
    for _ in 0..10 {
        callback(&mut output, &mut block);
    }
    assert_ne!(hybrid.state[..2], live.visual_telemetry().probe.state[..2]);
    live.watch_probe(Some(ProbeOwner::Track(1)), None);
    live.note_on("drum", 36, 0.85).unwrap();
    callback(&mut output, &mut block);
    let kick = live.visual_telemetry().probe;
    assert_eq!(kick.family, ProbeFamily::Kit as u8);
    live.note_on("drum", 38, 0.75).unwrap();
    callback(&mut output, &mut block);
    let snare = live.visual_telemetry().probe;
    assert_ne!(kick.state[6], snare.state[6]);
    assert_ne!(kick.state[..6], snare.state[..6]);
}

#[test]
fn replacing_a_glimpse_preserves_the_latest_cue_and_exclusive_audio() {
    use nada_core::live::{GLIMPSE_FRAMES, Live, ProbeOwner};

    let p = Project::parse("tempo_bpm=120\n[[master.fx]]\nname='shape'\nkind='eq'").unwrap();
    let (mut live, mut out) = Live::null(Engine::prepare(&p, Path::new("."), None).unwrap());
    live.audition_loop(vec![[0.25; 2]; 256].into()).unwrap();
    let mut frames = [[0.; 2]; 1024];
    callback(&mut out, &mut frames);
    assert!(level(&frames) > 0.1);
    live.seek(96000).unwrap();
    let ticket = live
        .glimpse(ProbeOwner::Master, 0, GLIMPSE_FRAMES, false)
        .unwrap();
    callback(&mut out, &mut frames);
    assert_eq!(level(&frames[512..]), 0.0);
    live.seek(72000).unwrap();
    callback(&mut out, &mut frames);
    let next = Project {
        tempo_bpm: 60.,
        ..Default::default()
    };
    live.swap(Engine::prepare(&next, Path::new("."), None).unwrap())
        .unwrap();
    callback(&mut out, &mut frames);
    assert!(live.glimpse_finished(ticket));
    assert_eq!(
        live.position(),
        144000,
        "keep the chosen beat in the new tempo"
    );
}

#[test]
fn field_warp_gold_tracks_audible_counterfactual_without_allocations() {
    use nada_core::{
        live::{Live, VISUAL_HOP},
        project::WarpLink,
    };
    let mut project = Project::parse(
        r#"
order = ["reed", "bass", "voice"]
[tracks.reed.instrument]
kind = "synth"
params = { wave_a="sine", osc_mix=0, attack_ms=0 }
[tracks.bass.instrument]
kind = "synth"
params = { wave_a="pulse", osc_mix=0, attack_ms=0 }
[tracks.voice]
solo = true
[tracks.voice.instrument]
kind = "synth"
params = { wave_a="saw", osc_mix=0, attack_ms=0 }
"#,
    )
    .unwrap();
    let link = |a: &str, b: &str, s, c| WarpLink {
        from: a.into(),
        to: b.into(),
        sound_warp: s,
        cadence_warp: c,
        bidirectional: false,
    };
    project.links = vec![
        link("reed", "voice", 0.86, 0.),
        link("bass", "voice", 0.77, 0.),
    ];
    let deck = |p: &Project, stem| Live::null(Engine::prepare(p, Path::new("."), stem).unwrap());
    let (mut full, mut full_out) = deck(&project, None);
    let mut minus = project.clone();
    minus.links.remove(0);
    let (mut without, mut without_out) = deck(&minus, None);
    let strike = |live: &mut Live| {
        for (name, pitch) in [("reed", 78), ("bass", 36), ("voice", 54)] {
            live.note_on(name, pitch, 0.65).unwrap();
        }
    };
    strike(&mut full);
    strike(&mut without);
    let mut a = [[0.; 2]; VISUAL_HOP];
    let mut b = a;
    let mut maximum = 0f32;
    for hop in 0..24 {
        callback(&mut full_out, &mut a);
        callback(&mut without_out, &mut b);
        if hop >= 8 {
            let actual = (a
                .iter()
                .flatten()
                .zip(b.iter().flatten())
                .map(|(&x, &y)| (x - y).powi(2))
                .sum::<f32>()
                / (VISUAL_HOP * 2) as f32)
                .sqrt();
            let rec = full.visual_telemetry().links[0];
            assert_eq!((rec.donor_slot, rec.recv_slot, rec.rise_count), (0, 2, 0));
            let measured = f32::from(rec.sound_transfer) / 65535.;
            assert!(
                (actual - measured).abs() <= 1.1 / 65535.,
                "hop {hop}: receiver difference {actual} vs meter {measured}"
            );
            maximum = maximum.max(actual);
        }
    }
    assert!(maximum > 0.001, "solo recipient lost non-muted donors");

    // A loud comparison take must freeze the probe and discard each hidden
    // transfer hop, including the hop where the arrangement resumes.
    full.watch_probe(Some(nada_core::live::ProbeOwner::Track(2)), None);
    let mut take = nada_core::live::PreparedTake::default();
    take.append(&[[0.4; 2]; VISUAL_HOP * 8 + 1]).unwrap();
    full.audition_pair(1, std::sync::Arc::new(take)).unwrap();
    for _ in 0..9 {
        callback(&mut full_out, &mut a);
        callback(&mut without_out, &mut b);
        let snap = full.visual_telemetry();
        assert_eq!(snap.probe.flags & nada_core::live::PROBE_SIGNAL, 0);
        assert_eq!(snap.link_count, 0);
    }
    callback(&mut full_out, &mut a);
    callback(&mut without_out, &mut b);
    let resumed = full.visual_telemetry();
    assert_ne!(resumed.probe.flags & nada_core::live::PROBE_SIGNAL, 0);
    assert_eq!(resumed.probe.trace[14], [0.; 4]);
    let delta = a
        .iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f32>();
    let expected = (delta / (2 * VISUAL_HOP) as f32).sqrt();
    let measured = f32::from(resumed.links[0].sound_transfer) / 65535.;
    assert!((expected - measured).abs() <= 1.1 / 65535.);
    for (mute, solo, master, stem) in [
        (true, false, false, None),
        (false, true, false, None),
        (false, false, true, None),
        (false, false, false, Some("reed")),
    ] {
        let mut p = project.clone();
        p.tracks.get_mut("voice").unwrap().mute = mute;
        p.tracks.get_mut("voice").unwrap().solo = false;
        p.tracks.get_mut("reed").unwrap().solo = solo;
        p.master.mute = master;
        let (mut live, mut out) = deck(&p, stem);
        strike(&mut live);
        for _ in 0..8 {
            callback(&mut out, &mut a);
        }
        let r = live.visual_telemetry().links[0];
        assert_eq!(
            (r.sound_transfer, r.cadence_transfer, r.rise_count, r.routed),
            (0, 0, 0, 0)
        );
    }
    // A real donor arms cadence. A loud receiver plus a silent donor cannot earn an edge.
    project.links = vec![link("reed", "voice", 0., 0.9)];
    let (mut live, mut out) = deck(&project, None);
    let mut reference = project.clone();
    reference.links[0].cadence_warp = 0.;
    let (mut neutral, mut neutral_out) = deck(&reference, None);
    for stream in [&mut live, &mut neutral] {
        stream.note_on("voice", 60, 0.8).unwrap();
    }
    for _ in 0..16 {
        callback(&mut out, &mut a);
        callback(&mut neutral_out, &mut b);
    }
    let idle = live.visual_telemetry().links[0];
    assert_eq!(
        (idle.sound_transfer, idle.cadence_transfer, idle.rise_count),
        (0, 0, 0)
    );
    let mut previous = b[VISUAL_HOP - 1];
    for stream in [&mut live, &mut neutral] {
        stream.note_on("reed", 74, 0.85).unwrap();
    }
    for hop in 0..8 {
        callback(&mut out, &mut a);
        callback(&mut neutral_out, &mut b);
        let mut delta_sq = 0.;
        for (&wet, &dry) in a.iter().zip(&b) {
            for c in 0..2 {
                delta_sq += (wet[c] - previous[c]).powi(2);
            }
            previous = dry;
        }
        let expected = (delta_sq / (2 * VISUAL_HOP) as f32).sqrt();
        let meter = f32::from(live.visual_telemetry().links[0].cadence_transfer) / 65535.;
        // The donor's first oscillator sample can be exactly zero before arming.
        if hop > 0 {
            assert!(
                (expected - meter).abs() < 1.1 / 65535.,
                "cadence {expected} vs {meter}"
            );
        }
    }
    let hit = live.visual_telemetry().links[0];
    assert!(hit.cadence_transfer > 0 && hit.rise_count > 0);
    live.note_off("voice", 60).unwrap();
    for _ in 0..350 {
        callback(&mut out, &mut a);
    }
    let rest = live.visual_telemetry().links[0];
    assert_eq!(rest.cadence_transfer, 0);
    assert!(rest.rise_count >= hit.rise_count && rest.last_frame_lo >= hit.last_frame_lo);

    // Disabling a live edge releases the causal line smoothly but never reports a new arrival.
    live.swap(Engine::prepare(&reference, Path::new("."), None).unwrap())
        .unwrap();
    live.note_on("voice", 68, 0.85).unwrap();
    for _ in 0..8 {
        callback(&mut out, &mut a);
        let tail = live.visual_telemetry().links[0];
        assert_eq!(
            (tail.cadence_transfer, tail.rise_count),
            (0, rest.rise_count)
        );
    }

    let mut many = Project::default();
    for i in 0..9 {
        let name = format!("track{i}");
        many.order.push(name.clone());
        many.tracks.insert(name, Default::default());
    }
    for a in &many.order {
        for b in &many.order {
            if a != b {
                many.links.push(link(a, b, 0., 0.5));
            }
        }
    }
    many.links.last_mut().unwrap().bidirectional = true;
    for name in ["track8", "track7"] {
        many.tracks.get_mut(name).unwrap().instrument = project.tracks["voice"].instrument.clone();
    }
    let (mut live, mut out) = deck(&many, None);
    live.note_on("track7", 55, 0.8).unwrap();
    live.note_on("track8", 62, 0.8).unwrap();
    live.watch_field_link(Some(("track8", "track7")));
    for _ in 0..16 {
        callback(&mut out, &mut a);
    }
    let snapshot = live.visual_telemetry();
    assert!(snapshot.links[0].cadence_transfer > 0);
    assert_eq!((snapshot.link_count, snapshot.link_total), (48, 72));
    assert_eq!(
        (snapshot.links[0].donor_slot, snapshot.links[0].recv_slot),
        (8, 7)
    );
    assert_eq!(
        (snapshot.links[1].donor_slot, snapshot.links[1].recv_slot),
        (7, 8)
    );
}

#[test]
fn suspended_engine_fades_in_on_its_first_rendered_sample() {
    for detach in [false, true] {
        let (mut live, mut output) = nada_core::live::Live::null(keys(120., 0.));
        live.play().unwrap();
        let mut block = [[0.; 2]; 1024];
        callback(&mut output, &mut block);
        assert!(level(&block) > 0.01);
        // End the silent PCM just inside a DSP block, leaving room for the old
        // fade to run out before the suspended arrangement can produce audio.
        live.audition_pcm_pair(1, vec![[0.; 2]; if detach { 4096 } else { 129 }].into())
            .unwrap();
        callback(&mut output, &mut block[..256]);
        if detach {
            live.journey_l_cut(false).unwrap();
        }
        callback(&mut output, &mut block);
        assert_eq!(block[0], [0.; 2], "detach={detach}");
        assert!(level(&block[128..]) > 0.01);
    }
}

#[test]
fn structural_ear_plays_sparse_silence_and_cancels_with_a_full_queue() {
    use nada_core::live::{Live, PreparedTake};
    use std::sync::Arc;
    let (mut live, mut output) = Live::null(keys(120., 0.));
    let mut take = PreparedTake::default();
    for amplitude in [0.2, 0., 0., 0.3] {
        take.append(&[[amplitude; 2]; 1024]).unwrap();
    }
    let take = Arc::new(take);
    live.audition_pair(1, take.clone()).unwrap();
    let mut frames = [[0.; 2]; 1024];
    callback(&mut output, &mut frames);
    assert_eq!(frames[900], [0.2; 2]);
    for _ in 0..2 {
        callback(&mut output, &mut frames);
        assert!(frames.iter().all(|f| *f == [0.; 2]));
    }
    callback(&mut output, &mut frames);
    assert_eq!(frames[512], [0.3; 2]);
    assert_eq!(live.take_finished_pair(), Some(1));
    live.audition_pair(2, take).unwrap();
    while live.stop().is_ok() {}
    live.cancel_pair(2);
    callback(&mut output, &mut frames);
    assert!(frames[512..].iter().all(|f| *f == [0.; 2]));
    assert_eq!(live.take_finished_pair(), None);

    // Finished journey PCM holds the project clock, then hands off its exact
    // sample position to the same click-free journey tail used by the bed.
    live.play().unwrap();
    live.audition_pcm_pair(3, vec![[0.2; 2]; 4096].into())
        .unwrap();
    let position = live.position();
    DEALLOCS.set(0);
    callback(&mut output, &mut frames);
    assert_eq!(DEALLOCS.get(), 0);
    assert_eq!(frames[900], [0.2; 2]);
    assert_eq!(live.position(), position);
    live.journey_l_cut(false).unwrap();
    live.reset_project().unwrap();
    DEALLOCS.set(0);
    callback(&mut output, &mut frames);
    assert_eq!(DEALLOCS.get(), 0);
    assert!((frames[0][0] - 0.2).abs() < 0.001);
    assert!(frames[900][0] > 0.18);
}

const SPATIAL_LEGACY: &str = "order=['keys']
[tracks.keys]
pan=-0.375
depth=0.25
[tracks.keys.instrument]
kind='synth'
[[tracks.keys.clips]]
kind='notes'
start_beats=0
length_beats=1
notes='0 D3 0.5 0.7'
[tracks.keys.sends]
room=-9
[returns.room]
pan=0.5";

fn spatial_render(project: &Project) -> (usize, Vec<[f32; 2]>) {
    let mut engine = Engine::prepare(project, Path::new("."), None).unwrap();
    let mut frames = vec![[0.0; 2]; 4096];
    engine.render(&mut frames);
    (engine.latency_frames(), frames)
}

#[test]
fn spatial_legacy_project_is_bit_identical() {
    let mut project = Project::parse(
        "order=['keys']
[sounds.pcm]
file='pcm.wav'
[tracks.keys]
pan=-0.375
[[tracks.keys.clips]]
kind='audio'
sound='pcm'
start_beats=0
length_beats=1
fade_in_ms=1
fade_out_ms=1
[tracks.keys.sends]
room=0
[returns.room]
pan=0.5",
    )
    .unwrap();
    let signal = (0..4096)
        .map(|i| [((i % 17) - 8) as f32 / 64., ((i % 13) - 6) as f32 / 64.])
        .collect::<Vec<_>>();
    let assets = nada_core::Assets::from_recording("pcm", "pcm.wav", signal.into()).unwrap();
    let render = |project: &Project| {
        let mut engine = Engine::with_assets(project, &assets, None).unwrap();
        assert_eq!(engine.latency_frames(), 0);
        let mut frames = vec![[0.0; 2]; 4096];
        engine.render(&mut frames);
        frames
    };
    assert!(project.tracks["keys"].space.is_none());
    let samples = render(&project);
    // FNV-1a of the pre-Richting renderer's interleaved little-endian f32 bits.
    // The asymmetric PCM data and linear fades avoid platform oscillator/libm differences.
    let hash = samples
        .iter()
        .flatten()
        .flat_map(|x| x.to_le_bytes())
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    assert_eq!(hash, 0x4af6c83d516b2449);
    project.listen_mode = nada_core::ListenMode::Speakers;
    assert_eq!(render(&project), samples);
}

#[test]
fn spatial_padding_aligns_unplaced_sources_and_shared_returns() {
    let mut p = Project::parse(SPATIAL_LEGACY).unwrap();
    let (_, legacy) = spatial_render(&p);
    p.order.push("silent".into());
    p.tracks.insert(
        "silent".into(),
        nada_core::project::Track {
            space: Some(nada_core::SpacePreset::BehindShoulder.space()),
            ..Default::default()
        },
    );
    let (latency, padded) = spatial_render(&p);
    assert_eq!(latency, 18);
    // Headphone exports retain the same lead-in for the direct mix, returns
    // and stems, even if a placed source on one of those paths is silent.
    let lead_in = padded.iter().position(|f| *f != [0.0; 2]).unwrap()
        - legacy.iter().position(|f| *f != [0.0; 2]).unwrap();
    assert_eq!(lead_in, 17);
    assert_eq!(&padded[lead_in..], &legacy[..legacy.len() - lead_in]);
    p.listen_mode = nada_core::ListenMode::Speakers;
    assert_eq!(spatial_render(&p).1, legacy);

    // Offline preroll compensates the neutral send and direct paths equally.
    p.listen_mode = nada_core::ListenMode::Koptelefoon;
    p.tracks.get_mut("keys").unwrap().depth = None;
    p.tracks.get_mut("keys").unwrap().pan = 0.0;
    p.returns.get_mut("room").unwrap().solo = true;
    let (_, room) = spatial_render(&p);
    assert!(level(&room) > 0.001);
    let t = p.tracks.get_mut("keys").unwrap();
    t.space = Some(nada_core::SpacePreset::LeftEar.space());
    t.pan = 1.0;
    t.depth = Some(1.0);
    assert_eq!(spatial_render(&p).1, room);
}

#[test]
fn offline_side_impulse_keeps_the_leading_and_trailing_ear() {
    let project = Project::parse(
        "order=['pcm']
[sounds.pcm]
file='pcm.wav'
[tracks.pcm.space]
angle_deg=90
[[tracks.pcm.clips]]
kind='audio'
sound='pcm'
start_beats=0
length_beats=1",
    )
    .unwrap();
    // Start the export inside the clip so the clip's own anti-click envelope
    // does not shape the impulse at frame 0 of the rendered range.
    let mut pcm = vec![[0.0; 2]; 512];
    pcm[128] = [0.5; 2];
    let assets = nada_core::Assets::from_recording("pcm", "pcm.wav", pcm.into()).unwrap();
    let mut engine = Engine::with_assets(&project, &assets, None).unwrap();
    engine.seek_offline(128);
    let mut frames = [[0.0; 2]; 128];
    engine.render(&mut frames);
    let peak = |ear: usize| {
        frames
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a[ear].abs().total_cmp(&b[ear].abs()))
            .map(|(i, frame)| (i, frame[ear].abs()))
            .unwrap()
    };
    let (near_at, near) = peak(1);
    let (far_at, far) = peak(0);
    assert!(near > 0.3 && far > 0.08, "right {near}, left {far}");
    assert!((29..=34).contains(&(far_at as isize - near_at as isize)));
}

#[test]
fn first_live_prism_has_no_delayed_gap_through_field_and_spatial_stages() {
    use nada_core::{Assets, SAMPLE_RATE, live::Live};
    let base = "order=['tone','stage','donor']
[sounds.tone]
file='tone.wav'
[[tracks.tone.clips]]
kind='audio'
sound='tone'
start_beats=0
length_beats=1
[tracks.stage.space]
angle_deg=30
[tracks.donor]
[[links]]
from='donor'
to='stage'
sound_warp=0.8
";
    let pcm: Vec<_> = (0..24_000)
        .map(|i| {
            let phase = std::f64::consts::TAU * 200. * i as f64 / f64::from(SAMPLE_RATE) + 0.9;
            [0.4 * phase.sin() as f32; 2]
        })
        .collect();
    let assets = Assets::from_recording("tone", "tone.wav", pcm.into()).unwrap();
    let prepare =
        |text: &str| Engine::with_assets(&Project::parse(text).unwrap(), &assets, None).unwrap();
    // Insert on the sounding strip, then on a silent strip so that only the
    // unplaced parallel branch can expose an unprimed PDC ring.
    for owner in ["tone", "stage"] {
        let engine = prepare(base);
        assert_eq!(engine.latency_frames(), 512 + 18);
        let edited = prepare(&format!(
            "{base}[[tracks.{owner}.fx]]\nkind='prism'\nname='glass'\nparams={{sieve=0,smear=0,warp=0,mix=1}}"
        ));
        assert_eq!(edited.latency_frames(), 1024 + engine.latency_frames());
        let (mut live, mut output) = Live::null(engine);
        live.play().unwrap();
        let mut frames = [[0.; 2]; 8192];
        callback(&mut output, &mut frames[..4096]);
        live.swap(edited).unwrap();
        callback(&mut output, &mut frames[4096..]);
        let max_step = |wave: &[[f32; 2]]| {
            wave.windows(2)
                .map(|w| (w[1][0] - w[0][0]).abs())
                .fold(0., f32::max)
        };
        let natural = max_step(&frames[3000..4096]);
        let edge = max_step(&frames[4095..]);
        assert!(
            edge <= natural + 0.003,
            "{owner}: edge {edge}, natural {natural}"
        );
        for window in frames[4096 + 240..].windows(240) {
            assert!(
                window.iter().map(|f| f[0] * f[0]).sum::<f32>() > 3.,
                "{owner}: sustained tone dropped out"
            );
        }
        // The 200 Hz input repeats every 240 samples. Once fully warm, both
        // routes must be exactly one FFT window later than the pre-edit tone.
        for i in 7900..frames.len() {
            let reference = frames[3360 + (i - 1024) % 240][0];
            assert!(
                (frames[i][0] - reference).abs() < 1e-4,
                "{owner}: wrong latency"
            );
        }
    }
}

#[test]
fn first_and_last_live_spatial_track_crossfade_the_latency() {
    let plain = Project::parse(
        "order=['pcm','place']
[sounds.pcm]
file='pcm.wav'
[tracks.place]
[[tracks.pcm.clips]]
kind='audio'
sound='pcm'
start_beats=0
length_beats=1",
    )
    .unwrap();
    let mut placed = plain.clone();
    placed.tracks.get_mut("place").unwrap().space = Some(Default::default());
    let sample = |i| [i as f32 / 4096.; 2];
    let pcm: Vec<_> = (0..4096).map(sample).collect();
    let assets = nada_core::Assets::from_recording("pcm", "pcm.wav", pcm.into()).unwrap();
    let prepare = |p| Engine::with_assets(p, &assets, None).unwrap();
    let (mut live, mut stream) = nada_core::live::Live::null(prepare(&plain));
    live.play().unwrap();
    let mut frames = [[0.0; 2]; 512];
    callback(&mut stream, &mut frames);
    let mut last = frames[511][0];
    for (project, delay) in [(&placed, 18), (&plain, 0)] {
        let start = live.position() as usize;
        live.swap(prepare(project)).unwrap();
        callback(&mut stream, &mut frames);
        assert_eq!(live.position() as usize, start + frames.len());
        assert_eq!(frames[0][0], last, "the swap starts at the outgoing sample");
        assert!(
            frames
                .windows(2)
                .all(|pair| (pair[1][0] - pair[0][0]).abs() < 2.0 / 4096.),
            "the 18-frame offset must pass continuously through the fade"
        );
        assert_eq!(frames[511], sample(start + 511 - delay));
        last = frames[511][0];
    }
}

#[test]
fn spatial_live_probe_mode_edits_and_panic_are_allocation_free() {
    use nada_core::{
        ListenMode, SpacePreset,
        live::{DeviceIdentity, Live, PROBE_SIGNAL, ProbeFamily, ProbeOwner, VISUAL_HOP},
    };
    let mut p = Project::parse(SPATIAL_LEGACY).unwrap();
    p.tracks.get_mut("keys").unwrap().space = Some(SpacePreset::BehindShoulder.space());
    p.tracks.get_mut("keys").unwrap().automation.insert(
        "space.height_deg".into(),
        vec![
            (0.0, nada_core::project::Setting::Number(12.0)),
            (0.04, nada_core::project::Setting::Number(28.0)),
        ],
    );
    let prepare = |p: &Project| Engine::prepare(p, Path::new("."), None).unwrap();
    let (mut live, mut output) = Live::null(prepare(&p));
    let watch = |live: &Live| {
        let owner = ProbeOwner::Track(0);
        let slot = live
            .resolve_device(owner, &DeviceIdentity::Spatial)
            .unwrap();
        live.watch_probe(Some(owner), slot)
    };
    let tag = watch(&live);
    live.play().unwrap();
    let mut frames = [[0.0; 2]; VISUAL_HOP];
    for _ in 0..16 {
        callback(&mut output, &mut frames);
    }
    let probe = live.visual_telemetry().probe;
    assert_eq!(probe.tag, tag);
    assert_eq!(probe.family, ProbeFamily::Spatial as u8);
    assert_ne!(probe.flags & PROBE_SIGNAL, 0);
    assert!(probe.spatial.rear_amount > 0.5 && probe.spatial.ear_lead_dir < 0.);
    assert!((probe.spatial.elev_rad.to_degrees() - 28.0).abs() < 0.01);
    live.set_listen_mode(ListenMode::Speakers).unwrap();
    for _ in 0..4 {
        callback(&mut output, &mut frames);
    }
    assert_eq!(live.visual_telemetry().probe.spatial.itd_ms, 0.0);

    p.tracks.get_mut("keys").unwrap().space = Some(SpacePreset::LeftEar.space());
    live.swap(prepare(&p)).unwrap();
    watch(&live);
    for _ in 0..5 {
        callback(&mut output, &mut frames);
    }
    assert_eq!(live.visual_telemetry().probe.spatial.itd_ms, 0.0);
    assert!(level(&frames) > 0.001);
    live.set_listen_mode(ListenMode::Koptelefoon).unwrap();
    for _ in 0..4 {
        callback(&mut output, &mut frames);
    }
    assert!(live.visual_telemetry().probe.spatial.itd_ms > 0.2);
    live.panic().unwrap();
    callback(&mut output, &mut frames);
    assert_eq!(level(&frames), 0.);
    assert_eq!(live.visual_telemetry().probe.spatial, Default::default());
}

#[test]
fn scanned_voices_prism_hops_live_probes_and_panic_are_allocation_free() {
    use nada_core::live::{DeviceIdentity, Live, ProbeFamily, ProbeOwner};
    let project = Project::parse("order=['ring']\n[tracks.ring.instrument]\nkind='scanned'\n[[tracks.ring.fx]]\nkind='prism'\nname='facet'\nparams={warp=0.4,smear=0.9}").unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let (mut live, mut stream) = Live::null(engine);
    let mut frames = [[0.; 2]; 251];
    let owner = ProbeOwner::Track(0);
    for (id, family) in [
        (
            DeviceIdentity::Instrument {
                kind: "scanned".into(),
            },
            ProbeFamily::Scanned,
        ),
        (
            DeviceIdentity::Effect {
                name: "facet".into(),
                kind: "prism".into(),
            },
            ProbeFamily::Prism,
        ),
    ] {
        let slot = live.resolve_device(owner, &id).unwrap();
        let tag = live.watch_probe(Some(owner), slot);
        let mut peak = 0.0_f32;
        for pitch in 56..68 {
            live.note_on("ring", pitch, 0.7).unwrap();
            callback(&mut stream, &mut frames);
            peak = peak.max(level(&frames));
        }
        let probe = live.visual_telemetry().probe;
        assert_eq!((probe.tag, probe.family), (tag, family as u8));
        assert!(peak > 0.001 && probe.state.iter().all(|v| v.is_finite()));
        for pitch in 56..68 {
            live.note_off("ring", pitch).unwrap();
        }
        callback(&mut stream, &mut frames);
        live.panic().unwrap();
        callback(&mut stream, &mut frames);
        assert_eq!(level(&frames), 0.);
    }
}

#[test]
fn sacred_gestures_voice_steals_live_edits_and_panic_are_allocation_free() {
    use nada_core::{
        devices::{sacred::SacredKind, spec},
        live::{BowlContact, BowlEvent, DeviceIdentity, Live, ProbeFamily, ProbeOwner},
    };
    for kind in [
        SacredKind::Kielwater,
        SacredKind::Kantelglas,
        SacredKind::Mondzijde,
        SacredKind::NaJeHand,
    ] {
        let id = kind.id();
        let spec = spec(id).unwrap();
        let text = format!("order=['body']\n[tracks.body.instrument]\nkind='{id}'");
        let mut project = Project::parse(&text).unwrap();
        let engine = |p: &Project| Engine::prepare(p, Path::new("."), None).unwrap();
        let (mut live, mut stream) = Live::null(engine(&project));
        let owner = ProbeOwner::Track(0);
        let slot = live
            .resolve_device(owner, &DeviceIdentity::Instrument { kind: id.into() })
            .unwrap();
        let tag = live.watch_probe(Some(owner), slot);
        let mut frames = [[0.; 2]; 512];
        for pitch in 46..57 {
            live.note_on("body", pitch, 0.75).unwrap();
            callback(&mut stream, &mut frames);
        }
        let probe = live.visual_telemetry().probe;
        assert_eq!(
            (probe.tag, probe.family),
            (tag, ProbeFamily::Sacred as u8),
            "{id}"
        );
        assert_eq!(probe.state[15], 6., "{id}");
        assert!(probe.state[0] > 0.001 && level(&frames) > 0.001, "{id}");
        let params = &mut project
            .tracks
            .get_mut("body")
            .unwrap()
            .instrument
            .as_mut()
            .unwrap()
            .params;
        use nada_core::project::Setting::{Choice, Number};
        params.insert("tuning".into(), Choice("kosmisch_octaaf".into()));
        params.insert("morph".into(), Number(0.7));
        params.insert("target_root".into(), Number(239.));
        live.swap(engine(&project)).unwrap();
        for _ in 0..5 {
            callback(&mut stream, &mut frames);
        }
        assert!(level(&frames) > 0.001, "{id} lost the held chord");
        live.panic().unwrap();
        callback(&mut stream, &mut frames);
        assert_eq!(level(&frames), 0.);

        let defaults: Vec<_> = spec.params.iter().map(|p| p.default).collect();
        live.audition_bowl(kind, &defaults).unwrap();
        callback(&mut stream, &mut frames);
        for pitch in 48..58 {
            live.play_bowl(BowlEvent::Strike {
                contact: BowlContact::Pad(pitch),
                pitch,
                cents: -5.,
                velocity: 0.8,
            })
            .unwrap();
            callback(&mut stream, &mut frames);
            if pitch == 48 {
                assert!(
                    level(&frames) > 1e-4,
                    "{id}: first preview strike missed its first 512 frames"
                );
            }
        }
        for (name, value) in [
            ("rub_drive", 0.8),
            ("target_root", 230.),
            ("morph", 0.7),
            ("tuning", 3.),
            ("damp", 0.2),
        ] {
            let slot = spec.params.iter().position(|p| p.name == name).unwrap();
            live.play_bowl(BowlEvent::Parameter { slot, value })
                .unwrap();
            callback(&mut stream, &mut frames);
        }
        let probe = live.visual_telemetry().bowl_preview;
        assert!(
            level(&frames) > 1e-4 && probe.iter().all(|v| v.is_finite()),
            "{id}"
        );
        assert_eq!(probe[15], 6., "{id}");
        assert!((probe[3] - 0.8).abs() < 1e-5, "{id}");
        live.play_bowl(BowlEvent::Lift(BowlContact::Pad(57)))
            .unwrap();
        callback(&mut stream, &mut frames);
        assert_eq!(live.visual_telemetry().bowl_preview[14], 1.);
        live.panic().unwrap();
        callback(&mut stream, &mut frames);
        assert_eq!(level(&frames[64..]), 0., "{id} preview panic");
        live.check().unwrap();
    }
}

#[test]
fn panic_declicks_a_sounding_bowl_and_retires_it_allocation_free() {
    use nada_core::{
        devices::sacred::SacredKind,
        live::{BowlContact, BowlEvent, Live},
    };

    let engine = Engine::prepare(&Project::default(), Path::new("."), None).unwrap();
    let (mut live, mut stream) = Live::null(engine);
    let kind = SacredKind::Kielwater;
    let defaults: Vec<_> = nada_core::devices::spec(kind.id())
        .unwrap()
        .params
        .iter()
        .map(|p| p.default)
        .collect();
    live.audition_bowl(kind, &defaults).unwrap();
    live.play_bowl(BowlEvent::Strike {
        contact: BowlContact::Surface,
        pitch: 48,
        cents: 0.,
        velocity: 0.85,
    })
    .unwrap();
    let mut before = [[0.; 2]; 512];
    callback(&mut stream, &mut before);
    let mut last = *before.last().unwrap();
    for _ in 0..512 {
        if level(&[last]) >= 0.02 {
            break;
        }
        callback(&mut stream, std::slice::from_mut(&mut last));
    }
    let peak = level(&[last]);
    assert!(peak >= 0.02, "panic must interrupt an audible sample");

    live.panic().unwrap();
    let mut stopped = [[0.; 2]; 128];
    DEALLOCS.set(0);
    callback(&mut stream, &mut stopped[..17]);
    callback(&mut stream, &mut stopped[17..]);
    assert_eq!(DEALLOCS.get(), 0);
    for (&a, &b) in std::iter::once(&last).chain(&stopped).zip(&stopped) {
        assert!(level(&[[a[0] - b[0], a[1] - b[1]]]) <= peak * 0.03);
    }
    assert!(level(&stopped[32..64]) > 0.);
    assert_eq!(level(&stopped[64..]), 0.);
    DEALLOCS.set(0);
    CALLS.set(Some(0));
    let result = live.check();
    CALLS.set(None);
    result.unwrap();
    assert!(
        DEALLOCS.get() > 0,
        "the control thread must free the retired bowl"
    );
}

#[test]
fn journey_bed_survives_project_reset_and_fades_over_eighteen_tenths() {
    let empty = || Engine::prepare(&Project::default(), Path::new("."), None).unwrap();
    let (mut live, mut output) = nada_core::live::Live::null(empty());
    let mut frames = vec![[0.; 2]; nada_core::SAMPLE_RATE as usize * 2];
    live.audition_prepared_loop(vec![[0.4; 2]; 301].into())
        .unwrap();
    callback(&mut output, &mut frames);
    live.journey_l_cut(false).unwrap();
    live.swap(empty()).unwrap();
    live.reset_project().unwrap();
    DEALLOCS.set(0);
    callback(&mut output, &mut frames);
    assert_eq!(DEALLOCS.get(), 0);
    assert!(frames[0][0] > 0.19);
    assert!((0.07..0.13).contains(&frames[nada_core::SAMPLE_RATE as usize * 9 / 10][0]));
    assert_eq!(
        level(&frames[nada_core::SAMPLE_RATE as usize * 18 / 10..]),
        0.
    );
}

#[test]
fn journey_release_keeps_the_current_crossfade_in_two_sounding_beds() {
    use nada_core::{SAMPLE_RATE, live::Live};
    let (mut live, mut out) =
        Live::null(Engine::prepare(&Project::default(), Path::new("."), None).unwrap());
    live.audition_prepared_loop(vec![[0.4; 2]; 301].into())
        .unwrap();
    let mut warm = vec![[0.; 2]; SAMPLE_RATE as usize * 2];
    callback(&mut out, &mut warm);
    live.audition_prepared_loop(vec![[-0.4; 2]; 301].into())
        .unwrap();
    callback(&mut out, &mut warm[..512]);
    let previous = warm[511][0];
    live.journey_l_cut(false).unwrap();
    live.reset_project().unwrap();
    callback(&mut out, &mut warm);
    assert!(
        (previous - warm[0][0]).abs() < 0.001,
        "the handoff jumped to one side of the crossfade"
    );
    assert!(warm[11000][0] < -0.18);
    assert_eq!(level(&warm[86400..]), 0.);
}

#[test]
fn glass_arrives_audibly_and_memory_finishes_after_three_seconds_without_allocator_calls() {
    use nada_core::{
        SAMPLE_RATE,
        devices::sacred::SacredKind,
        e8_ontology::{RootId, antipode},
        live::{BowlEvent, Live},
    };
    let engine = || Engine::prepare(&Project::default(), Path::new("."), None).unwrap();
    let (mut live, mut stream) = Live::null(engine());
    let patch: Vec<_> = nada_core::devices::spec("kantelglas")
        .unwrap()
        .params
        .iter()
        .map(|p| p.default)
        .collect();
    let root = RootId::default();
    live.audition_bowl(SacredKind::Kantelglas, &patch).unwrap();
    live.play_bowl(BowlEvent::Glide {
        from: root,
        to: antipode(root),
        mirror: true,
        retrigger: true,
        pitch: 57,
        ticket: 11,
    })
    .unwrap();
    let half = SAMPLE_RATE as usize * 55 / 200;
    let mut first = vec![[0.; 2]; half];
    callback(&mut stream, &mut first);
    assert!(level(&first[100..1000]) > 0.003);
    assert!(level(&first[half - 64..]) < 0.004);
    assert_eq!(live.take_journey_arrival(), None);
    let mut end = vec![[0.; 2]; half + 128];
    callback(&mut stream, &mut end);
    assert_eq!(live.take_journey_arrival(), Some(11));
    assert!(level(&end[half - 256..]) > 0.001);

    live.swap(engine()).unwrap();
    live.reset_project().unwrap();
    let wave: std::sync::Arc<[[f32; 2]]> = vec![[0.17; 2]; 2048].into();
    live.journey_strike(wave.clone(), 12, true).unwrap();
    callback(&mut stream, &mut first);
    assert_eq!(live.take_journey_arrival(), Some(12));
    assert_eq!(live.take_played_journey_strike(), Some(wave.clone()));
    live.journey_echo(Some(wave), 13).unwrap();
    callback(&mut stream, &mut first);
    assert_eq!(level(&first), 0.);
    callback(&mut stream, &mut first);
    assert!(level(&first) > 0.02);
    assert_eq!(live.take_journey_arrival(), None);
    let mut silence = vec![[0.; 2]; SAMPLE_RATE as usize * 3];
    callback(&mut stream, &mut silence);
    assert_eq!(level(&silence), 0.);
    assert_eq!(live.take_journey_arrival(), Some(13));
    callback(&mut stream, &mut first);
    assert_eq!(live.take_journey_arrival(), None);
    assert_eq!(level(&first), 0.);
}

#[test]
fn tagged_listen_waits_for_audible_arrangement_frames() {
    use nada_core::live::{ListenReceipt, Live};
    let prepare =
        |text| Engine::prepare(&Project::parse(text).unwrap(), Path::new("."), None).unwrap();
    let (mut live, mut stream) = Live::null(prepare(""));
    live.set_monitor(true);
    let mut mic = live.attach_monitor().unwrap();
    for _ in 0..512 {
        mic.push([0.3; 2]).unwrap();
    }
    live.listen_from(0, Some(ListenReceipt::Audible(17)))
        .unwrap();
    let mut block = [[0.; 2]; 512];
    callback(&mut stream, &mut block);
    assert!(level(&block) > 0.01);
    assert_eq!(live.take_rendered_listen(), None);

    let song = "order=['fluit']\n[tracks.fluit.instrument]\nkind='synth'\n[[tracks.fluit.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=12\nnotes='0 C3 12 0.9'";
    live.swap(prepare(song)).unwrap();
    live.listen_from(0, Some(ListenReceipt::Audible(18)))
        .unwrap();
    for _ in 0..16 {
        callback(&mut stream, &mut block);
    }
    assert_eq!(live.take_rendered_listen(), Some(18));

    // A compatible edit carries live voices across by default. A silent
    // comparison should not be credited for the preceding version's sound.
    live.note_on("fluit", 48, 0.9).unwrap();
    callback(&mut stream, &mut block);
    let without_notes = "order=['fluit']\n[tracks.fluit.instrument]\nkind='synth'";
    live.swap(prepare(without_notes)).unwrap();
    live.listen_from(0, Some(ListenReceipt::Audible(19)))
        .unwrap();
    for _ in 0..16 {
        callback(&mut stream, &mut block);
    }
    assert_eq!(live.take_rendered_listen(), None);
    live.listen_from(0, Some(ListenReceipt::Rendered(20)))
        .unwrap();
    callback(&mut stream, &mut block);
    assert_eq!(live.take_rendered_listen(), Some(20));
}

#[test]
fn a_revoked_comparison_retires_off_callback_and_leaves_the_sounding_deck_in_place() {
    use nada_core::live::{ListenReceipt, Live};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let proposal = Project::parse(
        "tempo_bpm=73\norder=['extra','keys']\n[tracks.extra]\n[tracks.keys.instrument]\nkind='synth'\n[master]\nmute=true",
    )
    .unwrap();
    for receipt in [None, Some(ListenReceipt::Rendered(21))] {
        let current = Arc::new(AtomicBool::new(true));
        let retired_flag = Arc::downgrade(&current);
        let (mut live, mut stream) = Live::null(keys(120., 0.));
        let mut block = [[0.; 2]; 512];
        live.seek(1000).unwrap();
        live.note_on("keys", 69, 0.9).unwrap();
        callback(&mut stream, &mut block);
        assert!(level(&block[384..]) > 0.01);
        assert_eq!(live.position(), 1000);

        live.swap_and_listen_if_current(
            Engine::prepare(&proposal, Path::new("."), None).unwrap(),
            48_000,
            receipt,
            current.clone(),
        )
        .unwrap();
        live.loop_range(Some(48_000..49_000)).unwrap();
        current.store(false, Ordering::Release);
        live.note_on("keys", 69, 0.9).unwrap();
        live.sustain("keys", true).unwrap();
        live.pitch_bend("keys", 2.).unwrap();
        live.drop_stone("keys", 0.4, 0.6, 0.8).unwrap();
        live.seek(30_000).unwrap();
        drop(current);
        callback(&mut stream, &mut block);
        assert_eq!(live.position(), 1000);
        assert!(level(&block[384..]) > 0.01);
        assert_eq!(live.sounding_tempo_bpm(), 120.);
        assert_eq!(live.take_rendered_listen(), None);
        assert!(
            retired_flag.upgrade().is_some(),
            "callback must retire the graph and flag"
        );
        live.check().unwrap();
        assert!(
            retired_flag.upgrade().is_none(),
            "control thread must drop the revoked graph"
        );

        // The next ordinary edit was planned against the skipped deck, where keys has index 1.
        live.swap(keys(120., -3.)).unwrap();
        callback(&mut stream, &mut block);
        assert_eq!(live.position(), 1000);
    }
}

#[test]
fn releases_reach_the_sounding_tracks_after_a_revoked_swap_without_allocating() {
    use nada_core::live::{Live, ProposalToken};
    use std::sync::Arc;

    let project = Project::parse(
        "order=['keys']\n[tracks.keys.instrument]\nkind='synth'\nparams={attack_ms=0,release_ms=5}",
    )
    .unwrap();
    let mut proposal = project.clone();
    proposal.order.insert(0, "extra".into());
    proposal.tracks.insert("extra".into(), Default::default());
    let prepare = |p| Engine::prepare(p, Path::new("."), None).unwrap();
    let mut without_keys = proposal.clone();
    without_keys.order.retain(|name| name != "keys");
    without_keys.tracks.remove("keys");
    for (preview, pedal, zero_velocity) in [
        (&proposal, false, false),
        (&proposal, true, false),
        (&proposal, false, true),
        (&without_keys, true, false),
    ] {
        let (mut live, mut stream) = Live::null(prepare(&project));
        let mut block = [[0.; 2]; 512];
        live.sustain("keys", pedal).unwrap();
        live.note_on("keys", 69, 0.9).unwrap();
        callback(&mut stream, &mut block);
        assert!(level(&block) > 0.01);

        let revoked = Arc::new(ProposalToken::default());
        live.swap_proposal(prepare(preview), None, revoked.clone())
            .unwrap();
        revoked.revoke();
        if zero_velocity {
            live.note_on("keys", 69, 0.).unwrap();
        } else {
            live.note_off("keys", 69).unwrap();
        }
        callback(&mut stream, &mut block);
        if pedal {
            assert!(level(&block[384..]) > 0.01);
            live.sustain("keys", false).unwrap();
        }
        for _ in 0..4 {
            callback(&mut stream, &mut block);
        }
        assert_eq!(
            level(&block),
            0.,
            "pedal={pedal}, zero_velocity={zero_velocity}"
        );
    }
}

#[test]
fn queued_preview_and_beat_seek_only_reach_the_accepted_tempo() {
    use nada_core::live::{Live, ProposalToken};
    use std::sync::Arc;
    let (mut live, mut stream) = Live::null(keys(120., 0.));
    let mut block = [[0.; 2]; 256];
    live.seek_beat(2.5).unwrap();
    callback(&mut stream, &mut block);
    let revoked = Arc::new(ProposalToken::default());
    live.swap_proposal(keys(72., 0.), None, revoked.clone())
        .unwrap();
    live.seek_beat(4.).unwrap();
    revoked.revoke();
    callback(&mut stream, &mut block);
    assert_eq!(live.sounding_tempo_bpm(), 120.);
    assert_eq!(live.position_beats(), 2.5);
    assert_eq!(live.position(), 60_000);

    live.swap(keys(90., 0.)).unwrap();
    live.seek_beat(1.5).unwrap();
    assert_eq!(live.sounding_tempo_bpm(), 120.);
    callback(&mut stream, &mut block);
    assert_eq!(live.sounding_tempo_bpm(), 90.);
    assert_eq!(live.position_beats(), 1.5);
    assert_eq!(live.position(), 48_000);
}

#[test]
fn tagged_comparison_at_one_bpm_uses_fresh_delay_state_within_a_callback() {
    use nada_core::live::{ListenReceipt, Live};
    use std::time::{Duration, Instant};

    let prepare =
        |text: &str| Engine::prepare(&Project::parse(text).unwrap(), Path::new("."), None).unwrap();
    let song =
        "tempo_bpm=1\norder=['lead']\n[tracks.lead.instrument]\nkind='synth'\nparams={attack_ms=0}";
    let delays = "\n[[tracks.lead.fx]]\nkind='delay'\nname='one'\nparams={mix=0.25}\n[[tracks.lead.fx]]\nkind='delay'\nname='two'\nparams={mix=0.25}";
    let notes = "\n[[tracks.lead.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='0.5 C3 .25 0.8'";
    let mut block = [[0.; 2]; 512];
    let cue = 1_440_000;
    let mut fastest = Duration::MAX;
    for tag in 1..=3 {
        let (mut live, mut stream) = Live::null(prepare(song));
        live.note_on("lead", 69, 0.9).unwrap();
        callback(&mut stream, &mut block);
        assert!(level(&block) > 0.01);
        live.swap_and_listen(
            prepare(&format!("{song}{delays}")),
            cue,
            ListenReceipt::Audible(tag),
        )
        .unwrap();
        let start = Instant::now();
        callback(&mut stream, &mut block);
        fastest = fastest.min(start.elapsed());
        assert_eq!(live.position(), cue + block.len() as u64);
        assert_eq!(live.take_rendered_listen(), None);
        assert_eq!(level(&block[384..]), 0.);
    }
    assert!(
        fastest < Duration::from_millis(15),
        "comparison callback took {fastest:?}"
    );

    let (mut live, mut stream) = Live::null(prepare(song));
    live.swap_and_listen(
        prepare(&format!("{song}{delays}{notes}")),
        cue,
        ListenReceipt::Voice(4),
    )
    .unwrap();
    callback(&mut stream, &mut block);
    assert_eq!(live.take_rendered_listen(), Some(4));
}

#[test]
fn journey_listening_deck_rings_beside_the_new_project_and_retires_off_callback() {
    use nada_core::{SAMPLE_RATE, live::Live};
    let song = || {
        let project = Project::parse("order=['fluit']\n[tracks.fluit.instrument]\nkind='synth'\n[[tracks.fluit.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=12\nnotes='0 C3 12 0.9'").unwrap();
        Engine::prepare(&project, Path::new("."), None).unwrap()
    };
    let (mut live, mut stream) = Live::null(song());
    live.play().unwrap();
    let mut warm = vec![[0.; 2]; 6000];
    callback(&mut stream, &mut warm);
    assert!(level(&warm) > 0.01);
    let (mut reference, mut reference_stream) = Live::null(song());
    reference.play().unwrap();
    callback(&mut reference_stream, &mut warm);
    let mut expected = [[0.; 2]; 128];
    callback(&mut reference_stream, &mut expected);
    live.journey_l_cut(true).unwrap();
    let mut first = [[0.; 2]; 128];
    callback(&mut stream, &mut first);
    for (a, b) in first.iter().zip(expected) {
        assert!(
            (a[0] - b[0]).abs() < 0.00005,
            "preview transition doubled its outgoing sample"
        );
    }
    live.swap(Engine::prepare(&Project::default(), Path::new("."), None).unwrap())
        .unwrap();
    live.reset_project().unwrap();
    let mut out = vec![[0.; 2]; SAMPLE_RATE as usize * 2];
    callback(&mut stream, &mut out);
    assert!(level(&out[..12000]) > 0.01);
    assert!(level(&out[60000..72000]) > 0.0005);
    assert_eq!(level(&out[86400..]), 0.);
    CALLS.set(Some(0));
    DEALLOCS.set(0);
    let serviced = live.check();
    CALLS.set(None);
    serviced.unwrap();
    assert!(DEALLOCS.get() > 0);
}

#[test]
fn sub808_legato_retrigger_duck_and_release_are_heap_silent() {
    let project = Project::parse(
        r#"
tempo_bpm=145
alive=1
order=["bass","kit"]
[tracks.bass.instrument]
kind="sub808"
params={punch=1,grit=0.9,glide_ms=130,release_ms=350}
[[tracks.bass.clips]]
kind="notes"
start_beats=0
length_beats=2
loop_beats=1
notes="0 F2 .5 1\n.375 Ab3 .25 .8\n.75 F2 .25 .9"
[tracks.kit.instrument]
kind="kit"
[[tracks.kit.clips]]
kind="notes"
start_beats=0
length_beats=2
loop_beats=1
notes="0 C2 .1 1\n.75 C2 .1 1"
"#,
    )
    .unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let (mut live, mut output) = nada_core::live::Live::null(engine);
    live.play().unwrap();
    let mut block = [[0.0; 2]; 512];
    let mut peak = 0.0_f32;
    CALLS.set(Some(0));
    DEALLOCS.set(0);
    for _ in 0..96 {
        output.render(&mut block);
        peak = peak.max(level(&block));
    }
    assert_eq!((CALLS.replace(None), DEALLOCS.get()), (Some(0), 0));
    assert!(peak > 0.1);
}

#[test]
fn modern_kits_and_transport_locked_clay_run_without_allocating_or_freeing() {
    for style in ["nacht_808", "fluister_groove", "metaal_en_glas"] {
        let project = Project::parse(&format!(
            r#"
tempo_bpm = 155
order = ["kit", "clay"]
[tracks.kit.instrument]
kind = "kit"
params = {{style="{style}", clip=0.8}}
[[tracks.kit.clips]]
kind = "notes"
start_beats=0
length_beats=9
loop_beats=0.5
notes="0 C2 0.1 1\n0 F#2 0.1 0.8\n0.125 A#2 0.1 0.7\n0.25 D2 0.1 1"
[tracks.clay.instrument]
kind = "kala"
params = {{matter="clay",tegenstem="3/8",density=0.6}}
[tracks.clay.automation]
"instrument.tegenstem"=[[1,0],[2,"1/4"],[3,3],[4,2]]
[[master.fx]]
kind = "drum_clip"
name = "Druk"
params = {{clip=0.85}}
"#
        ))
        .unwrap();
        let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
        let (mut live, mut output) = nada_core::live::Live::null(engine);
        live.play().unwrap();
        let mut block = [[0.; 2]; 251];
        let mut peak = 0.0_f32;
        DEALLOCS.set(0);
        CALLS.set(Some(0));
        for _ in 0..660 {
            output.render(&mut block);
            peak = peak.max(level(&block));
        }
        let calls = CALLS.replace(None).unwrap();
        let frees = DEALLOCS.get();
        assert_eq!((calls - frees, frees), (0, 0), "{style}");
        assert!(peak > 0.02);
    }
}
