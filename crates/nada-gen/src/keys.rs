use crate::{Provider, Result};
use etcetera::BaseStrategy;
use serde::Serialize;
use std::env::{self, VarError};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const STABILITY_API_KEY: &str = "STABILITY_API_KEY";
pub const ELEVENLABS_API_KEY: &str = "ELEVENLABS_API_KEY";
pub const FAL_KEY: &str = "FAL_KEY";
pub const GEMINI_API_KEY: &str = "GEMINI_API_KEY";
pub const ANTHROPIC_API_KEY: &str = "ANTHROPIC_API_KEY";
pub const OPENAI_API_KEY: &str = "OPENAI_API_KEY";

pub const KNOWN_KEY_SPECS: &[(&str, &str, &str)] = &[
    (
        STABILITY_API_KEY,
        "Stability Audio",
        "https://platform.stability.ai/account/keys",
    ),
    (
        ELEVENLABS_API_KEY,
        "ElevenLabs Sound Effects",
        "https://elevenlabs.io/app/settings/api-keys",
    ),
    (FAL_KEY, "fal.ai Audio", "https://fal.ai/dashboard/keys"),
    (
        GEMINI_API_KEY,
        "Google Gemini & Lyria RealTime",
        "https://aistudio.google.com/apikey",
    ),
    (
        ANTHROPIC_API_KEY,
        "Anthropic Claude",
        "https://console.anthropic.com/settings/keys",
    ),
    (
        OPENAI_API_KEY,
        "OpenAI",
        "https://platform.openai.com/api-keys",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    Env,
    File,
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyStatus {
    pub name: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    pub present: bool,
    pub source: KeySource,
}

/// Loaded Nada API keys across all supported sound-generation and AI-assistant providers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyStore {
    pub stability_api_key: Option<String>,
    pub elevenlabs_api_key: Option<String>,
    pub fal_key: Option<String>,
    pub gemini_api_key: Option<String>,
    pub anthropic_api_key: Option<String>,
    pub openai_api_key: Option<String>,
}

impl KeyStore {
    /// Path to `keys.toml`, respecting `NADA_CONFIG_DIR` before falling back to XDG/OS config dir.
    pub fn config_path() -> Option<PathBuf> {
        if let Some(dir) = env::var_os("NADA_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
            return Some(PathBuf::from(dir).join("keys.toml"));
        }
        Some(
            etcetera::choose_base_strategy()
                .ok()?
                .config_dir()
                .join("nada")
                .join("keys.toml"),
        )
    }

    /// Load all known keys from environment variables (preferred) and `keys.toml`.
    pub fn load() -> Result<Self> {
        Self::load_from(Self::config_path().as_deref())
    }

    /// Load all known keys from environment variables and an explicit `keys.toml` path.
    pub fn load_from(path: Option<&Path>) -> Result<Self> {
        Ok(Self {
            stability_api_key: key_from_sources(
                STABILITY_API_KEY,
                env::var(STABILITY_API_KEY),
                path,
            )?,
            elevenlabs_api_key: key_from_sources(
                ELEVENLABS_API_KEY,
                env::var(ELEVENLABS_API_KEY),
                path,
            )?,
            fal_key: key_from_sources(FAL_KEY, env::var(FAL_KEY), path)?,
            gemini_api_key: key_from_sources(GEMINI_API_KEY, env::var(GEMINI_API_KEY), path)?,
            anthropic_api_key: key_from_sources(
                ANTHROPIC_API_KEY,
                env::var(ANTHROPIC_API_KEY),
                path,
            )?,
            openai_api_key: key_from_sources(OPENAI_API_KEY, env::var(OPENAI_API_KEY), path)?,
        })
    }

    /// Look up a key by environment variable name.
    pub fn get(&self, name: &str) -> Option<&str> {
        match name {
            STABILITY_API_KEY => self.stability_api_key.as_deref(),
            ELEVENLABS_API_KEY => self.elevenlabs_api_key.as_deref(),
            FAL_KEY => self.fal_key.as_deref(),
            GEMINI_API_KEY => self.gemini_api_key.as_deref(),
            ANTHROPIC_API_KEY => self.anthropic_api_key.as_deref(),
            OPENAI_API_KEY => self.openai_api_key.as_deref(),
            _ => None,
        }
    }

    /// Look up the loaded key for an explicit sound-generation provider.
    pub fn for_provider(&self, provider: Provider) -> Option<&str> {
        match provider {
            Provider::Stability => self.stability_api_key.as_deref(),
            Provider::ElevenLabs => self.elevenlabs_api_key.as_deref(),
            Provider::Fal => self.fal_key.as_deref(),
            Provider::Lyria => self.gemini_api_key.as_deref(),
            Provider::Auto => None,
        }
    }

    /// Save or update a single key in `keys.toml` with `0600` permissions on Unix,
    /// preserving existing comments and other keys. Never echoes secret values in errors.
    pub fn save_key(name: &str, value: &str) -> std::result::Result<PathBuf, String> {
        let path = Self::config_path()
            .ok_or_else(|| "Could not determine Nada's config directory".to_owned())?;
        Self::save_key_at(&path, name, value)
    }

    /// Save or update multiple keys atomically in `keys.toml`.
    pub fn save_keys(entries: &[(&str, &str)]) -> std::result::Result<PathBuf, String> {
        let path = Self::config_path()
            .ok_or_else(|| "Could not determine Nada's config directory".to_owned())?;
        Self::save_keys_at(&path, entries)
    }

    /// Remove a single key from `keys.toml`, preserving existing comments and other keys.
    pub fn remove_key(name: &str) -> std::result::Result<PathBuf, String> {
        let path = Self::config_path()
            .ok_or_else(|| "Could not determine Nada's config directory".to_owned())?;
        Self::remove_key_at(&path, name)
    }

    /// Save or update a single key at an explicit `keys.toml` path.
    pub fn save_key_at(
        path: &Path,
        name: &str,
        value: &str,
    ) -> std::result::Result<PathBuf, String> {
        Self::save_keys_at(path, &[(name, value)])
    }

    /// Save or update multiple keys at an explicit `keys.toml` path.
    pub fn save_keys_at(
        path: &Path,
        entries: &[(&str, &str)],
    ) -> std::result::Result<PathBuf, String> {
        for &(name, value) in entries {
            validate_key_name(name)?;
            validate_key_value(name, value)?;
        }
        let existing = read_existing_toml(path)?;
        let mut content = existing;
        for &(name, value) in entries {
            let trimmed = value.trim();
            content = upsert_toml_string_key(&content, name, trimmed);
        }
        // Verify resulting TOML parses cleanly before writing (never echo secret values).
        content
            .parse::<toml::Table>()
            .map_err(|_| format!("Generated invalid TOML for {}", path.display()))?;
        write_private_file(path, &content)?;
        Ok(path.to_path_buf())
    }

    /// Remove a key from an explicit `keys.toml` path, preserving comments and other keys.
    pub fn remove_key_at(path: &Path, name: &str) -> std::result::Result<PathBuf, String> {
        validate_key_name(name)?;
        let existing = read_existing_toml(path)?;
        if existing.is_empty() {
            return Ok(path.to_path_buf());
        }
        let updated = remove_toml_key(&existing, name);
        updated
            .parse::<toml::Table>()
            .map_err(|_| format!("Generated invalid TOML for {}", path.display()))?;
        write_private_file(path, &updated)?;
        Ok(path.to_path_buf())
    }

    /// Report presence and source (`env`, `file`, or `missing`) for all known Nada keys.
    pub fn status() -> Vec<KeyStatus> {
        Self::status_at(Self::config_path().as_deref())
    }

    /// Report presence and source for all known Nada keys using an explicit `keys.toml` path.
    pub fn status_at(path: Option<&Path>) -> Vec<KeyStatus> {
        let table = path
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|text| text.parse::<toml::Table>().ok());
        KNOWN_KEY_SPECS
            .iter()
            .map(|&(name, label, url)| {
                let in_env = env::var(name).is_ok_and(|v| is_valid_key(v.trim()));
                let in_file = table.as_ref().is_some_and(|t| {
                    t.get(name)
                        .and_then(toml::Value::as_str)
                        .is_some_and(|v| is_valid_key(v.trim()))
                });
                let source = if in_env {
                    KeySource::Env
                } else if in_file {
                    KeySource::File
                } else {
                    KeySource::Missing
                };
                KeyStatus {
                    name,
                    label,
                    url,
                    present: source != KeySource::Missing,
                    source,
                }
            })
            .collect()
    }
}

pub fn config_path() -> Option<PathBuf> {
    KeyStore::config_path()
}

pub fn api_key(name: &str) -> Result<Option<String>> {
    key_from_sources(name, env::var(name), config_path().as_deref())
}

pub fn setting(name: &str) -> Result<Option<String>> {
    value_from_sources(name, env::var(name), config_path().as_deref())
}

pub(crate) fn key_details(provider: Provider) -> (&'static str, &'static str) {
    match provider {
        Provider::Stability => (
            STABILITY_API_KEY,
            "https://platform.stability.ai/account/keys",
        ),
        Provider::ElevenLabs => (
            ELEVENLABS_API_KEY,
            "https://elevenlabs.io/app/settings/api-keys",
        ),
        Provider::Fal => (FAL_KEY, "https://fal.ai/dashboard/keys"),
        Provider::Lyria => (GEMINI_API_KEY, "https://aistudio.google.com/apikey"),
        Provider::Auto => unreachable!("key lookup requires an explicit provider"),
    }
}

pub(crate) fn load_key(provider: Provider) -> Result<Option<String>> {
    let (name, _) = key_details(provider);
    api_key(name)
}

pub(crate) fn key_from_sources(
    name: &str,
    env_key: std::result::Result<String, VarError>,
    path: Option<&Path>,
) -> Result<Option<String>> {
    if let Some(value) = value_from_sources(name, env_key, path)? {
        let value = value.trim();
        if !is_valid_key(value) {
            return Err(format!("{name} must be a nonempty API key without whitespace").into());
        }
        return Ok(Some(value.to_owned()));
    }
    Ok(None)
}

pub(crate) fn value_from_sources(
    name: &str,
    env_key: std::result::Result<String, VarError>,
    path: Option<&Path>,
) -> Result<Option<String>> {
    match env_key {
        Ok(value) if !value.trim().is_empty() => return Ok(Some(value)),
        Err(VarError::NotUnicode(_)) => return Err(format!("{name} contains invalid text").into()),
        _ => {}
    }
    let Some(path) = path else {
        return Ok(None);
    };
    let content = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(format!("Could not read {}", path.display()).into()),
    };
    let table: toml::Table = content
        .parse()
        .map_err(|_| format!("Invalid TOML in {}", path.display()))?;
    match table.get(name) {
        Some(toml::Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("{name} must be a TOML string in {}", path.display()).into()),
        None => Ok(None),
    }
}

fn is_valid_key(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn validate_key_name(name: &str) -> std::result::Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err("Key name must be a nonempty ASCII identifier".to_owned());
    }
    Ok(())
}

fn validate_key_value(name: &str, value: &str) -> std::result::Result<(), String> {
    let trimmed = value.trim();
    if !is_valid_key(trimmed) {
        return Err(format!(
            "{name} must be a nonempty API key without whitespace"
        ));
    }
    Ok(())
}

fn read_existing_toml(path: &Path) -> std::result::Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            text.parse::<toml::Table>()
                .map_err(|_| format!("Invalid TOML in {}", path.display()))?;
            Ok(text)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(_) => Err(format!("Could not read {}", path.display())),
    }
}

fn toml_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\u{0008}' => escaped.push_str("\\b"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\u{000C}' => escaped.push_str("\\f"),
            '\r' => escaped.push_str("\\r"),
            c if c.is_control() => {
                use std::fmt::Write;
                let _ = write!(escaped, "\\u{:04X}", c as u32);
            }
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    escaped
}

fn line_matches_key(line: &str, key: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return false;
    }
    let Some((lhs, _)) = trimmed.split_once('=') else {
        return false;
    };
    let lhs = lhs.trim();
    lhs == key || lhs == format!("\"{key}\"") || lhs == format!("'{key}'")
}

fn inline_comment(line: &str) -> &str {
    let Some((_, rhs)) = line.split_once('=') else {
        return "";
    };
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in rhs.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return rhs[idx..].trim_end(),
            _ => {}
        }
    }
    ""
}

fn upsert_toml_string_key(content: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    let mut in_top_level = true;
    for raw_line in content.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with('[') {
            if in_top_level && !replaced {
                lines.push(format!("{key} = {}", toml_escape(value)));
                replaced = true;
            }
            in_top_level = false;
        }
        if in_top_level && !replaced && line_matches_key(raw_line, key) {
            let comment = inline_comment(raw_line);
            if comment.is_empty() {
                lines.push(format!("{key} = {}", toml_escape(value)));
            } else {
                lines.push(format!("{key} = {} {comment}", toml_escape(value)));
            }
            replaced = true;
        } else {
            lines.push(raw_line.to_owned());
        }
    }
    if !replaced {
        lines.push(format!("{key} = {}", toml_escape(value)));
    }
    let mut result = lines.join("\n");
    if !result.is_empty() {
        result.push('\n');
    }
    result
}

fn remove_toml_key(content: &str, key: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut in_top_level = true;
    for raw_line in content.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with('[') {
            in_top_level = false;
        }
        if in_top_level && line_matches_key(raw_line, key) {
            continue;
        }
        lines.push(raw_line);
    }
    let mut result = lines.join("\n");
    if !result.is_empty() {
        result.push('\n');
    }
    result
}

fn write_private_file(path: &Path, content: &str) -> std::result::Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Invalid config path {}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|_| format!("Could not create config directory {}", parent.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }

    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut nonce = [0_u8; 8];
    let _ = getrandom::fill(&mut nonce);
    let temp = parent.join(format!(
        ".keys.toml.tmp-{}-{serial}-{:016x}",
        std::process::id(),
        u64::from_ne_bytes(nonce)
    ));

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temp)
        .map_err(|_| format!("Could not write {}", path.display()))?;
    if file.write_all(content.as_bytes()).is_err() || file.sync_all().is_err() {
        let _ = fs::remove_file(&temp);
        return Err(format!("Could not write {}", path.display()));
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))
            .map_err(|_| format!("Could not set permissions on {}", path.display()))?;
    }
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(format!("Could not update {}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "nada-gen-keys-test-{label}-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_key_preserves_comments_other_keys_and_sets_0600_permissions() {
        let dir = temp_dir("preserve");
        let path = dir.join("keys.toml");
        fs::write(
            &path,
            "# Nada API keys\nSTABILITY_API_KEY = \"old-stab\" # keep comment\nFAL_KEY = \"fal-secret\"\n",
        )
        .unwrap();

        let saved = KeyStore::save_key_at(&path, STABILITY_API_KEY, "new-stab-123").unwrap();
        assert_eq!(saved, path);
        KeyStore::save_key_at(&path, GEMINI_API_KEY, "gem-secret-456").unwrap();
        KeyStore::save_keys_at(
            &path,
            &[
                (ANTHROPIC_API_KEY, "ant-secret"),
                (OPENAI_API_KEY, "oai-secret"),
            ],
        )
        .unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# Nada API keys"));
        assert!(text.contains("# keep comment"));
        assert!(text.contains("STABILITY_API_KEY = \"new-stab-123\""));
        assert!(text.contains("FAL_KEY = \"fal-secret\""));
        assert!(text.contains("GEMINI_API_KEY = \"gem-secret-456\""));
        assert!(text.contains("ANTHROPIC_API_KEY = \"ant-secret\""));
        assert!(text.contains("OPENAI_API_KEY = \"oai-secret\""));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Verify load_from reads the saved values (ignoring env if unset).
        assert_eq!(
            key_from_sources(STABILITY_API_KEY, Err(VarError::NotPresent), Some(&path))
                .unwrap()
                .as_deref(),
            Some("new-stab-123")
        );
        assert_eq!(
            key_from_sources(GEMINI_API_KEY, Err(VarError::NotPresent), Some(&path))
                .unwrap()
                .as_deref(),
            Some("gem-secret-456")
        );
        assert_eq!(
            key_from_sources(FAL_KEY, Err(VarError::NotPresent), Some(&path))
                .unwrap()
                .as_deref(),
            Some("fal-secret")
        );

        // Removing a key preserves everything else.
        KeyStore::remove_key_at(&path, OPENAI_API_KEY).unwrap();
        assert_eq!(
            key_from_sources(OPENAI_API_KEY, Err(VarError::NotPresent), Some(&path)).unwrap(),
            None
        );
        assert_eq!(
            key_from_sources(ANTHROPIC_API_KEY, Err(VarError::NotPresent), Some(&path))
                .unwrap()
                .as_deref(),
            Some("ant-secret")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_key_rejects_invalid_values_without_echoing_secret() {
        let dir = temp_dir("invalid");
        let path = dir.join("keys.toml");
        let secret = "super-secret with-space";
        let err = KeyStore::save_key_at(&path, FAL_KEY, secret).unwrap_err();
        assert!(!err.contains("super-secret"));
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_key_escapes_toml_special_characters_and_inserts_before_sections() {
        let dir = temp_dir("escape");
        let path = dir.join("keys.toml");
        fs::write(&path, "# header\n[extra]\nFAL_KEY = \"nested\"\n").unwrap();
        let tricky = r#"sk-"quote"\slash#hash'tick=eq$dollar"#;
        KeyStore::save_key_at(&path, FAL_KEY, tricky).unwrap();
        let loaded = key_from_sources(FAL_KEY, Err(VarError::NotPresent), Some(&path)).unwrap();
        assert_eq!(loaded.as_deref(), Some(tricky));
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("[extra]\nFAL_KEY = \"nested\""));
        let _ = fs::remove_dir_all(&dir);
    }
}
