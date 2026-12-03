//! Immutable numbered text snapshots and a small cursor. A pending index makes
//! recovery unambiguous if the process exits between the two atomic renames.
use crate::{PROJECT_FILE, Project, Session};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

const INDEX: &str = "index.toml";
const PENDING: &str = "pending.toml";
const STAGED_PROJECT: &str = "project.next.toml";

#[derive(Default, Deserialize, Serialize)]
struct Index {
    revisions: Vec<u64>,
    cursor: usize,
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    // The caller owns the project lock. Keep temp and destination on one filesystem.
    for index in 0.. {
        let tmp = path.with_extension(format!("nada-{}-{index}.tmp", std::process::id()));
        let mut file = match File::create_new(&tmp) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", tmp.display())),
        };
        let result = file
            .write_all(text.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        let result = result.and_then(|()| fs::rename(&tmp, path));
        if let Err(e) = result {
            let _ = fs::remove_file(&tmp);
            return Err(format!("{}: {e}", path.display()));
        }
        return Ok(());
    }
    unreachable!("temporary file counter exhausted")
}
fn revision(dir: &Path, id: u64) -> PathBuf {
    dir.join(format!("{id:012}.toml"))
}
fn snapshot(dir: &Path, id: u64) -> Result<String, String> {
    let path = revision(dir, id);
    read(&path)?.ok_or_else(|| format!("{}: missing history snapshot", path.display()))
}
fn index(text: &str) -> Result<Index, String> {
    let idx: Index = toml::from_str(text).map_err(|e| format!("revision index: {e}"))?;
    if idx.cursor >= idx.revisions.len() {
        return Err("revision index: cursor outside history".into());
    }
    Ok(idx)
}
fn append(dir: &Path, idx: &mut Index, text: &str) -> Result<(), String> {
    let mut id = idx.revisions.iter().copied().max().unwrap_or(0);
    // Branches and interrupted saves may have left higher snapshot numbers.
    loop {
        id = id.checked_add(1).ok_or("revision numbers exhausted")?;
        let path = revision(dir, id);
        match File::create_new(&path) {
            Ok(mut f) => {
                f.write_all(text.as_bytes())
                    .and_then(|()| f.sync_all())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    idx.revisions.truncate(idx.cursor + 1);
    idx.revisions.push(id);
    idx.cursor = idx.revisions.len() - 1;
    Ok(())
}

/// A project history locked against concurrent commits, undo and redo.
pub struct ProjectHistory {
    project: PathBuf,
    store: PathBuf,
    _lock: File,
    idx: Index,
    current: Option<String>,
}
impl ProjectHistory {
    pub fn read(dir: &Path) -> Result<Self, String> {
        Self::open(dir, false)
    }

    /// The on-disk project (including direct edits) and every indexed undo/redo revision.
    pub fn reachable_projects(&self) -> impl Iterator<Item = Result<Project, String>> + '_ {
        self.current
            .iter()
            .map(|text| Project::parse(text))
            .chain(self.idx.revisions.iter().map(|id| {
                let text = snapshot(&self.store, *id)?;
                Project::parse(&text)
            }))
    }

    fn open(dir: &Path, create: bool) -> Result<Self, String> {
        let store = dir.join(".nada");
        fs::create_dir_all(&store).map_err(|e| format!("{}: {e}", store.display()))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(store.join("lock"))
            .map_err(|e| format!("open project lock: {e}"))?;
        lock.lock().map_err(|e| format!("lock project: {e}"))?;
        let project = dir.join(PROJECT_FILE);
        let current = read(&project)?;
        if !create && current.is_none() {
            return Err(format!("{}: missing project.toml", dir.display()));
        }
        let pending = store.join(PENDING);
        let head = store.join(INDEX);
        if pending
            .try_exists()
            .map_err(|e| format!("inspect pending revision: {e}"))?
        {
            let staged_project = store.join(STAGED_PROJECT);
            // A successful project rename consumes its source. This survives
            // a subsequent external edit, even one restoring the old text.
            if staged_project
                .try_exists()
                .map_err(|e| format!("inspect staged project: {e}"))?
            {
                // Drop the journal first. If interrupted here, an orphaned
                // staged document alone has no effect on the next operation.
                fs::remove_file(&pending)
                    .map_err(|e| format!("clear interrupted revision: {e}"))?;
                fs::remove_file(staged_project)
                    .map_err(|e| format!("clear staged project: {e}"))?;
            } else {
                fs::rename(&pending, &head).map_err(|e| format!("recover revision index: {e}"))?;
            }
        }
        let idx = read(&head)?
            .map(|s| index(&s))
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            project,
            store,
            _lock: lock,
            idx,
            current,
        })
    }
    // An invalid direct edit stays on disk until explicitly replaced. It must
    // never become an undo/redo target.
    fn keep_external_edit(&mut self, dir: &Path) -> Result<bool, String> {
        if let Some(text) = &self.current {
            let matches = match self.idx.revisions.get(self.idx.cursor) {
                Some(id) => snapshot(&self.store, *id)? == *text,
                None => false,
            };
            if !matches {
                if validate(dir, text).is_err() {
                    return Ok(false);
                }
                append(&self.store, &mut self.idx, text)?;
            }
        }
        Ok(true)
    }
    fn apply(&self, text: &str) -> Result<(), String> {
        let state = toml::to_string(&self.idx).map_err(|e| e.to_string())?;
        let index = self.store.join(INDEX);
        let check_current = || {
            if read(&self.project)? == self.current {
                Ok(())
            } else {
                Err(String::from(
                    "project.toml changed during save; reload the project and retry",
                ))
            }
        };
        if self.current.as_deref() == Some(text) {
            check_current()?;
            return write_atomic(&index, &state);
        }

        let staged = self.store.join(STAGED_PROJECT);
        let pending = self.store.join(PENDING);
        write_atomic(&staged, text)?;
        write_atomic(&pending, &state)?;
        check_current()?;
        fs::rename(&staged, &self.project).map_err(|e| format!("publish project.toml: {e}"))?;

        // The document is committed. If index promotion is interrupted or
        // fails, open() installs the pending index before any further save.
        let _ = fs::rename(pending, index);
        Ok(())
    }
}
fn validate(dir: &Path, text: &str) -> Result<(), String> {
    // Keep syntax, schema and valid-WAV offset checks strict while tolerating missing/unavailable
    // media so users can still fix, delete or undo broken clips without getting locked out.
    Session::for_studio(dir, text).map(drop)
}

pub fn new_project(dir: &Path) -> Result<(), String> {
    new_project_from_text(dir, &Project::default().to_text()?)
}

/// Start a new history around a complete project and its existing assets.
pub fn new_project_from_text(dir: &Path, text: &str) -> Result<(), String> {
    let mut h = ProjectHistory::open(dir, true)?;
    if h.current.is_some() || !h.idx.revisions.is_empty() {
        return Err(format!("{} already contains a Nada project", dir.display()));
    }
    let session = Session::for_studio(dir, text)?;
    for sound in session
        .project
        .sounds
        .values()
        .filter(|sound| crate::journey::is_lichtstreek(sound))
    {
        let path = dir.join(&sound.file);
        if fs::symlink_metadata(&path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            crate::library::write_wav_fresh(&path, &crate::journey::lichtstreek())
                .map_err(|error| error.to_string())?;
        }
    }
    append(&h.store, &mut h.idx, text)?;
    h.apply(text)
}
/// Commit the complete candidate once, preserving its exact spelling and comments.
pub fn commit(dir: &Path, text: &str) -> Result<(), String> {
    commit_impl(dir, None, text)
}

/// Commit only if the document still matches the caller's original text.
pub fn commit_if_current(dir: &Path, original: &str, text: &str) -> Result<(), String> {
    commit_impl(dir, Some(original), text)
}

fn commit_impl(dir: &Path, original: Option<&str>, text: &str) -> Result<(), String> {
    let mut h = ProjectHistory::open(dir, false)?;
    if original.is_some() && h.current.as_deref() != original {
        return Err("project.toml changed since it was read; reload and retry".into());
    }
    validate(dir, text)?;
    h.keep_external_edit(dir)?;
    if h.current.as_deref() != Some(text) {
        append(&h.store, &mut h.idx, text)?;
    }
    h.apply(text)
}
fn step(dir: &Path, forward: bool) -> Result<(), String> {
    let mut h = ProjectHistory::open(dir, false)?;
    let valid_current = h.keep_external_edit(dir)?;
    let dest = if !valid_current && !forward && !h.idx.revisions.is_empty() {
        Some(h.idx.cursor)
    } else if forward {
        (h.idx.cursor + 1 < h.idx.revisions.len()).then_some(h.idx.cursor + 1)
    } else {
        h.idx.cursor.checked_sub(1)
    };
    let Some(i) = dest else {
        // Persist edits made directly in an editor, even at a history boundary.
        if valid_current && let Some(text) = &h.current {
            h.apply(text)?;
        }
        return Err(if forward {
            "nothing to redo"
        } else {
            "nothing to undo"
        }
        .into());
    };
    let text = snapshot(&h.store, h.idx.revisions[i])?;
    validate(dir, &text)?;
    h.idx.cursor = i;
    h.apply(&text)
}
pub fn undo(dir: &Path) -> Result<(), String> {
    step(dir, false)
}
pub fn redo(dir: &Path) -> Result<(), String> {
    step(dir, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "nada-history-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn text(&self) -> String {
            fs::read_to_string(self.0.join(PROJECT_FILE)).unwrap()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn revision_preserves_exact_text_and_undo_branches() {
        let t = Temp::new();
        new_project(&t.0).unwrap();
        let initial = t.text();
        let first = "# my spelling\r\ntempo_bpm = 110\r\nkey = 'D minor'\r\n";
        commit(&t.0, first).unwrap();
        assert!(commit(&t.0, "tempo_bpm=-4").is_err());
        assert_eq!(t.text(), first);
        undo(&t.0).unwrap();
        assert_eq!(t.text(), initial);
        redo(&t.0).unwrap();
        assert_eq!(t.text(), first);
        let external = "tempo_bpm = 99 # direct edit\n";
        fs::write(t.0.join(PROJECT_FILE), external).unwrap();
        undo(&t.0).unwrap();
        assert_eq!(t.text(), first);
        redo(&t.0).unwrap();
        assert_eq!(t.text(), external);
        undo(&t.0).unwrap();
        commit(&t.0, "tempo_bpm=88").unwrap();
        assert!(redo(&t.0).is_err());
        assert_eq!(t.text(), "tempo_bpm=88");
        let history = ProjectHistory::read(&t.0).unwrap();
        let tempos: Vec<_> = history
            .reachable_projects()
            .map(|p| p.unwrap().tempo_bpm)
            .collect();
        assert!(tempos.contains(&110.) && tempos.contains(&88.));
        assert!(!tempos.contains(&99.)); // This snapshot belongs to the abandoned branch.
    }

    #[test]
    fn two_writers_publish_two_whole_revisions() {
        let t = Temp::new();
        new_project(&t.0).unwrap();
        let initial = t.text();
        let first = "tempo_bpm=81";
        let second = "tempo_bpm=96";
        let gate = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for candidate in [first, second] {
                let gate = &gate;
                let dir = &t.0;
                scope.spawn(move || {
                    gate.wait();
                    commit(dir, candidate).unwrap();
                });
            }
        });
        let last = t.text();
        undo(&t.0).unwrap();
        let previous = t.text();
        assert!((last == first && previous == second) || (last == second && previous == first));
        undo(&t.0).unwrap();
        assert_eq!(t.text(), initial);
    }

    #[test]
    fn invalid_external_edit_does_not_block_earlier_history() {
        let t = Temp::new();
        new_project(&t.0).unwrap();
        commit(&t.0, "tempo_bpm=90").unwrap();
        fs::write(t.0.join(PROJECT_FILE), "tempo_bpm=-9").unwrap();
        undo(&t.0).unwrap();
        assert_eq!(t.text(), "tempo_bpm=90");
        fs::write(t.0.join(PROJECT_FILE), "unfinished = ").unwrap();
        commit(&t.0, "tempo_bpm=99").unwrap();
        undo(&t.0).unwrap();
        assert_eq!(t.text(), "tempo_bpm=90");
    }

    #[test]
    fn metadata_failure_after_publication_preserves_commit_despite_external_revert() {
        let t = Temp::new();
        new_project(&t.0).unwrap();
        let initial = t.text();
        let candidate = "tempo_bpm=120";
        let mut h = ProjectHistory::open(&t.0, false).unwrap();
        append(&h.store, &mut h.idx, candidate).unwrap();
        let index = h.store.join(INDEX);
        fs::remove_file(&index).unwrap();
        fs::create_dir(&index).unwrap(); // force the final metadata rename to fail
        h.apply(candidate).unwrap();
        assert_eq!(t.text(), candidate);
        assert!(h.store.join(PENDING).is_file());
        assert!(!h.store.join(STAGED_PROJECT).exists());
        drop(h);
        fs::remove_dir(index).unwrap();

        fs::write(t.0.join(PROJECT_FILE), &initial).unwrap();
        undo(&t.0).unwrap();
        assert_eq!(t.text(), candidate);
        undo(&t.0).unwrap();
        assert_eq!(t.text(), initial);
    }
    #[test]
    fn crash_before_publication_leaves_original_revision_as_external_edit_parent() {
        let t = Temp::new();
        new_project(&t.0).unwrap();
        let initial = t.text();
        let mut h = ProjectHistory::open(&t.0, false).unwrap();
        let unpublished = "tempo_bpm=100";
        append(&h.store, &mut h.idx, unpublished).unwrap();
        write_atomic(&h.store.join(STAGED_PROJECT), unpublished).unwrap();
        write_atomic(&h.store.join(PENDING), &toml::to_string(&h.idx).unwrap()).unwrap();
        drop(h);
        let external = "tempo_bpm=99";
        fs::write(t.0.join(PROJECT_FILE), external).unwrap();
        undo(&t.0).unwrap();
        assert_eq!(t.text(), initial);
        redo(&t.0).unwrap();
        assert_eq!(t.text(), external);
    }

    #[test]
    fn commit_undo_redo_tolerate_missing_wavs_while_rejecting_invalid_schema() {
        let t = Temp::new();
        new_project(&t.0).unwrap();
        let initial = t.text();
        let missing = r#"
order = ["one"]
[sounds.gone]
file = "sounds/missing.wav"
[[tracks.one.clips]]
kind = "audio"
sound = "gone"
start_beats = 0
length_beats = 1
"#;
        // Missing WAV is tolerated so users can edit/fix/delete broken clips.
        commit(&t.0, missing).unwrap();
        assert_eq!(t.text(), missing);
        undo(&t.0).unwrap();
        assert_eq!(t.text(), initial);
        redo(&t.0).unwrap();
        assert_eq!(t.text(), missing);
        // Invalid syntax/schema is still rejected strictly.
        assert!(
            commit(
                &t.0,
                &missing.replace("length_beats = 1", "length_beats = 0")
            )
            .is_err()
        );
    }
}
