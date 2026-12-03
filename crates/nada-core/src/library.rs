//! Portable, self-contained Library bundles and prepared project imports.
mod bundle;
mod import;
#[cfg(test)]
mod tests;

use crate::{Frame, Project, project::Sound, rigs::SoundCraftSpec};
pub use import::{LoadMode, PreparedImport, StagedAsset};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fmt, fs, io,
    path::{Component, Path, PathBuf},
    str::FromStr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ENTRY: &str = "entry.toml";
const RECENT_ENTRY: &str = ".recent-entry.toml";
const PREVIEW: &str = "preview.wav";
const RECENT_LIMIT: usize = 20;
const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LibraryId(String);

impl LibraryId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn from_name(name: &str, number: usize) -> Self {
        Self(numbered_leaf("n-", &slug(name), number, ""))
    }
}

impl fmt::Display for LibraryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LibraryId {
    type Err = LibraryError;

    fn from_str(id: &str) -> Result<Self> {
        let valid = id.len() <= 64
            && id.strip_prefix("n-").is_some_and(|slug| {
                slug.split('-').all(|segment| {
                    !segment.is_empty()
                        && segment
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                })
            });
        if !valid {
            return Err(LibraryError::InvalidId(id.into()));
        }
        Ok(Self(id.into()))
    }
}

impl TryFrom<String> for LibraryId {
    type Error = LibraryError;
    fn try_from(id: String) -> Result<Self> {
        id.parse()
    }
}

impl From<LibraryId> for String {
    fn from(id: LibraryId) -> Self {
        id.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    Creation,
    Sample,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryOrigin {
    Kweek,
    Klanklab,
    Studio,
    Opname,
    Paint,
    #[default]
    Agent,
}

impl LibraryOrigin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Kweek => "kweek",
            Self::Klanklab => "klanklab",
            Self::Studio => "studio",
            Self::Opname => "opname",
            Self::Paint => "paint",
            Self::Agent => "agent",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub schema_version: u32,
    pub id: LibraryId,
    pub name: String,
    pub kind: LibraryKind,
    pub origin: LibraryOrigin,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub tempo_bpm: Option<f64>,
    #[serde(default)]
    pub engine: Option<String>,
    pub duration_s: f64,
    pub created_unix: u64,
    #[serde(default)]
    pub primary_track: Option<String>,
    #[serde(default)]
    pub sample_sound: Option<String>,
    #[serde(default)]
    pub craft: Option<SoundCraftSpec>,
    #[serde(default)]
    pub peaks: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct NewEntry {
    pub name: String,
    pub origin: LibraryOrigin,
    pub detail: String,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub notes: String,
}

#[derive(Clone, Debug, Default)]
pub struct LibraryFilter {
    pub query: Option<String>,
    pub kind: Option<LibraryKind>,
    pub origin: Option<LibraryOrigin>,
    pub favorite: Option<bool>,
    pub tags: Vec<String>,
    pub has_craft: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct MetaPatch {
    pub name: Option<String>,
    pub favorite: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<String>,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LibraryWarning {
    pub path: String,
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug)]
pub enum LibraryError {
    InvalidLibraryRoot,
    InvalidId(String),
    InvalidInput(String),
    UnsafePath(PathBuf),
    NotFound(LibraryId),
    MissingAsset { field: String, name: String },
    InvalidProject(String),
    InvalidBundle(String),
    Io { path: PathBuf, source: io::Error },
}

impl LibraryError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidLibraryRoot => "invalid_library_root",
            Self::InvalidId(_) => "invalid_id",
            Self::InvalidInput(_) => "invalid_input",
            Self::UnsafePath(_) => "unsafe_path",
            Self::NotFound(_) => "not_found",
            Self::MissingAsset { .. } => "missing_asset",
            Self::InvalidProject(_) => "invalid_project",
            Self::InvalidBundle(_) => "invalid_bundle",
            Self::Io { .. } => "io",
        }
    }
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLibraryRoot => {
                f.write_str("Library needs an absolute, nonempty data directory")
            }
            Self::InvalidId(id) => write!(f, "Invalid Library ID {id:?}"),
            Self::InvalidInput(message)
            | Self::InvalidProject(message)
            | Self::InvalidBundle(message) => f.write_str(message),
            Self::UnsafePath(path) => write!(f, "Unsafe Library or media path {}", path.display()),
            Self::NotFound(id) => write!(f, "No Library entry named {id}"),
            Self::MissingAsset { field, name } => write!(f, "{field}: missing asset {name:?}"),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for LibraryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

type Result<T> = std::result::Result<T, LibraryError>;

#[derive(Default)]
pub struct AssetSource<'a> {
    pub project_dir: Option<&'a Path>,
    /// Engine-rate stereo frames, keyed by project sound name. These take precedence over disk.
    pub memory_frames: BTreeMap<String, &'a [Frame]>,
}

impl<'a> AssetSource<'a> {
    pub fn from_project(dir: &'a Path) -> Self {
        Self {
            project_dir: Some(dir),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy)]
pub enum SampleInput<'a> {
    File(&'a Path),
    Frames(&'a [Frame]),
}

#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn open_default() -> Result<Self> {
        use std::env;
        if let Some(value) = env::var_os("NADA_LIBRARY_DIR") {
            let path = PathBuf::from(value);
            if !path.is_absolute() {
                return Err(LibraryError::InvalidLibraryRoot);
            }
            return Self::open(path);
        }
        let absolute_env = |key| {
            env::var_os(key)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let data = absolute_env("XDG_DATA_HOME")
            .or_else(|| {
                if cfg!(windows) {
                    absolute_env("APPDATA")
                        .or_else(|| env::home_dir().map(|home| home.join("AppData/Roaming")))
                } else {
                    let relative = if cfg!(target_os = "macos") {
                        "Library/Application Support"
                    } else {
                        ".local/share"
                    };
                    env::home_dir().map(|home| home.join(relative))
                }
            })
            .filter(|path| path.is_absolute())
            .ok_or(LibraryError::InvalidLibraryRoot)?;
        Self::open(data.join("nada/library"))
    }

    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref();
        if root.as_os_str().is_empty() {
            return Err(LibraryError::InvalidLibraryRoot);
        }
        let root = at(root, std::path::absolute(root))?;
        ensure_dir(&root)?;
        for leaf in [".staging", ".trash", ".recent"] {
            ensure_dir(&root.join(leaf))?;
        }
        for leaf in [".staging", ".trash"] {
            if let Ok(entries) = fs::read_dir(root.join(leaf)) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if fs::symlink_metadata(&path)
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(3600))
                    {
                        let _ = remove_scratch(&path);
                    }
                }
            }
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn parent(&self, recent: bool) -> PathBuf {
        if recent {
            self.root.join(".recent")
        } else {
            self.root.clone()
        }
    }

    fn bundle_dir(&self, id: &LibraryId, recent: bool) -> Result<PathBuf> {
        let path = self.parent(recent).join(id.as_str());
        match check_path(&path, true) {
            Err(LibraryError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Err(LibraryError::NotFound(id.clone()))
            }
            result => result.map(|()| path),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_creation(
        &self,
        new: NewEntry,
        project: &Project,
        tracks: &[String],
        bars: Option<(f64, f64)>,
        craft: Option<&SoundCraftSpec>,
        assets: AssetSource<'_>,
        preview_frames: Option<&[Frame]>,
    ) -> Result<LibraryEntry> {
        self.save_creation_to(
            false,
            new,
            project,
            tracks,
            bars,
            craft,
            assets,
            preview_frames,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_recent_creation(
        &self,
        new: NewEntry,
        project: &Project,
        tracks: &[String],
        bars: Option<(f64, f64)>,
        craft: Option<&SoundCraftSpec>,
        assets: AssetSource<'_>,
        preview_frames: Option<&[Frame]>,
    ) -> Result<LibraryEntry> {
        let entry = self.save_creation_to(
            true,
            new,
            project,
            tracks,
            bars,
            craft,
            assets,
            preview_frames,
        )?;
        for old in self.list_recent()?.0.into_iter().skip(RECENT_LIMIT) {
            match self.delete_recent(&old.id) {
                Ok(()) | Err(LibraryError::NotFound(_)) => (),
                Err(error) => return Err(error),
            }
        }
        Ok(entry)
    }

    #[allow(clippy::too_many_arguments)]
    fn save_creation_to(
        &self,
        recent: bool,
        new: NewEntry,
        project: &Project,
        tracks: &[String],
        bars: Option<(f64, f64)>,
        craft: Option<&SoundCraftSpec>,
        assets: AssetSource<'_>,
        preview_frames: Option<&[Frame]>,
    ) -> Result<LibraryEntry> {
        let mut entry = new.entry(LibraryKind::Creation)?;
        let stage = self.stage(&entry.id)?;
        bundle::write_creation(
            &stage.0,
            &mut entry,
            project,
            tracks,
            bars,
            craft,
            assets,
            preview_frames,
        )?;
        self.publish(&stage.0, entry, recent)
    }

    pub fn save_sample(
        &self,
        new: NewEntry,
        input: SampleInput<'_>,
        sound: &Sound,
    ) -> Result<LibraryEntry> {
        let mut entry = new.entry(LibraryKind::Sample)?;
        let stage = self.stage(&entry.id)?;
        bundle::write_sample(&stage.0, &mut entry, input, sound)?;
        self.publish(&stage.0, entry, false)
    }

    fn stage(&self, id: &LibraryId) -> Result<Scratch> {
        let parent = self.root.join(".staging");
        check_path(&parent, true)?;
        loop {
            let path = parent.join(format!("{id}.{}", nonce()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Scratch(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return at(&path, Err(error)),
            }
        }
    }

    fn publish(&self, stage: &Path, mut entry: LibraryEntry, recent: bool) -> Result<LibraryEntry> {
        let parent = self.parent(recent);
        check_path(&parent, true)?;
        for number in 1.. {
            entry.id = LibraryId::from_name(&entry.name, number);
            let dest = parent.join(entry.id.as_str());
            if exists(&dest)? {
                continue;
            }
            self.write_entry(stage, &entry)?;
            sync_dir(stage)?;
            match rename_fresh(stage, &dest) {
                Ok(()) => {
                    // After publication the complete bundle is visible, even if a directory
                    // flush fails or is unsupported by this filesystem.
                    let _ = sync_dir(&parent);
                    if let Some(source_parent) = stage.parent() {
                        let _ = sync_dir(source_parent);
                    }
                    return Ok(entry);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty
                    ) => {}
                Err(error) => return at(&dest, Err(error)),
            }
        }
        unreachable!()
    }

    fn write_entry(&self, dir: &Path, entry: &LibraryEntry) -> Result<()> {
        let text = toml::to_string(entry)
            .map_err(|error| LibraryError::InvalidBundle(error.to_string()))?;
        let temp = dir.join(format!(".entry-{}.tmp", nonce()));
        let _scratch = Scratch(temp.clone());
        use io::Write;
        let mut file = at(&temp, fs::File::create_new(&temp))?;
        at(&temp, file.write_all(text.as_bytes()))?;
        // Explicit timestamps retain subsecond order on filesystems whose automatic
        // modification timestamps are updated only at the kernel clock tick.
        at(&temp, file.set_modified(SystemTime::now()))?;
        at(&temp, file.sync_all())?;
        drop(file);
        let path = dir.join(ENTRY);
        at(&path, fs::rename(&temp, &path))
    }

    pub fn list(&self, filter: &LibraryFilter) -> Result<(Vec<LibraryEntry>, Vec<LibraryWarning>)> {
        self.scan(false, filter)
    }

    pub fn list_recent(&self) -> Result<(Vec<LibraryEntry>, Vec<LibraryWarning>)> {
        self.scan(true, &LibraryFilter::default())
    }

    fn scan(
        &self,
        recent: bool,
        filter: &LibraryFilter,
    ) -> Result<(Vec<LibraryEntry>, Vec<LibraryWarning>)> {
        let parent = self.parent(recent);
        check_path(&parent, true)?;
        let mut entries = Vec::new();
        let mut warnings = Vec::new();
        let query = filter.query.as_deref().map(str::to_lowercase);
        for item in at(&parent, fs::read_dir(&parent))? {
            let item = match item {
                Ok(item) => item,
                Err(error) => {
                    warnings.push(warning(
                        parent.clone(),
                        LibraryError::Io {
                            path: parent.clone(),
                            source: error,
                        },
                    ));
                    continue;
                }
            };
            let name = item.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = item.path();
            let result = name.to_string_lossy().parse::<LibraryId>().and_then(|id| {
                self.bundle_dir(&id, recent)
                    .and_then(|dir| bundle::read(&dir, &id, recent, false))
            });
            match result {
                Ok((entry, _)) if filter.matches(&entry, query.as_deref()) => {
                    let time = recent.then(|| {
                        let backup = path.join(RECENT_ENTRY);
                        fs::symlink_metadata(backup)
                            .or_else(|_| fs::symlink_metadata(path.join(ENTRY)))
                            .and_then(|m| m.modified())
                            .unwrap_or(UNIX_EPOCH)
                    });
                    entries.push((entry, time));
                }
                Ok(_) | Err(LibraryError::NotFound(_)) => (),
                Err(error) => warnings.push(warning(path, error)),
            }
        }
        entries.sort_by(|(a, at), (b, bt)| {
            if recent {
                std::cmp::Ordering::Equal
            } else {
                b.favorite.cmp(&a.favorite)
            }
            .then_with(|| b.created_unix.cmp(&a.created_unix))
            .then_with(|| bt.cmp(at))
            .then_with(|| a.id.cmp(&b.id))
        });
        warnings.sort_by(|a, b| (&a.path, &a.message).cmp(&(&b.path, &b.message)));
        Ok((
            entries.into_iter().map(|(entry, _)| entry).collect(),
            warnings,
        ))
    }

    pub fn get(&self, id: &LibraryId) -> Result<(LibraryEntry, Project)> {
        self.get_from(id, false)
    }

    pub fn get_recent(&self, id: &LibraryId) -> Result<(LibraryEntry, Project)> {
        self.get_from(id, true)
    }

    fn get_from(&self, id: &LibraryId, recent: bool) -> Result<(LibraryEntry, Project)> {
        bundle::read(&self.bundle_dir(id, recent)?, id, recent, true)
    }

    pub fn load_preview_frames(&self, id: &LibraryId) -> Result<Arc<[Frame]>> {
        bundle::read_preview(&self.bundle_dir(id, false)?)
    }

    pub fn load_recent_preview_frames(&self, id: &LibraryId) -> Result<Arc<[Frame]>> {
        bundle::read_preview(&self.bundle_dir(id, true)?)
    }

    pub fn patch(&self, id: &LibraryId, patch: MetaPatch) -> Result<LibraryEntry> {
        let (dir, _locked) = self.lock_bundle(id, false)?;
        let (mut entry, _) = bundle::read(&dir, id, false, false)?;
        if let Some(name) = patch.name {
            entry.name = checked_name(name)?;
        }
        if let Some(favorite) = patch.favorite {
            entry.favorite = favorite;
        }
        if let Some(tags) = patch.tags {
            entry.tags = tags;
        }
        if let Some(notes) = patch.notes {
            entry.notes = notes;
        }
        if let Some(detail) = patch.detail {
            entry.detail = detail;
        }
        self.write_entry(&dir, &entry)?;
        let _ = sync_dir(&dir);
        Ok(entry)
    }

    pub fn promote_recent(
        &self,
        id: &LibraryId,
        name_override: Option<String>,
    ) -> Result<LibraryEntry> {
        let (dir, _locked) = self.lock_bundle(id, true)?;
        let (mut entry, _) = bundle::read(&dir, id, true, true)?;
        if let Some(name) = name_override {
            entry.name = checked_name(name)?;
        }
        entry.favorite = true;
        // The recent reader uses the old metadata while a promotion is being prepared.
        // If interrupted before rename, this copy also makes a later promotion retryable.
        let previous = dir.join(RECENT_ENTRY);
        if !exists(&previous)? {
            at(&previous, fs::hard_link(dir.join(ENTRY), &previous))?;
            sync_dir(&dir)?;
        }
        let promoted = self.publish(&dir, entry, false)?;
        let dest = self.root.join(promoted.id.as_str());
        let _ = fs::remove_file(dest.join(RECENT_ENTRY));
        let _ = sync_dir(&dest);
        Ok(promoted)
    }

    pub fn delete(&self, id: &LibraryId) -> Result<()> {
        self.delete_from(id, false)
    }

    pub fn delete_recent(&self, id: &LibraryId) -> Result<()> {
        self.delete_from(id, true)
    }

    fn lock_bundle(&self, id: &LibraryId, recent: bool) -> Result<(PathBuf, fs::File)> {
        let dir = self.bundle_dir(id, recent)?;
        let document = dir.join(crate::PROJECT_FILE);
        check_path(&document, false)?;
        // Keep the lock file outside the bundle directory so Windows mandatory locks never block
        // reading project.toml or renaming/trashing the bundle directory while the lock is held.
        let locks = self.root.join(".locks");
        ensure_dir(&locks)?;
        let lock_path = locks.join(format!(
            "{}-{id}.lock",
            if recent { "recent" } else { "item" }
        ));
        if exists(&lock_path)? {
            check_path(&lock_path, false)?;
        }
        let file = at(
            &lock_path,
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path),
        )?;
        check_path(&lock_path, false)?;
        at(&lock_path, file.lock())?;
        let dir = self.bundle_dir(id, recent)?;
        let document = dir.join(crate::PROJECT_FILE);
        check_path(&document, false)?;
        Ok((dir, file))
    }

    fn delete_from(&self, id: &LibraryId, recent: bool) -> Result<()> {
        let dir = self.bundle_dir(id, recent)?;
        check_path(&dir.join(ENTRY), false)?;
        let _locked = if exists(&dir.join(crate::PROJECT_FILE))? {
            Some(self.lock_bundle(id, recent)?.1)
        } else {
            None
        };
        let trash = self.root.join(".trash");
        check_path(&trash, true)?;
        let dest = trash.join(format!("{id}.{}", nonce()));
        at(&dest, rename_fresh(&dir, &dest))?;
        let _ = sync_dir(&self.parent(recent));
        let _ = sync_dir(&trash);
        // A failed cleanup is retried by open. The item is already out of the library.
        let _ = fs::remove_dir_all(&dest);
        Ok(())
    }
}

impl NewEntry {
    fn entry(self, kind: LibraryKind) -> Result<LibraryEntry> {
        let name = checked_name(self.name)?;
        Ok(LibraryEntry {
            schema_version: SCHEMA_VERSION,
            id: LibraryId::from_name(&name, 1),
            name,
            kind,
            origin: self.origin,
            detail: self.detail,
            favorite: self.favorite,
            tags: self.tags,
            notes: self.notes,
            key: None,
            tempo_bpm: None,
            engine: None,
            duration_s: 0.0,
            created_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            primary_track: None,
            sample_sound: None,
            craft: None,
            peaks: Vec::new(),
        })
    }
}

impl LibraryFilter {
    fn matches(&self, entry: &LibraryEntry, query: Option<&str>) -> bool {
        self.kind.is_none_or(|v| entry.kind == v)
            && self.origin.is_none_or(|v| entry.origin == v)
            && self.favorite.is_none_or(|v| entry.favorite == v)
            && self.has_craft.is_none_or(|v| entry.craft.is_some() == v)
            && self.tags.iter().all(|v| {
                let tag = v.to_lowercase();
                entry.tags.iter().any(|t| t.to_lowercase() == tag)
            })
            && query.is_none_or(|q| {
                [
                    entry.name.as_str(),
                    &entry.detail,
                    &entry.notes,
                    entry.origin.as_str(),
                    entry.engine.as_deref().unwrap_or_default(),
                    entry.key.as_deref().unwrap_or_default(),
                ]
                .into_iter()
                .chain(entry.tags.iter().map(String::as_str))
                .any(|value| value.to_lowercase().contains(q))
            })
    }
}

fn checked_name(name: String) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(LibraryError::InvalidInput(
            "Give the Library entry a name".into(),
        ));
    }
    Ok(name.into())
}

fn warning(path: PathBuf, error: LibraryError) -> LibraryWarning {
    LibraryWarning {
        path: path.to_string_lossy().into_owned(),
        code: error.code(),
        message: error.to_string(),
    }
}

fn slug(name: &str) -> String {
    let slug = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    if slug.is_empty() { "item".into() } else { slug }
}

fn numbered_leaf(prefix: &str, base: &str, number: usize, extension: &str) -> String {
    let suffix = if number == 1 {
        String::new()
    } else {
        format!("-{number}")
    };
    let stem = &base[..base
        .len()
        .min(64 - prefix.len() - suffix.len() - extension.len())];
    format!("{prefix}{}{suffix}{extension}", stem.trim_end_matches('-'))
}

fn nonce() -> String {
    static NONCE: AtomicU64 = AtomicU64::new(0);
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "{}-{}-{}",
        std::process::id(),
        elapsed.as_nanos(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    )
}

fn at<T>(path: &Path, result: io::Result<T>) -> Result<T> {
    result.map_err(|source| LibraryError::Io {
        path: path.into(),
        source,
    })
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => at(path, Err(error)),
    }
}

/// Check every existing component without following symlinks.
fn check_path(path: &Path, directory: bool) -> Result<()> {
    for component in path.components() {
        if matches!(component, Component::ParentDir) {
            return Err(LibraryError::UnsafePath(path.into()));
        }
    }
    let mut ancestors: Vec<_> = path
        .ancestors()
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    while let Some(part) = ancestors.pop() {
        let meta = at(part, fs::symlink_metadata(part))?;
        if meta.file_type().is_symlink()
            || if part != path || directory {
                !meta.is_dir()
            } else {
                !meta.is_file()
            }
        {
            return Err(LibraryError::UnsafePath(part.into()));
        }
    }
    Ok(())
}

fn ensure_dir(path: &Path) -> Result<()> {
    if !exists(path)? {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            ensure_dir(parent)?;
        }
        match fs::create_dir(path) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return at(path, Err(error)),
        }
    }
    check_path(path, true)
}

fn rename_fresh(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(Into::into)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fs::rename(from, to)
}

fn sync_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    at(path, fs::File::open(path).and_then(|file| file.sync_all()))?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Publish a prepared factory sound without exposing an incomplete WAV or replacing a take.
pub(crate) fn write_wav_fresh(path: &Path, frames: &[Frame]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let temp = parent.join(format!(".paint-{}.tmp", nonce()));
    let _scratch = Scratch(temp.clone());
    bundle::write_wav(&temp, frames)?;
    at(path, rename_fresh(&temp, path))?;
    sync_dir(parent)
}

fn write_fresh(path: &Path, bytes: &[u8]) -> Result<()> {
    use io::Write;
    let mut file = at(path, fs::File::create_new(path))?;
    at(path, file.write_all(bytes).and_then(|()| file.sync_all()))
}

fn copy_fresh(source: &Path, dest: &Path) -> Result<()> {
    check_path(source, false)?;
    let mut input = at(source, fs::File::open(source))?;
    let mut output = at(dest, fs::File::create_new(dest))?;
    at(
        dest,
        io::copy(&mut input, &mut output).and_then(|_| output.sync_all()),
    )
}

fn remove_scratch(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = remove_scratch(&self.0);
    }
}

fn is_bundled_path(path: &Path, dir: &str, extension: &str) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::Normal(name)) if name == dir)
        && matches!(components.next(), Some(Component::Normal(leaf)) if Path::new(leaf).extension() == Some(OsStr::new(extension)))
        && components.next().is_none()
        && !path.to_string_lossy().contains(['\\', ':'])
}
