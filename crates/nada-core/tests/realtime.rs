//! Count allocator calls on the rendering thread, including at note-on and clip
//! boundaries. Other test-harness threads and off-thread preparation are excluded.
use nada_core::{Engine, PROJECT_FILE, Project};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    path::Path,
};

thread_local! { static CALLS:Cell<Option<usize>>=const { Cell::new(None) }; }
struct Counting;
fn count() {
    CALLS.with(|n| {
        if let Some(v) = n.get() {
            n.set(Some(v + 1))
        }
    });
}

// SAFETY: every allocation and deallocation is delegated unchanged to System.
// The counter lives in const-initialized thread-local storage and never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn prepared_renderer_neither_allocates_nor_frees_across_entire_arrangement() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
    let p = Project::parse(&std::fs::read_to_string(dir.join(PROJECT_FILE)).unwrap()).unwrap();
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
fn level(wave: &[[f32; 2]]) -> f32 {
    wave.iter().flatten().map(|x| x.abs()).fold(0., f32::max)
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
    assert_eq!(level(&frames), 0.);
    live.loop_range(None).unwrap();
    live.seek(18000).unwrap();
    live.play().unwrap();
    live.note_on("keys", 69, 1.).unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(live.position(), 18512);
    assert!(level(&frames) > 0.03);
    assert!(
        frames.iter().all(|f| f[0] == 0.),
        "held pan automation follows the seek"
    );
    live.note_off("keys", 69).unwrap();
    callback(&mut null, &mut frames);
    assert_eq!(level(&frames[145..]), 0.);
    assert!(live.note_on("absent", 60, 1.).is_err());
    assert!(live.note_on("keys", 128, 1.).is_err());
}

#[test]
fn prepared_swap_crossfades_each_sample_and_keeps_beat_across_a_tempo_change() {
    let mut first = keys(120., 0.);
    let mut second = keys(240., -18.);
    let mut reference = [[0.; 2]; 1500];
    let mut replacement = reference;
    first.render(&mut reference);
    second.render(&mut replacement);
    let (mut live, mut null) = nada_core::live::Live::null(keys(120., 0.));
    live.play().unwrap();
    let mut intro = [[0.; 2]; 600];
    callback(&mut null, &mut intro);
    let mut next = keys(240., -18.);
    next.render(&mut intro[..300]);
    live.swap(next).unwrap();
    let mut result = [[0.; 2]; 800];
    callback(&mut null, &mut result);
    assert_eq!(live.position(), 1100);
    for (n, f) in result.iter().enumerate() {
        let t = (n as f32 / 480.).min(1.);
        for ch in 0..2 {
            let want =
                reference[600 + n][ch] + (replacement[300 + n][ch] - reference[600 + n][ch]) * t;
            assert!((want - f[ch]).abs() < 1e-6, "frame {n}");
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
}

#[test]
fn audition_uses_the_same_output_and_retires_audio_outside_the_callback() {
    use std::sync::Arc;
    let (mut live, mut null) = nada_core::live::Live::null(keys(120., 0.));
    let mut block = [[0.; 2]; 128];
    live.audition(Some(Arc::from(vec![[0.4, -0.8]; 160])))
        .unwrap();
    callback(&mut null, &mut block);
    assert_eq!(block[0], [0.2, -0.4]);
    assert_eq!(live.position(), 0);
    assert_eq!(live.take_peak(None), Some([0.2, 0.4]));
    callback(&mut null, &mut block);
    assert_eq!(block[31], [0.2, -0.4]);
    assert_eq!(block[32], [0.; 2]);
    live.audition(None).unwrap();
    callback(&mut null, &mut block);
    assert!(block.iter().all(|f| *f == [0.; 2]));
    live.check().unwrap();
}
