use nada_core::{PROJECT_FILE, Session, live::Live};
use std::{
    fs::File,
    io::Read,
    path::Path,
    thread,
    time::{Duration, SystemTime},
};

#[derive(PartialEq)]
struct Snapshot {
    text: String,
    modified: Option<SystemTime>,
}
impl Snapshot {
    fn read(path: &Path) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let modified = file.metadata().ok().and_then(|m| m.modified().ok());
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(|e| e.to_string())?;
        Ok(Self { text, modified })
    }
}

pub(super) fn play(dir: &Path, device: Option<&str>) -> Result<(), String> {
    let path = dir.join(PROJECT_FILE);
    let mut previous = Snapshot::read(&path)?;
    let mut session = Session::from_text(dir, &previous.text)?;
    let engine = session.engine(None)?;
    let duration = engine.duration();
    let mut live = Live::open(engine, device)?;
    let set_loop = |live: &mut Live, n| live.loop_range((n > 0).then_some(0..n));
    set_loop(&mut live, duration)?;
    live.play()?;
    eprintln!(
        "Looping. Watching {}. Press Ctrl+C to stop.",
        path.display()
    );
    let mut pending = false;
    let mut last_error = None;
    loop {
        thread::sleep(Duration::from_millis(40));
        live.check()?;
        match Snapshot::read(&path) {
            Ok(next) => {
                last_error = None;
                if next != previous {
                    previous = next;
                    pending = true;
                } else if pending {
                    // A truncate-and-rewrite can briefly look like a valid empty arrangement.
                    pending = false;
                    match session.refresh(&previous.text).and_then(|next| {
                        let engine = next.engine(None)?;
                        Ok((next, engine))
                    }) {
                        Ok((next, engine)) => {
                            let end = engine.duration();
                            live.swap_with_history(engine)?;
                            set_loop(&mut live, end)?;
                            session = next;
                            eprintln!("Playing updated project.");
                        }
                        Err(e) => eprintln!("Edit rejected. Continuing previous project.\n{e}"),
                    }
                }
            }
            Err(e) => {
                if last_error.as_ref() != Some(&e) {
                    eprintln!("{e}");
                }
                last_error = Some(e);
                pending = false;
            }
        }
    }
}
