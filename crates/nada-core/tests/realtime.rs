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
