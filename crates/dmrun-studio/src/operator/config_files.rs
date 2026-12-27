//! Strictly sandboxed SS13 & DMRun config file discovery, structured parser,
//! atomic backup-on-save, and unified diff summary.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context};
use chrono::Utc;
use serde::{Deserialize, Serialize};

/// One parsed line / entry of an SS13 config file (`KEY value` / `# comment`) or `dmrun.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigEntry {
    pub line: usize,
    pub key: String,
    pub value: String,
    pub comment: String,
    /// One of `"bool" | "number" | "string" | "comment" | "blank"`.
    pub kind: String,
}

/// Summary metadata for a discovered config file.
#[derive(Clone, Debug, Serialize)]
pub struct ConfigFileSummary {
    pub path: String,
    pub format: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub writable: bool,
}

/// Everything under `config/`, or why it cannot be shown.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ConfigTree {
    pub files: Vec<ConfigFileSummary>,
    pub folders: Vec<String>,
    /// `config` links to this folder, which `external_storage` does not declare.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undeclared_link: Option<String>,
}

/// Full read payload for a single config file.
#[derive(Clone, Debug, Serialize)]
pub struct ConfigFilePayload {
    pub path: String,
    pub format: String,
    pub raw: String,
    pub entries: Vec<ConfigEntry>,
    pub size_bytes: u64,
    pub modified_ms: u64,
}

/// Result returned after saving a config file atomically.
#[derive(Clone, Debug, Serialize)]
pub struct ConfigSaveResult {
    pub ok: bool,
    pub path: String,
    pub format: String,
    pub backup_path: Option<String>,
    pub diff: String,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub raw: String,
    pub entries: Vec<ConfigEntry>,
}

/// Summary of an archived backup file.
#[derive(Clone, Debug, Serialize)]
pub struct BackupSummary {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    pub size_bytes: u64,
    pub modified_ms: u64,
}

const WELL_KNOWN_CONFIGS: &[&str] = &[
    "dmrun.json",
    "config/config.txt",
    "config/game_options.txt",
    "config/admins.txt",
    "config/motd.txt",
    "config/dbconfig.txt",
];

/// What Studio may write under `config/`. Everything else there can only be viewed.
const WRITABLE_EXTENSIONS: &[&str] = &[
    "txt", "json", "toml", "md", "csv", "ini", "cfg", "conf", "yml", "yaml", "xml", "html", "css", "example",
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "dmi", "dmm",
    "ogg", "mp3", "wav", "mid", "midi", "mod", "xm", "it", "s3m",
    "ttf", "otf", "woff", "woff2",
];
const BINARY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "dmi",
    "ogg", "mp3", "wav", "mid", "midi", "mod", "xm", "it", "s3m",
    "ttf", "otf", "woff", "woff2",
];
const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BACKUP_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BACKUPS_PER_INSTANCE: usize = 200;
const MAX_TREE_DEPTH: usize = 8;
const MAX_TREE_ITEMS: usize = 5000;

fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default()
}

fn is_writable_config(rel: &str) -> bool {
    WRITABLE_EXTENSIONS.contains(&extension(rel).as_str())
}

/// Returns true for sensitive database credential config paths (`*dbconfig*`).
pub fn is_dbconfig_path(rel: &str) -> bool {
    rel.to_ascii_lowercase().contains("dbconfig")
}

/// Read-only roles keep seeing the plain settings files and never the database login.
pub fn needs_edit_permission(rel: &str) -> bool {
    is_dbconfig_path(rel)
        || !matches!(extension(rel).as_str(), "txt" | "json" | "toml")
}

fn find_external_config_entry<'a>(
    external_storage: &'a BTreeMap<String, String>,
    clean_rel: &str,
) -> Option<(&'a str, &'a str)> {
    external_storage.iter().find_map(|(k, v)| {
        let is_config_scope = k == "config"
            || k.starts_with("config/")
            || (cfg!(windows)
                && (k.eq_ignore_ascii_case("config")
                    || k.to_ascii_lowercase().starts_with("config/")));
        if !is_config_scope {
            return None;
        }
        let matches = if cfg!(windows) {
            let k_low = k.to_ascii_lowercase();
            let rel_low = clean_rel.to_ascii_lowercase();
            rel_low == k_low || rel_low.starts_with(&format!("{k_low}/"))
        } else {
            clean_rel == k || clean_rel.starts_with(&format!("{k}/"))
        };
        matches.then_some((k.as_str(), v.as_str()))
    })
}

fn resolve_authorized_external_dir(
    canonical_root: &Path,
    ext_key: &str,
    ext_target: &str,
) -> anyhow::Result<PathBuf> {
    let link_path = canonical_root.join(ext_key);
    if !ext_target.is_empty() {
        let expected = crate::strip_windows_verbatim_prefix(
            fs::canonicalize(Path::new(ext_target))
                .with_context(|| format!("external config target '{ext_target}' not accessible"))?,
        );
        anyhow::ensure!(
            expected.is_dir(),
            "external config target '{ext_target}' is not a directory"
        );
        let actual = crate::strip_windows_verbatim_prefix(
            fs::canonicalize(&link_path)
                .with_context(|| format!("external config link '{ext_key}' not accessible"))?,
        );
        anyhow::ensure!(
            actual == expected,
            "external config path '{ext_key}' does not resolve to declared target '{ext_target}'"
        );
        Ok(expected)
    } else {
        let actual = crate::strip_windows_verbatim_prefix(
            fs::canonicalize(&link_path)
                .with_context(|| format!("external config path '{ext_key}' not accessible"))?,
        );
        anyhow::ensure!(
            actual.is_dir(),
            "external config path '{ext_key}' is not a directory"
        );
        anyhow::ensure!(
            actual
                .components()
                .any(|c| matches!(c, Component::Normal(_))),
            "external config path '{ext_key}' must not target filesystem root"
        );
        Ok(actual)
    }
}

/// Validate a relative config path and resolve it safely inside `game_root`.
/// Rejects absolute paths, `..`, NUL bytes, unsupported extensions/locations,
/// and symlinks pointing outside `game_root`.
pub fn resolve_sandboxed_config_path(
    game_root: &Path,
    rel_path: &str,
    allow_create: bool,
) -> anyhow::Result<(String, PathBuf)> {
    resolve_sandboxed_config_path_with_external(game_root, &BTreeMap::new(), rel_path, allow_create)
}

/// Validate a relative config path and resolve it safely inside `game_root` or an explicitly
/// declared `external_storage` target under `config` (while still rejecting any arbitrary
/// symlink traversal outside `game_root` or the declared external target, hidden files, and leaf symlinks).
pub fn resolve_sandboxed_config_path_with_external(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    rel_path: &str,
    allow_create: bool,
) -> anyhow::Result<(String, PathBuf)> {
    let clean_parts = clean_config_parts(rel_path)?;
    let clean_rel = clean_parts.join("/");
    let in_config = clean_parts[0] == "config" && clean_parts.len() >= 2;
    if clean_rel != "dmrun.json" && !in_config {
        bail!("config path '{clean_rel}' is outside allowed scope (dmrun.json or config/)");
    }
    if clean_parts.iter().any(|part| part.starts_with('.')) {
        bail!("hidden files are not available: '{clean_rel}'");
    }
    if allow_create && !is_writable_config(&clean_rel) {
        bail!("this file type cannot be written from Studio: '{clean_rel}'");
    }
    let (canon_rel, full_path) =
        resolve_config_entry(game_root, external_storage, &clean_parts, allow_create, false)?;
    if allow_create && !is_writable_config(&canon_rel) {
        bail!("this file type cannot be written from Studio: '{canon_rel}'");
    }
    Ok((canon_rel, full_path))
}

/// Fast metadata-only existence check for a sandboxed config file.
/// Never reads file bytes into RAM and rejects invalid paths, hidden files,
/// symlink escapes, directories, and leaf symlinks.
pub fn config_file_exists(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    rel_path: &str,
) -> anyhow::Result<bool> {
    let clean_parts = clean_config_parts(rel_path)?;
    let clean_rel = clean_parts.join("/");
    let in_config = clean_parts[0] == "config" && clean_parts.len() >= 2;
    if clean_rel != "dmrun.json" && !in_config {
        bail!("config path '{clean_rel}' is outside allowed scope (dmrun.json or config/)");
    }
    if clean_parts.iter().any(|part| part.starts_with('.')) {
        bail!("hidden files are not available: '{clean_rel}'");
    }
    match resolve_config_entry_raw(game_root, external_storage, &clean_parts, false)? {
        ResolvedEntry::Existing(_, _) => Ok(true),
        ResolvedEntry::Missing(_, _) => Ok(false),
    }
}

fn clean_config_parts(rel_path: &str) -> anyhow::Result<Vec<String>> {
    let normalized_input = rel_path.trim().replace('\\', "/");
    if normalized_input.is_empty() || normalized_input.contains('\0') {
        bail!("config path must not be empty or contain NUL");
    }
    if normalized_input.starts_with('/') {
        bail!("config path must be relative to game directory");
    }

    let mut clean_parts: Vec<String> = Vec::new();
    for comp in Path::new(&normalized_input).components() {
        match comp {
            Component::Normal(s) => {
                let part = s.to_str().context("non-UTF8 config path component")?;
                if part.is_empty() || part == "." || part == ".." {
                    bail!("invalid path component in '{rel_path}'");
                }
                clean_parts.push(part.to_string());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("path traversal rejected: '{rel_path}'");
            }
        }
    }
    if clean_parts.is_empty() {
        bail!("config path must not be empty");
    }
    Ok(clean_parts)
}

enum ResolvedEntry {
    Existing(String, PathBuf),
    Missing(String, PathBuf),
}

fn canonical_config_parts(
    allowed_root: &Path,
    ext_key: Option<&str>,
    target: &Path,
    clean_rel: &str,
) -> anyhow::Result<Vec<String>> {
    let stripped = target
        .strip_prefix(allowed_root)
        .map_err(|_| anyhow::anyhow!("path escapes game directory: '{clean_rel}'"))?;
    let mut parts = Vec::new();
    if let Some(key) = ext_key {
        for seg in key.split('/').filter(|s| !s.is_empty()) {
            parts.push(seg.to_string());
        }
    }
    for comp in stripped.components() {
        match comp {
            Component::Normal(s) => {
                let part = s.to_str().context("non-UTF8 config path component")?;
                parts.push(part.to_string());
            }
            Component::CurDir => {}
            _ => bail!("path escapes game directory: '{clean_rel}'"),
        }
    }
    Ok(parts)
}

fn validate_canonical_parts(parts: &[String], clean_rel: &str, folder: bool) -> anyhow::Result<String> {
    if parts.is_empty() {
        bail!("config path '{clean_rel}' is outside allowed scope (dmrun.json or config/)");
    }
    let canon_rel = parts.join("/");
    let in_config = if cfg!(windows) {
        parts[0].eq_ignore_ascii_case("config") && parts.len() >= 2
    } else {
        parts[0] == "config" && parts.len() >= 2
    };
    if folder {
        if !in_config {
            bail!("folder is outside config/: '{clean_rel}'");
        }
    } else if canon_rel != "dmrun.json" && !in_config {
        bail!("config path '{clean_rel}' is outside allowed scope (dmrun.json or config/)");
    }
    if parts.iter().any(|part| part.starts_with('.')) {
        bail!("hidden files are not available: '{clean_rel}'");
    }
    Ok(canon_rel)
}

fn resolve_config_entry(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    clean_parts: &[String],
    allow_create: bool,
    folder: bool,
) -> anyhow::Result<(String, PathBuf)> {
    let clean_rel = clean_parts.join("/");
    match resolve_config_entry_raw(game_root, external_storage, clean_parts, folder)? {
        ResolvedEntry::Existing(canon_rel, path) => Ok((canon_rel, path)),
        ResolvedEntry::Missing(canon_rel, path) if allow_create => Ok((canon_rel, path)),
        ResolvedEntry::Missing(_, _) => bail!("config file not found: '{clean_rel}'"),
    }
}

fn resolve_config_entry_raw(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    clean_parts: &[String],
    folder: bool,
) -> anyhow::Result<ResolvedEntry> {
    let clean_rel = clean_parts.join("/");
    let canonical_root = crate::strip_windows_verbatim_prefix(
        fs::canonicalize(game_root)
            .with_context(|| format!("game directory not accessible: {}", game_root.display()))?,
    );
    let matched_ext = find_external_config_entry(external_storage, &clean_rel);
    let ext_depth = matched_ext.map(|(k, _)| k.split('/').count());
    let mut allowed_root = canonical_root.clone();
    let mut active_ext_key: Option<&str> = None;

    // Check every existing prefix component so no unauthorized symlink can escape
    // canonical_root or the declared external config target, and refuse leaf symlinks.
    let mut probe = canonical_root.clone();
    for (idx, part) in clean_parts.iter().enumerate() {
        probe.push(part);
        let is_leaf = idx + 1 == clean_parts.len();
        if ext_depth == Some(idx + 1) {
            let (ext_key, ext_target) = matched_ext.unwrap();
            if fs::symlink_metadata(&probe).is_err() {
                bail!("config file not found: '{clean_rel}' (external config '{ext_key}' not linked)");
            }
            allowed_root = resolve_authorized_external_dir(&canonical_root, ext_key, ext_target)?;
            active_ext_key = Some(ext_key);
            continue;
        }
        if let Ok(meta) = fs::symlink_metadata(&probe) {
            if super::git::is_any_link(&meta) {
                if is_leaf {
                    bail!("'{clean_rel}' is a link and cannot be accessed from Studio");
                }
                let target = crate::strip_windows_verbatim_prefix(
                    fs::canonicalize(&probe)
                        .with_context(|| format!("unresolvable symlink '{}'", clean_rel))?,
                );
                if !target.starts_with(&allowed_root) {
                    bail!("symlink traversal outside game directory rejected: '{clean_rel}'");
                }
            }
        }
    }

    let candidate = canonical_root.join(&clean_rel);
    match fs::symlink_metadata(&candidate) {
        Ok(meta) => {
            if !folder && super::git::is_any_link(&meta) {
                bail!("'{clean_rel}' is a link and cannot be accessed from Studio");
            }
            let canonical_target = crate::strip_windows_verbatim_prefix(
                fs::canonicalize(&candidate)
                    .with_context(|| format!("resolve config file '{clean_rel}'"))?,
            );
            if !canonical_target.starts_with(&allowed_root) {
                bail!("path escapes game directory: '{clean_rel}'");
            }
            let canon_parts =
                canonical_config_parts(&allowed_root, active_ext_key, &canonical_target, &clean_rel)?;
            let canon_rel = validate_canonical_parts(&canon_parts, &clean_rel, folder)?;
            if folder {
                anyhow::ensure!(canonical_target.is_dir(), "config path is not a folder: '{clean_rel}'");
            } else if !canonical_target.is_file() {
                bail!("config path is not a regular file: '{clean_rel}'");
            }
            Ok(ResolvedEntry::Existing(canon_rel, canonical_target))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // Verify nearest existing ancestor stays inside allowed_root and return canonicalized target path.
            let mut suffix = Vec::new();
            let mut cursor = candidate.as_path();
            while fs::symlink_metadata(cursor).is_err() {
                let name = cursor
                    .file_name()
                    .with_context(|| format!("invalid config path '{clean_rel}'"))?;
                suffix.push(name.to_os_string());
                cursor = cursor
                    .parent()
                    .with_context(|| format!("missing parent for '{clean_rel}'"))?;
            }
            let canon = crate::strip_windows_verbatim_prefix(fs::canonicalize(cursor)?);
            if !canon.starts_with(&allowed_root) {
                bail!("path parent escapes game directory: '{clean_rel}'");
            }
            let mut dest = canon;
            for part in suffix.into_iter().rev() {
                dest.push(part);
            }
            let canon_parts =
                canonical_config_parts(&allowed_root, active_ext_key, &dest, &clean_rel)?;
            let canon_rel = validate_canonical_parts(&canon_parts, &clean_rel, folder)?;
            Ok(ResolvedEntry::Missing(canon_rel, dest))
        }
        Err(err) => Err(err).with_context(|| format!("inspect config path '{clean_rel}'")),
    }
}

/// Discover config files inside `game_root` (always includes well-known SS13/DMRun files).
pub fn discover_config_files(game_root: &Path) -> anyhow::Result<Vec<ConfigFileSummary>> {
    discover_config_files_with_external(game_root, &BTreeMap::new())
}

/// Discover editable config files inside `game_root` and any declared external `config` targets.
pub fn discover_config_files_with_external(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
) -> anyhow::Result<Vec<ConfigFileSummary>> {
    Ok(config_tree(game_root, external_storage)?.files)
}

pub fn config_tree(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
) -> anyhow::Result<ConfigTree> {
    let mut found: BTreeMap<String, ConfigFileSummary> = BTreeMap::new();
    let mut folders = Vec::new();

    if !game_root.exists() {
        return Ok(ConfigTree::default());
    }
    let canonical_root = crate::strip_windows_verbatim_prefix(
        fs::canonicalize(game_root)
            .with_context(|| format!("canonicalize game dir {}", game_root.display()))?,
    );

    for &rel in WELL_KNOWN_CONFIGS {
        let (exists, size_bytes, modified_ms) =
            match resolve_sandboxed_config_path_with_external(game_root, external_storage, rel, false) {
                Ok((_, canon)) => file_stats(&canon),
                Err(_) => (false, 0, 0),
            };
        found.insert(
            rel.to_string(),
            ConfigFileSummary {
                path: rel.to_string(),
                format: detect_format(rel).to_string(),
                exists,
                size_bytes,
                modified_ms,
                writable: true,
            },
        );
    }

    let config_dir = canonical_root.join("config");
    let undeclared_link = find_external_config_entry(external_storage, "config")
        .is_none()
        .then(|| fs::canonicalize(&config_dir).ok())
        .flatten()
        .map(crate::strip_windows_verbatim_prefix)
        .filter(|target| target.is_dir() && !target.starts_with(&canonical_root))
        .map(|target| target.to_string_lossy().into_owned());
    let config_allowed_root = if let Some((ext_key, ext_target)) =
        find_external_config_entry(external_storage, "config")
    {
        resolve_authorized_external_dir(&canonical_root, ext_key, ext_target).ok()
    } else {
        fs::canonicalize(&config_dir)
            .ok()
            .map(crate::strip_windows_verbatim_prefix)
            .filter(|c| c.starts_with(&canonical_root) && c.is_dir())
            .map(|_| canonical_root.clone())
    };
    if let Some(allowed_root) = config_allowed_root {
        if let Ok(canon_cfg) = fs::canonicalize(&config_dir).map(crate::strip_windows_verbatim_prefix) {
            if canon_cfg.is_dir() && canon_cfg.starts_with(&allowed_root) {
                walk_config_dir(
                    game_root,
                    &canonical_root,
                    external_storage,
                    &allowed_root,
                    &canon_cfg,
                    "config",
                    0,
                    &mut found,
                    &mut folders,
                );
            }
        }
    }

    folders.sort();
    Ok(ConfigTree { files: found.into_values().collect(), folders, undeclared_link })
}

#[allow(clippy::too_many_arguments)]
fn walk_config_dir(
    game_root: &Path,
    canonical_root: &Path,
    external_storage: &BTreeMap<String, String>,
    allowed_root: &Path,
    dir: &Path,
    rel_prefix: &str,
    depth: usize,
    out: &mut BTreeMap<String, ConfigFileSummary>,
    folders: &mut Vec<String>,
) {
    if depth > MAX_TREE_DEPTH {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if out.len() + folders.len() >= MAX_TREE_ITEMS {
            return;
        }
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') {
            continue;
        }
        let rel = format!("{rel_prefix}/{name_str}");
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let is_link = super::git::is_any_link(&meta);
        let Ok(canon) = fs::canonicalize(&path).map(crate::strip_windows_verbatim_prefix) else {
            continue;
        };
        if canon.is_dir() {
            let mut is_declared_ext = false;
            let next_allowed = if let Some((ext_key, ext_target)) =
                find_external_config_entry(external_storage, &rel)
            {
                if ext_key == rel || (cfg!(windows) && ext_key.eq_ignore_ascii_case(&rel)) {
                    is_declared_ext = true;
                    match resolve_authorized_external_dir(canonical_root, ext_key, ext_target) {
                        Ok(root) => root,
                        Err(_) => continue,
                    }
                } else {
                    allowed_root.to_path_buf()
                }
            } else {
                allowed_root.to_path_buf()
            };
            if is_link && !is_declared_ext {
                continue;
            }
            if !canon.starts_with(&next_allowed) {
                continue;
            }
            folders.push(rel.clone());
            walk_config_dir(
                game_root,
                canonical_root,
                external_storage,
                &next_allowed,
                &canon,
                &rel,
                depth + 1,
                out,
                folders,
            );
        } else if canon.is_file() {
            if let Ok((clean_rel, verified)) =
                resolve_sandboxed_config_path_with_external(game_root, external_storage, &rel, false)
            {
                let (exists, size_bytes, modified_ms) = file_stats(&verified);
                out.insert(
                    clean_rel.clone(),
                    ConfigFileSummary {
                        format: detect_format(&clean_rel).to_string(),
                        writable: is_writable_config(&clean_rel),
                        path: clean_rel,
                        exists,
                        size_bytes,
                        modified_ms,
                    },
                );
            }
        }
    }
}

fn file_stats(path: &Path) -> (bool, u64, u64) {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            (true, meta.len(), mtime)
        }
        _ => (false, 0, 0),
    }
}

fn detect_format(rel_path: &str) -> &'static str {
    match extension(rel_path).as_str() {
        "json" => "json",
        "toml" => "toml",
        "txt" => "ss13_txt",
        ext if BINARY_EXTENSIONS.contains(&ext) => "binary",
        _ => "text",
    }
}

/// Parse SS13 `config.txt` / `game_options.txt` content into structured [`ConfigEntry`] rows.
pub fn parse_ss13_config(raw: &str) -> Vec<ConfigEntry> {
    let mut entries = Vec::new();
    for (idx, line_raw) in raw.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line_raw.trim();
        if trimmed.is_empty() {
            entries.push(ConfigEntry {
                line: line_no,
                key: String::new(),
                value: String::new(),
                comment: String::new(),
                kind: "blank".to_string(),
            });
            continue;
        }
        if let Some(comment_body) = trimmed.strip_prefix('#') {
            entries.push(ConfigEntry {
                line: line_no,
                key: String::new(),
                value: String::new(),
                comment: comment_body.trim().to_string(),
                kind: "comment".to_string(),
            });
            continue;
        }
        // Split first whitespace token as KEY, remainder as VALUE.
        let (key, value) = match trimmed.find(char::is_whitespace) {
            Some(pos) => (
                trimmed[..pos].to_string(),
                trimmed[pos..].trim().to_string(),
            ),
            None => (trimmed.to_string(), String::new()),
        };
        let kind = classify_value(&value);
        entries.push(ConfigEntry {
            line: line_no,
            key,
            value,
            comment: String::new(),
            kind: kind.to_string(),
        });
    }
    entries
}

/// Parse top-level JSON object keys (e.g. `dmrun.json`) into structured [`ConfigEntry`] rows.
pub fn parse_json_entries(raw: &str) -> Vec<ConfigEntry> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    map.into_iter()
        .enumerate()
        .map(|(i, (k, v))| {
            let (kind, val_str) = match &v {
                serde_json::Value::Bool(b) => ("bool", b.to_string()),
                serde_json::Value::Number(n) => ("number", n.to_string()),
                serde_json::Value::String(s) => ("string", s.clone()),
                _ => ("string", v.to_string()),
            };
            ConfigEntry {
                line: i + 1,
                key: k,
                value: val_str,
                comment: String::new(),
                kind: kind.to_string(),
            }
        })
        .collect()
}

fn classify_value(val: &str) -> &'static str {
    if val.is_empty() {
        // Bare SS13 config keys (e.g. `ALLOW_WEBCLIENT`, `FORBID_SINGULO_POSSESSION`) are booleans.
        return "bool";
    }
    let lower = val.to_ascii_lowercase();
    if matches!(lower.as_str(), "true" | "false" | "yes" | "no" | "on" | "off") {
        return "bool";
    }
    if val.parse::<i64>().is_ok()
        || val
            .parse::<f64>()
            .is_ok_and(|f| f.is_finite())
    {
        return "number";
    }
    "string"
}

/// Serialize structured [`ConfigEntry`] rows back into SS13 `KEY value` text.
pub fn render_ss13_config(entries: &[ConfigEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        match entry.kind.as_str() {
            "blank" => {}
            "comment" => {
                if entry.comment.is_empty() {
                    out.push('#');
                } else {
                    out.push_str("# ");
                    out.push_str(&entry.comment);
                }
            }
            _ => {
                let key = entry.key.trim();
                let val = entry.value.trim();
                if key.is_empty() {
                    if !entry.comment.is_empty() {
                        out.push_str("# ");
                        out.push_str(&entry.comment);
                    }
                } else if val.is_empty() {
                    out.push_str(key);
                } else {
                    out.push_str(key);
                    out.push(' ');
                    out.push_str(val);
                }
            }
        }
        out.push('\n');
    }
    out
}

/// Read and parse a sandboxed config file.
pub fn read_config_file(game_root: &Path, rel_path: &str) -> anyhow::Result<ConfigFilePayload> {
    read_config_file_with_external(game_root, &BTreeMap::new(), rel_path)
}

fn read_file_capped(path: &Path, max_bytes: u64, label: &str) -> anyhow::Result<Vec<u8>> {
    let file = fs::File::open(path).with_context(|| format!("read config file '{label}'"))?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .with_context(|| format!("read config file '{label}'"))?;
    anyhow::ensure!(
        buf.len() as u64 <= max_bytes,
        "'{label}' exceeds the {max_bytes}-byte size limit"
    );
    Ok(buf)
}

/// Read and parse a sandboxed config file, allowing declared external `config` storage targets.
pub fn read_config_file_with_external(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    rel_path: &str,
) -> anyhow::Result<ConfigFilePayload> {
    let (clean_rel, full_path) =
        resolve_sandboxed_config_path_with_external(game_root, external_storage, rel_path, false)?;
    let (_, size_bytes, modified_ms) = file_stats(&full_path);
    let mut format = detect_format(&clean_rel);
    let mut raw = String::new();
    if format != "binary" {
        let bytes = if size_bytes > MAX_TEXT_BYTES {
            None
        } else {
            read_file_capped(&full_path, MAX_TEXT_BYTES, &clean_rel).ok()
        };
        match bytes.map(String::from_utf8) {
            Some(Ok(text)) => raw = text,
            _ => format = "binary",
        }
    }
    let entries = config_entries(format, &raw);
    Ok(ConfigFilePayload {
        path: clean_rel,
        format: format.to_string(),
        raw,
        entries,
        size_bytes,
        modified_ms,
    })
}

fn config_entries(format: &str, raw: &str) -> Vec<ConfigEntry> {
    match format {
        "json" => parse_json_entries(raw),
        "binary" | "text" => Vec::new(),
        _ => parse_ss13_config(raw),
    }
}

/// Read a config file exactly as it is on disk.
pub fn download_config_file(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    rel_path: &str,
) -> anyhow::Result<(String, Vec<u8>)> {
    let (clean_rel, full_path) =
        resolve_sandboxed_config_path_with_external(game_root, external_storage, rel_path, false)?;
    let (_, size_bytes, _) = file_stats(&full_path);
    anyhow::ensure!(size_bytes <= MAX_DOWNLOAD_BYTES, "'{clean_rel}' is too large to download");
    let file = fs::File::open(&full_path).with_context(|| format!("read config file '{clean_rel}'"))?;
    let mut bytes = Vec::new();
    file.take(MAX_DOWNLOAD_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .with_context(|| format!("read config file '{clean_rel}'"))?;
    anyhow::ensure!(
        bytes.len() as u64 <= MAX_DOWNLOAD_BYTES,
        "'{clean_rel}' is too large to download"
    );
    Ok((clean_rel, bytes))
}

/// Atomically save a config file with a timestamped backup under `<data_dir>/backups/<instance_id>/`
/// and return a unified diff summary against the previous contents.
pub fn save_config_file(
    game_root: &Path,
    data_dir: &Path,
    instance_id: &str,
    rel_path: &str,
    raw_override: Option<&str>,
    entries_override: Option<&[ConfigEntry]>,
) -> anyhow::Result<ConfigSaveResult> {
    save_config_file_with_external(
        game_root,
        &BTreeMap::new(),
        data_dir,
        instance_id,
        rel_path,
        raw_override,
        entries_override,
    )
}

/// Atomically save a config file, allowing declared external `config` storage targets.
pub fn save_config_file_with_external(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    data_dir: &Path,
    instance_id: &str,
    rel_path: &str,
    raw_override: Option<&str>,
    entries_override: Option<&[ConfigEntry]>,
) -> anyhow::Result<ConfigSaveResult> {
    let (clean_rel, full_path) =
        resolve_sandboxed_config_path_with_external(game_root, external_storage, rel_path, true)?;
    let format = detect_format(&clean_rel);
    anyhow::ensure!(format != "binary", "'{clean_rel}' is not a text file, upload it instead");
    // A file the editor refused to open as text must not be replaced by an empty one.
    anyhow::ensure!(
        !full_path.exists()
            || read_config_file_with_external(game_root, external_storage, &clean_rel)?.format != "binary",
        "'{clean_rel}' is not a text file, upload it instead"
    );

    let new_raw = match (raw_override, entries_override) {
        (Some(raw), _) => raw.to_string(),
        (None, Some(entries)) => {
            if format == "json" {
                let mut map = serde_json::Map::new();
                for e in entries {
                    if e.key.trim().is_empty() {
                        continue;
                    }
                    let val = match e.kind.as_str() {
                        "bool" => serde_json::Value::Bool(matches!(
                            e.value.trim().to_ascii_lowercase().as_str(),
                            "true" | "1" | "yes" | "on" | ""
                        )),
                        "number" => e
                            .value
                            .trim()
                            .parse::<i64>()
                            .map(serde_json::Value::from)
                            .or_else(|_| {
                                e.value
                                    .trim()
                                    .parse::<f64>()
                                    .ok()
                                    .and_then(serde_json::Number::from_f64)
                                    .map(serde_json::Value::Number)
                                    .ok_or(())
                            })
                            .unwrap_or_else(|_| serde_json::Value::String(e.value.clone())),
                        _ => serde_json::from_str::<serde_json::Value>(&e.value)
                            .unwrap_or_else(|_| serde_json::Value::String(e.value.clone())),
                    };
                    map.insert(e.key.trim().to_string(), val);
                }
                serde_json::to_string_pretty(&serde_json::Value::Object(map))? + "\n"
            } else {
                render_ss13_config(entries)
            }
        }
        (None, None) => bail!("save_config_file requires either 'raw' or 'entries'"),
    };

    write_config_bytes(&clean_rel, &full_path, data_dir, instance_id, new_raw.into_bytes())
}

/// Atomically store an uploaded file, keeping a backup of the one it replaces.
pub fn upload_config_file(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    data_dir: &Path,
    instance_id: &str,
    rel_path: &str,
    bytes: Vec<u8>,
) -> anyhow::Result<ConfigSaveResult> {
    let (clean_rel, full_path) =
        resolve_sandboxed_config_path_with_external(game_root, external_storage, rel_path, true)?;
    write_config_bytes(&clean_rel, &full_path, data_dir, instance_id, bytes)
}

fn write_config_bytes(
    clean_rel: &str,
    full_path: &Path,
    data_dir: &Path,
    instance_id: &str,
    bytes: Vec<u8>,
) -> anyhow::Result<ConfigSaveResult> {
    let format = detect_format(clean_rel);
    if format == "json" {
        serde_json::from_slice::<serde_json::Value>(&bytes)
            .with_context(|| format!("invalid JSON for '{clean_rel}'"))?;
    }
    let is_text = format != "binary" && bytes.len() as u64 <= MAX_TEXT_BYTES;
    let existing_meta = fs::symlink_metadata(full_path).ok();
    let (backup_path, old_raw) = if let Some(meta) = existing_meta {
        anyhow::ensure!(
            !super::git::is_any_link(&meta),
            "'{clean_rel}' is a link and cannot be accessed from Studio"
        );
        let old_raw = if is_text && meta.len() <= MAX_TEXT_BYTES {
            read_file_capped(full_path, MAX_TEXT_BYTES, clean_rel)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
        } else {
            None
        };
        let backup = write_backup_from_file(clean_rel, full_path, data_dir, instance_id)?;
        (Some(backup), Some(old_raw))
    } else {
        (None, None)
    };

    dmrun_core::persistence::replace(full_path, &bytes)
        .with_context(|| format!("write config file '{clean_rel}'"))?;

    let raw = is_text.then(|| String::from_utf8(bytes).ok()).flatten();
    let (diff, added_lines, removed_lines) = match (&old_raw, &raw) {
        (Some(Some(old)), Some(new)) => unified_diff_summary(
            &format!("a/{clean_rel}"),
            &format!("b/{clean_rel}"),
            old,
            new,
        ),
        (None, Some(new)) => unified_diff_summary(
            &format!("a/{clean_rel}"),
            &format!("b/{clean_rel}"),
            "",
            new,
        ),
        _ => (String::new(), 0, 0),
    };
    let raw = raw.unwrap_or_default();
    Ok(ConfigSaveResult {
        ok: true,
        path: clean_rel.to_string(),
        format: format.to_string(),
        backup_path,
        diff,
        added_lines,
        removed_lines,
        entries: config_entries(format, &raw),
        raw,
    })
}

fn write_backup_from_file(
    clean_rel: &str,
    source_path: &Path,
    data_dir: &Path,
    instance_id: &str,
) -> anyhow::Result<String> {
    let meta = fs::metadata(source_path)
        .with_context(|| format!("inspect config file '{clean_rel}'"))?;
    anyhow::ensure!(
        meta.len() <= MAX_BACKUP_BYTES,
        "'{clean_rel}' is too large to back up ({} bytes exceeds {MAX_BACKUP_BYTES}-byte limit)",
        meta.len()
    );
    let backup_dir = data_dir.join("backups").join(instance_id);
    fs::create_dir_all(&backup_dir)
        .with_context(|| format!("create backup dir {}", backup_dir.display()))?;
    let src = fs::File::open(source_path)
        .with_context(|| format!("read config file '{clean_rel}'"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(&backup_dir)
        .with_context(|| format!("create temp backup in {}", backup_dir.display()))?;
    let copied = std::io::copy(&mut src.take(MAX_BACKUP_BYTES.saturating_add(1)), &mut tmp)
        .with_context(|| format!("copy backup for '{clean_rel}'"))?;
    anyhow::ensure!(
        copied <= MAX_BACKUP_BYTES,
        "'{clean_rel}' is too large to back up (exceeds {MAX_BACKUP_BYTES}-byte limit)"
    );
    tmp.as_file()
        .sync_all()
        .with_context(|| format!("sync backup for '{clean_rel}'"))?;

    let stem = backup_stem(clean_rel);
    let ts = Utc::now().format("%Y%m%d-%H%M%S-%3f");
    let mut persisted = None;
    for attempt in 0u64..10_000 {
        let name = if attempt == 0 {
            format!("{stem}.{ts}.bak")
        } else {
            format!("{stem}.{ts}-{attempt:06}.bak")
        };
        let dest = backup_dir.join(name);
        match tmp.persist_noclobber(&dest) {
            Ok(_) => {
                persisted = Some(dest);
                break;
            }
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                tmp = err.file;
                continue;
            }
            Err(err) => {
                return Err(err.error)
                    .with_context(|| format!("write backup {}", dest.display()));
            }
        }
    }
    let dest = persisted.context("failed to allocate unique backup filename")?;
    #[cfg(unix)]
    if let Ok(dir_file) = fs::File::open(&backup_dir) {
        let _ = dir_file.sync_all();
    }
    prune_backups(&backup_dir, MAX_BACKUPS_PER_INSTANCE, &dest);
    Ok(dest.to_string_lossy().into_owned())
}

fn backup_sort_key(name: &str) -> &str {
    name.strip_suffix(".bak")
        .and_then(|stem| stem.rsplit_once('.'))
        .map_or(name, |(_, ts)| ts)
}

fn prune_backups(backup_dir: &Path, max_keep: usize, keep_path: &Path) {
    let Ok(rd) = fs::read_dir(backup_dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime, String)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".bak") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        files.push((path, mtime, name));
    }
    if files.len() <= max_keep {
        return;
    }
    files.sort_by(|a, b| {
        (b.0 == keep_path)
            .cmp(&(a.0 == keep_path))
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| backup_sort_key(&b.2).cmp(backup_sort_key(&a.2)))
            .then_with(|| b.2.cmp(&a.2))
    });
    for (path, _, _) in files.into_iter().skip(max_keep) {
        let _ = fs::remove_file(&path);
    }
}

/// `/` becomes `__`, so a path with its own `_` next to a separator is escaped first.
fn backup_stem(clean_rel: &str) -> String {
    let ambiguous = ["__", "_/", "/_", "%"].iter().any(|part| clean_rel.contains(part));
    let escaped = if ambiguous {
        clean_rel.replace('%', "%25").replace('_', "%5F")
    } else {
        clean_rel.to_string()
    };
    escaped.replace('/', "__")
}

/// Delete one file under `config/`. Its last contents stay in the backups.
pub fn delete_config_file(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    data_dir: &Path,
    instance_id: &str,
    rel_path: &str,
) -> anyhow::Result<String> {
    let (clean_rel, full_path) =
        resolve_sandboxed_config_path_with_external(game_root, external_storage, rel_path, false)?;
    anyhow::ensure!(clean_rel != "dmrun.json", "dmrun.json cannot be deleted from Studio");
    // Such a backup could not be restored
    anyhow::ensure!(is_writable_config(&clean_rel), "this file type cannot be deleted from Studio: '{clean_rel}'");
    ensure_not_link(game_root, &clean_rel)?;
    let backup = write_backup_from_file(&clean_rel, &full_path, data_dir, instance_id)?;
    fs::remove_file(&full_path).with_context(|| format!("delete config file '{clean_rel}'"))?;
    Ok(backup)
}

pub fn create_config_folder(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    rel_path: &str,
) -> anyhow::Result<String> {
    let (clean_rel, full_path) = resolve_config_folder(game_root, external_storage, rel_path, true)?;
    fs::create_dir_all(&full_path).with_context(|| format!("create folder '{clean_rel}'"))?;
    Ok(clean_rel)
}

/// Delete an empty folder under `config/`.
pub fn delete_config_folder(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    rel_path: &str,
) -> anyhow::Result<String> {
    let (clean_rel, full_path) = resolve_config_folder(game_root, external_storage, rel_path, false)?;
    ensure_not_link(game_root, &clean_rel)?;
    let empty = fs::read_dir(&full_path)
        .with_context(|| format!("read folder '{clean_rel}'"))?
        .next()
        .is_none();
    anyhow::ensure!(empty, "folder is not empty: '{clean_rel}'");
    fs::remove_dir(&full_path).with_context(|| format!("delete folder '{clean_rel}'"))?;
    Ok(clean_rel)
}

fn resolve_config_folder(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    rel_path: &str,
    allow_create: bool,
) -> anyhow::Result<(String, PathBuf)> {
    let parts = clean_config_parts(rel_path)?;
    anyhow::ensure!(
        parts[0] == "config" && parts.len() >= 2 && parts.len() <= MAX_TREE_DEPTH + 1,
        "folder is outside config/: '{rel_path}'"
    );
    anyhow::ensure!(
        parts.iter().all(|part| !part.starts_with('.')),
        "hidden folders are not available: '{rel_path}'"
    );
    resolve_config_entry(game_root, external_storage, &parts, allow_create, true)
}

fn ensure_not_link(game_root: &Path, clean_rel: &str) -> anyhow::Result<()> {
    let meta = fs::symlink_metadata(game_root.join(clean_rel))
        .with_context(|| format!("config path not found: '{clean_rel}'"))?;
    anyhow::ensure!(!super::git::is_any_link(&meta), "'{clean_rel}' is a link, it cannot be deleted from Studio");
    Ok(())
}

/// Infer the relative config path (e.g. `config/config.txt`) from a backup filename.
pub fn infer_backup_target_path(backup_name: &str) -> Option<String> {
    let stem = backup_name.strip_suffix(".bak")?;
    let (safe_name, _ts) = stem.rsplit_once('.')?;
    if safe_name.is_empty() {
        return None;
    }
    Some(safe_name.replace("__", "/").replace("%5F", "_").replace("%25", "%"))
}

fn resolve_backup_file(data_dir: &Path, instance_id: &str, backup_name: &str) -> anyhow::Result<PathBuf> {
    let name = backup_name.trim();
    if name.is_empty()
        || !name.ends_with(".bak")
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains('\0')
    {
        bail!("invalid backup filename '{backup_name}'");
    }
    let dir = data_dir.join("backups").join(instance_id);
    let canon_dir = fs::canonicalize(&dir)
        .with_context(|| format!("backup directory not found for '{instance_id}'"))?;
    let full = fs::canonicalize(canon_dir.join(name))
        .with_context(|| format!("backup '{name}' not found"))?;
    if !full.starts_with(&canon_dir) || !full.is_file() {
        bail!("backup '{name}' is outside instance backup directory");
    }
    Ok(full)
}

/// Read a backup file's raw contents and inferred target path for preview.
pub fn read_backup(
    data_dir: &Path,
    instance_id: &str,
    backup_name: &str,
) -> anyhow::Result<(String, String)> {
    let full = resolve_backup_file(data_dir, instance_id, backup_name)?;
    let target = infer_backup_target_path(backup_name)
        .with_context(|| format!("cannot infer config path for backup '{backup_name}'"))?;
    let bytes = read_file_capped(&full, MAX_TEXT_BYTES, backup_name)
        .with_context(|| format!("read backup {}", full.display()))?;
    let raw = String::from_utf8(bytes)
        .with_context(|| format!("backup '{backup_name}' is not UTF-8 text"))?;
    Ok((target, raw))
}

/// Atomically restore a previously created config backup into `game_root` (creating a fresh
/// pre-restore backup first so the restore itself is always reversible).
pub fn restore_backup(
    game_root: &Path,
    data_dir: &Path,
    instance_id: &str,
    backup_name: &str,
    target_override: Option<&str>,
) -> anyhow::Result<ConfigSaveResult> {
    restore_backup_with_external(
        game_root,
        &BTreeMap::new(),
        data_dir,
        instance_id,
        backup_name,
        target_override,
    )
}

/// Atomically restore a config backup, allowing declared external `config` storage targets.
pub fn restore_backup_with_external(
    game_root: &Path,
    external_storage: &BTreeMap<String, String>,
    data_dir: &Path,
    instance_id: &str,
    backup_name: &str,
    target_override: Option<&str>,
) -> anyhow::Result<ConfigSaveResult> {
    let full = resolve_backup_file(data_dir, instance_id, backup_name)?;
    let inferred = infer_backup_target_path(backup_name)
        .with_context(|| format!("cannot infer config path for backup '{backup_name}'"))?;
    let bytes = read_file_capped(&full, MAX_BACKUP_BYTES, backup_name)
        .with_context(|| format!("read backup {}", full.display()))?;
    let target = target_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&inferred);
    upload_config_file(game_root, external_storage, data_dir, instance_id, target, bytes)
}

/// List backups created for `instance_id`, newest first.
pub fn list_backups(data_dir: &Path, instance_id: &str) -> Vec<BackupSummary> {
    let dir = data_dir.join("backups").join(instance_id);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let (_, size_bytes, modified_ms) = file_stats(&path);
        let target_path = infer_backup_target_path(&name);
        items.push(BackupSummary {
            name,
            target_path,
            size_bytes,
            modified_ms,
        });
    }
    items.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| backup_sort_key(&b.name).cmp(backup_sort_key(&a.name)))
            .then_with(|| b.name.cmp(&a.name))
    });
    items
}

/// Pure-Rust line-by-line unified diff summary returning `(diff_text, added, removed)`.
pub fn unified_diff_summary(
    label_a: &str,
    label_b: &str,
    old_text: &str,
    new_text: &str,
) -> (String, usize, usize) {
    if old_text == new_text {
        return (String::new(), 0, 0);
    }
    let a: Vec<&str> = old_text.lines().collect();
    let b: Vec<&str> = new_text.lines().collect();

    // Use LCS for reasonably sized config files; fall back to positional diff for huge files.
    let ops: Vec<(char, &str)> = if a.len().saturating_mul(b.len()) <= 1_000_000 {
        lcs_diff(&a, &b)
    } else {
        let max = a.len().max(b.len());
        let mut v = Vec::new();
        for i in 0..max {
            match (a.get(i), b.get(i)) {
                (Some(&la), Some(&lb)) if la == lb => v.push((' ', la)),
                (Some(&la), Some(&lb)) => {
                    v.push(('-', la));
                    v.push(('+', lb));
                }
                (Some(&la), None) => v.push(('-', la)),
                (None, Some(&lb)) => v.push(('+', lb)),
                (None, None) => {}
            }
        }
        v
    };

    let mut out = format!("--- {label_a}\n+++ {label_b}\n");
    let mut added = 0usize;
    let mut removed = 0usize;
    for (tag, line) in &ops {
        match *tag {
            '+' => {
                added += 1;
                out.push('+');
                out.push_str(line);
                out.push('\n');
            }
            '-' => {
                removed += 1;
                out.push('-');
                out.push_str(line);
                out.push('\n');
            }
            _ => {}
        }
    }
    (out, added, removed)
}

fn lcs_diff<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<(char, &'a str)> {
    let n = a.len();
    let m = b.len();
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut out = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((' ', a[i]));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push(('-', a[i]));
            i += 1;
        } else {
            out.push(('+', b[j]));
            j += 1;
        }
    }
    while i < n {
        out.push(('-', a[i]));
        i += 1;
    }
    while j < m {
        out.push(('+', b[j]));
        j += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ss13_config_entries_and_round_trips() {
        let sample = "# Main Server Config\n\nSERVERNAME Orbit Station\nTICKLAG 0.5\nALLOW_WEBCLIENT\nENABLE_NIGHTSHIFTS true\nMAX_POP 120\n";
        let entries = parse_ss13_config(sample);
        assert_eq!(entries.len(), 7);
        assert_eq!(entries[0].kind, "comment");
        assert_eq!(entries[0].comment, "Main Server Config");
        assert_eq!(entries[1].kind, "blank");
        assert_eq!(entries[2].key, "SERVERNAME");
        assert_eq!(entries[2].value, "Orbit Station");
        assert_eq!(entries[2].kind, "string");
        assert_eq!(entries[3].key, "TICKLAG");
        assert_eq!(entries[3].kind, "number");
        assert_eq!(entries[4].key, "ALLOW_WEBCLIENT");
        assert_eq!(entries[4].kind, "bool");
        assert_eq!(entries[5].key, "ENABLE_NIGHTSHIFTS");
        assert_eq!(entries[5].kind, "bool");
        assert_eq!(entries[6].key, "MAX_POP");
        assert_eq!(entries[6].kind, "number");

        let rendered = render_ss13_config(&entries);
        assert_eq!(rendered, sample);
    }

    #[test]
    fn sandbox_rejects_traversal_and_escape_symlinks() {
        let game = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir_all(game.path().join("config")).unwrap();
        fs::write(game.path().join("config/config.txt"), "SERVERNAME Test\n").unwrap();
        fs::write(outside.path().join("secret.txt"), "top-secret\n").unwrap();

        assert!(resolve_sandboxed_config_path(game.path(), "../../etc/passwd", false).is_err());
        assert!(resolve_sandboxed_config_path(game.path(), "config/../../etc/passwd", false).is_err());
        assert!(resolve_sandboxed_config_path(game.path(), "/etc/passwd", false).is_err());
        assert!(resolve_sandboxed_config_path(game.path(), "tgstation.dme", false).is_err());
        assert!(resolve_sandboxed_config_path(game.path(), "config/evil.sh", true).is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                outside.path().join("secret.txt"),
                game.path().join("config/escape.txt"),
            )
            .unwrap();
            assert!(
                resolve_sandboxed_config_path(game.path(), "config/escape.txt", false).is_err(),
                "symlink escaping game dir must be blocked"
            );
        }

        // Valid config path succeeds.
        let (rel, _) = resolve_sandboxed_config_path(game.path(), "config/config.txt", false).unwrap();
        assert_eq!(rel, "config/config.txt");
    }

    #[test]
    fn atomic_save_creates_backup_and_computes_diff() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        fs::create_dir_all(game.path().join("config")).unwrap();
        fs::write(
            game.path().join("config/config.txt"),
            "# Header\nSERVERNAME Old Name\nMAX_POP 50\n",
        )
        .unwrap();

        let saved = save_config_file(
            game.path(),
            data.path(),
            "inst1",
            "config/config.txt",
            Some("# Header\nSERVERNAME New Station\nMAX_POP 100\n"),
            None,
        )
        .unwrap();

        assert!(saved.ok);
        assert!(saved.backup_path.is_some());
        let backup = PathBuf::from(saved.backup_path.as_ref().unwrap());
        assert!(backup.is_file());
        assert_eq!(
            fs::read_to_string(&backup).unwrap(),
            "# Header\nSERVERNAME Old Name\nMAX_POP 50\n"
        );
        assert_eq!(saved.added_lines, 2);
        assert_eq!(saved.removed_lines, 2);
        assert!(saved.diff.contains("-SERVERNAME Old Name"));
        assert!(saved.diff.contains("+SERVERNAME New Station"));

        let backups = list_backups(data.path(), "inst1");
        assert_eq!(backups.len(), 1);
    }

    #[test]
    fn tree_lists_every_file_and_binary_files_survive_delete_and_restore() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let none = BTreeMap::new();
        let (root, store) = (game.path(), data.path());
        let track = "config/title_music/sounds/my__song_.ogg";
        create_config_folder(root, &none, "config/title_music/sounds").unwrap();
        create_config_folder(root, &none, "config/empty").unwrap();
        fs::write(root.join("config/config.txt.bak-old"), "SERVERNAME Old\n").unwrap();
        fs::write(root.join("config/.hidden"), "x").unwrap();
        upload_config_file(root, &none, store, "i", track, vec![0xff, 0, 1]).unwrap();

        let tree = config_tree(root, &none).unwrap();
        assert_eq!(tree.folders, ["config/empty", "config/title_music", "config/title_music/sounds"]);
        assert!(tree.undeclared_link.is_none());
        let found = |path: &str| tree.files.iter().find(|f| f.path == path);
        assert_eq!(found(track).unwrap().format, "binary");
        assert!(!found("config/config.txt.bak-old").unwrap().writable);
        assert!(found("config/.hidden").is_none());
        assert!(download_config_file(root, &none, "config/.hidden").is_err());

        let old = read_config_file(root, "config/config.txt.bak-old").unwrap();
        assert_eq!((old.format.as_str(), old.raw.as_str()), ("text", "SERVERNAME Old\n"));
        assert!(delete_config_file(root, &none, store, "i", "config/config.txt.bak-old").is_err());

        assert!(delete_config_folder(root, &none, "config/title_music").is_err());
        assert!(delete_config_folder(root, &none, "config").is_err());
        delete_config_folder(root, &none, "config/empty").unwrap();

        delete_config_file(root, &none, store, "i", track).unwrap();
        assert!(!root.join(track).exists());
        let backup = &list_backups(store, "i")[0];
        assert_eq!(backup.target_path.as_deref(), Some(track));
        restore_backup(root, store, "i", &backup.name, None).unwrap();
        assert_eq!(fs::read(root.join(track)).unwrap(), [0xff, 0, 1]);
    }

    #[test]
    fn text_editor_never_replaces_a_file_it_could_not_show() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        fs::create_dir_all(game.path().join("config")).unwrap();
        let motd = game.path().join("config/motd.txt");
        fs::write(&motd, [0xcf, 0xf0, 0xe8]).unwrap();
        assert_eq!(read_config_file(game.path(), "config/motd.txt").unwrap().format, "binary");
        assert!(save_config_file(game.path(), data.path(), "i", "config/motd.txt", Some(""), None).is_err());
        assert_eq!(fs::read(&motd).unwrap(), [0xcf, 0xf0, 0xe8]);
    }

    #[cfg(unix)]
    #[test]
    fn undeclared_config_link_is_reported_and_links_are_never_deleted() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        let target = fs::canonicalize(shared.path()).unwrap().to_string_lossy().into_owned();
        fs::write(shared.path().join("config.txt"), "SERVERNAME Shared\n").unwrap();
        std::os::unix::fs::symlink(shared.path(), game.path().join("config")).unwrap();
        std::os::unix::fs::symlink("config.txt", shared.path().join("link.txt")).unwrap();

        let blocked = config_tree(game.path(), &BTreeMap::new()).unwrap();
        assert_eq!(blocked.undeclared_link.as_deref(), Some(target.as_str()));
        assert!(blocked.files.iter().all(|f| !f.exists));
        assert!(create_config_folder(game.path(), &BTreeMap::new(), "config/new").is_err());

        let declared = BTreeMap::from([("config".to_string(), target)]);
        let tree = config_tree(game.path(), &declared).unwrap();
        assert!(tree.undeclared_link.is_none());
        assert!(tree.files.iter().any(|f| f.path == "config/config.txt" && f.exists));
        create_config_folder(game.path(), &declared, "config/new").unwrap();
        assert!(shared.path().join("new").is_dir());
        assert!(delete_config_file(game.path(), &declared, data.path(), "i", "config/link.txt").is_err());
        assert!(shared.path().join("config.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn declared_external_config_supports_editing_while_blocking_escapes() {
        let game = tempfile::tempdir().unwrap();
        let ext_cfg = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();

        fs::write(ext_cfg.path().join("config.txt"), "SERVERNAME External\n").unwrap();
        fs::write(outside.path().join("secret.txt"), "do-not-read\n").unwrap();
        std::os::unix::fs::symlink(ext_cfg.path(), game.path().join("config")).unwrap();
        // Unauthorized symlink placed INSIDE the external config dir pointing outside it.
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            ext_cfg.path().join("escape.txt"),
        )
        .unwrap();

        // Without external_storage declaration, symlinked config/ is rejected.
        assert!(read_config_file(game.path(), "config/config.txt").is_err());

        // With external_storage declaring `config -> ext_cfg`, discovery/read/save work cleanly.
        let ext_map = BTreeMap::from([(
            "config".to_string(),
            ext_cfg.path().to_string_lossy().into_owned(),
        )]);
        let discovered = discover_config_files_with_external(game.path(), &ext_map).unwrap();
        let cfg_summary = discovered.iter().find(|f| f.path == "config/config.txt").unwrap();
        assert!(cfg_summary.exists);
        assert!(
            !discovered.iter().any(|f| f.path == "config/escape.txt"),
            "escape symlink inside external config must not be discovered"
        );

        let loaded = read_config_file_with_external(game.path(), &ext_map, "config/config.txt").unwrap();
        assert_eq!(loaded.raw, "SERVERNAME External\n");

        let saved = save_config_file_with_external(
            game.path(),
            &ext_map,
            data.path(),
            "ext1",
            "config/config.txt",
            Some("SERVERNAME Updated External\n"),
            None,
        )
        .unwrap();
        assert!(saved.backup_path.is_some());
        assert_eq!(
            fs::read_to_string(ext_cfg.path().join("config.txt")).unwrap(),
            "SERVERNAME Updated External\n"
        );

        // Unauthorized symlink escape inside the declared external config target is STILL rejected.
        assert!(
            read_config_file_with_external(game.path(), &ext_map, "config/escape.txt").is_err(),
            "symlink escaping external config target must be blocked"
        );
        assert!(
            save_config_file_with_external(
                game.path(),
                &ext_map,
                data.path(),
                "ext1",
                "config/escape.txt",
                Some("pwned\n"),
                None,
            )
            .is_err()
        );

        // Tampered link pointing to a different directory than declared target is rejected.
        let wrong_ext = BTreeMap::from([(
            "config".to_string(),
            outside.path().to_string_lossy().into_owned(),
        )]);
        assert!(read_config_file_with_external(game.path(), &wrong_ext, "config/config.txt").is_err());

        // Subdirectory declaration (`config/overrides`) allows editing only that subdirectory.
        let game2 = tempfile::tempdir().unwrap();
        let ext_sub = tempfile::tempdir().unwrap();
        fs::create_dir_all(game2.path().join("config")).unwrap();
        fs::write(ext_sub.path().join("local.txt"), "KEY 1\n").unwrap();
        std::os::unix::fs::symlink(ext_sub.path(), game2.path().join("config/overrides")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            game2.path().join("config/unauthorized.txt"),
        )
        .unwrap();
        let sub_map = BTreeMap::from([(
            "config/overrides".to_string(),
            ext_sub.path().to_string_lossy().into_owned(),
        )]);
        assert_eq!(
            read_config_file_with_external(game2.path(), &sub_map, "config/overrides/local.txt")
                .unwrap()
                .raw,
            "KEY 1\n"
        );
        assert!(
            read_config_file_with_external(game2.path(), &sub_map, "config/unauthorized.txt")
                .is_err()
        );
    }

    #[test]
    fn hidden_files_are_always_rejected_regardless_of_extension() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let none = BTreeMap::new();
        fs::create_dir_all(game.path().join("config/.private")).unwrap();
        fs::write(game.path().join("config/.secrets.json"), "{\"k\":\"v\"}\n").unwrap();
        fs::write(game.path().join("config/.env.txt"), "TOKEN=secret\n").unwrap();
        fs::write(game.path().join("config/.private/tokens.toml"), "key = \"abc\"\n").unwrap();

        let tree = config_tree(game.path(), &none).unwrap();
        for hidden in [
            "config/.secrets.json",
            "config/.env.txt",
            "config/.private/tokens.toml",
        ] {
            assert!(!tree.files.iter().any(|f| f.path == hidden), "{hidden} leaked into tree");
            assert!(resolve_sandboxed_config_path(game.path(), hidden, false).is_err(), "{hidden}");
            assert!(resolve_sandboxed_config_path(game.path(), hidden, true).is_err(), "{hidden}");
            assert!(config_file_exists(game.path(), &none, hidden).is_err(), "{hidden}");
            assert!(read_config_file(game.path(), hidden).is_err(), "{hidden}");
            assert!(download_config_file(game.path(), &none, hidden).is_err(), "{hidden}");
            assert!(save_config_file(game.path(), data.path(), "i", hidden, Some("x"), None).is_err(), "{hidden}");
            assert!(upload_config_file(game.path(), &none, data.path(), "i", hidden, b"x".to_vec()).is_err(), "{hidden}");
            assert!(delete_config_file(game.path(), &none, data.path(), "i", hidden).is_err(), "{hidden}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn leaf_symlinks_are_refused_and_in_sandbox_dir_symlinks_canonicalize_and_enforce_scope() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let none = BTreeMap::new();
        fs::create_dir_all(game.path().join("config/dbconfig_dir")).unwrap();
        fs::create_dir_all(game.path().join("config/.private")).unwrap();
        fs::write(game.path().join("config/dbconfig.txt"), "PASSWORD secret\n").unwrap();
        fs::write(game.path().join("config/dbconfig_dir/creds.txt"), "PASS 123\n").unwrap();
        fs::write(game.path().join("config/.private/tokens.toml"), "tok = 1\n").unwrap();
        fs::write(game.path().join("root_secret.txt"), "root\n").unwrap();

        std::os::unix::fs::symlink("dbconfig.txt", game.path().join("config/public.txt")).unwrap();
        std::os::unix::fs::symlink("dbconfig_dir", game.path().join("config/pubdir")).unwrap();
        std::os::unix::fs::symlink(".private", game.path().join("config/hidden_alias")).unwrap();
        std::os::unix::fs::symlink("..", game.path().join("config/root_alias")).unwrap();

        // Leaf symlink is refused on every operation and target stays intact.
        assert!(resolve_sandboxed_config_path(game.path(), "config/public.txt", false).is_err());
        assert!(resolve_sandboxed_config_path(game.path(), "config/public.txt", true).is_err());
        assert!(config_file_exists(game.path(), &none, "config/public.txt").is_err());
        assert!(read_config_file(game.path(), "config/public.txt").is_err());
        assert!(download_config_file(game.path(), &none, "config/public.txt").is_err());
        assert!(save_config_file(game.path(), data.path(), "i", "config/public.txt", Some("pwn"), None).is_err());
        assert!(upload_config_file(game.path(), &none, data.path(), "i", "config/public.txt", b"pwn".to_vec()).is_err());
        assert!(delete_config_file(game.path(), &none, data.path(), "i", "config/public.txt").is_err());
        assert_eq!(fs::read_to_string(game.path().join("config/dbconfig.txt")).unwrap(), "PASSWORD secret\n");

        // Directory symlink to dbconfig_dir returns canonical relative path so RBAC catches it.
        let (canon_rel, _) = resolve_sandboxed_config_path(game.path(), "config/pubdir/creds.txt", false).unwrap();
        assert_eq!(canon_rel, "config/dbconfig_dir/creds.txt");
        assert!(needs_edit_permission(&canon_rel));
        assert!(is_dbconfig_path(&canon_rel));

        // Directory symlinks into hidden folders or outside config/ are rejected.
        assert!(resolve_sandboxed_config_path(game.path(), "config/hidden_alias/tokens.toml", false).is_err());
        assert!(resolve_sandboxed_config_path(game.path(), "config/root_alias/root_secret.txt", false).is_err());
    }

    #[test]
    fn backup_retention_is_bounded_and_oversize_files_never_oom_or_overwrite() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let none = BTreeMap::new();
        fs::create_dir_all(game.path().join("config")).unwrap();
        fs::write(game.path().join("config/config.txt"), "v0\n").unwrap();

        for i in 1..=(MAX_BACKUPS_PER_INSTANCE + 5) {
            save_config_file(
                game.path(),
                data.path(),
                "prune-inst",
                "config/config.txt",
                Some(&format!("v{i}\n")),
                None,
            )
            .unwrap();
        }
        let backups = list_backups(data.path(), "prune-inst");
        assert_eq!(backups.len(), MAX_BACKUPS_PER_INSTANCE);
        let (_, newest_raw) = read_backup(data.path(), "prune-inst", &backups[0].name).unwrap();
        assert_eq!(newest_raw, format!("v{}\n", MAX_BACKUPS_PER_INSTANCE + 4));

        // Sparse file above 64 MiB limit: metadata check succeeds without reading, download/backup/delete refuse cleanly.
        let huge = game.path().join("config/huge.ogg");
        let file = fs::File::create(&huge).unwrap();
        file.set_len(MAX_DOWNLOAD_BYTES + 1024).unwrap();
        drop(file);

        assert!(config_file_exists(game.path(), &none, "config/huge.ogg").unwrap());
        assert!(download_config_file(game.path(), &none, "config/huge.ogg").is_err());
        assert!(upload_config_file(game.path(), &none, data.path(), "prune-inst", "config/huge.ogg", b"small".to_vec()).is_err());
        assert!(delete_config_file(game.path(), &none, data.path(), "prune-inst", "config/huge.ogg").is_err());
        assert_eq!(fs::metadata(&huge).unwrap().len(), MAX_DOWNLOAD_BYTES + 1024);
    }
}
