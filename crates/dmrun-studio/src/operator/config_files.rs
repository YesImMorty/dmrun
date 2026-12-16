//! Strictly sandboxed SS13 & DMRun config file discovery, structured parser,
//! atomic backup-on-save, and unified diff summary.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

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

/// Validate a relative config path and resolve it safely inside `game_root`.
/// Rejects absolute paths, `..`, NUL bytes, unsupported extensions/locations,
/// and symlinks pointing outside `game_root`.
pub fn resolve_sandboxed_config_path(
    game_root: &Path,
    rel_path: &str,
    allow_create: bool,
) -> anyhow::Result<(String, PathBuf)> {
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
    let clean_rel = clean_parts.join("/");

    // Only allow root `dmrun.json` or `.txt`/`.json`/`.toml` under `config/`.
    let allowed = if clean_rel == "dmrun.json" {
        true
    } else if clean_parts[0] == "config" && clean_parts.len() >= 2 {
        let lower = clean_rel.to_ascii_lowercase();
        lower.ends_with(".txt") || lower.ends_with(".json") || lower.ends_with(".toml")
    } else {
        false
    };
    if !allowed {
        bail!(
            "config path '{clean_rel}' is outside allowed scope (dmrun.json or config/*.txt|*.json|*.toml)"
        );
    }

    let canonical_root = fs::canonicalize(game_root)
        .with_context(|| format!("game directory not accessible: {}", game_root.display()))?;
    let candidate = canonical_root.join(&clean_rel);

    // Check every existing prefix component so no symlink can escape canonical_root.
    let mut probe = canonical_root.clone();
    for part in &clean_parts {
        probe.push(part);
        if let Ok(meta) = fs::symlink_metadata(&probe) {
            if meta.file_type().is_symlink() {
                let target = fs::canonicalize(&probe)
                    .with_context(|| format!("unresolvable symlink '{}'", clean_rel))?;
                if !target.starts_with(&canonical_root) {
                    bail!("symlink traversal outside game directory rejected: '{clean_rel}'");
                }
            }
        }
    }

    if candidate.exists() {
        let canonical_target = fs::canonicalize(&candidate)
            .with_context(|| format!("resolve config file '{clean_rel}'"))?;
        if !canonical_target.starts_with(&canonical_root) {
            bail!("path escapes game directory: '{clean_rel}'");
        }
        if !canonical_target.is_file() {
            bail!("config path is not a regular file: '{clean_rel}'");
        }
        Ok((clean_rel, canonical_target))
    } else if allow_create {
        // Verify nearest existing ancestor stays inside canonical_root.
        let mut ancestor = candidate.parent();
        while let Some(a) = ancestor {
            if a.exists() {
                let canon = fs::canonicalize(a)?;
                if !canon.starts_with(&canonical_root) {
                    bail!("path parent escapes game directory: '{clean_rel}'");
                }
                break;
            }
            ancestor = a.parent();
        }
        Ok((clean_rel, candidate))
    } else {
        bail!("config file not found: '{clean_rel}'");
    }
}

/// Discover editable config files inside `game_root` (always includes well-known SS13/DMRun files
/// plus any additional `.txt`/`.json`/`.toml` files under `config/`).
pub fn discover_config_files(game_root: &Path) -> anyhow::Result<Vec<ConfigFileSummary>> {
    let mut found: std::collections::BTreeMap<String, ConfigFileSummary> =
        std::collections::BTreeMap::new();

    if !game_root.exists() {
        return Ok(Vec::new());
    }
    let canonical_root = fs::canonicalize(game_root)
        .with_context(|| format!("canonicalize game dir {}", game_root.display()))?;

    for &rel in WELL_KNOWN_CONFIGS {
        let full = canonical_root.join(rel);
        let (exists, size_bytes, modified_ms) = if let Ok(canon) = fs::canonicalize(&full) {
            if canon.starts_with(&canonical_root) && canon.is_file() {
                file_stats(&canon)
            } else {
                (false, 0, 0)
            }
        } else {
            (false, 0, 0)
        };
        found.insert(
            rel.to_string(),
            ConfigFileSummary {
                path: rel.to_string(),
                format: detect_format(rel).to_string(),
                exists,
                size_bytes,
                modified_ms,
            },
        );
    }

    let config_dir = canonical_root.join("config");
    if config_dir.is_dir() {
        walk_config_dir(&canonical_root, &config_dir, "config", 0, &mut found);
    }

    Ok(found.into_values().collect())
}

fn walk_config_dir(
    canonical_root: &Path,
    dir: &Path,
    rel_prefix: &str,
    depth: usize,
    out: &mut std::collections::BTreeMap<String, ConfigFileSummary>,
) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(canon) = fs::canonicalize(&path) else {
            continue;
        };
        if !canon.starts_with(canonical_root) {
            continue;
        }
        let rel = format!("{rel_prefix}/{name_str}");
        if canon.is_dir() {
            walk_config_dir(canonical_root, &canon, &rel, depth + 1, out);
        } else if canon.is_file() {
            let lower = name_str.to_ascii_lowercase();
            if lower.ends_with(".txt") || lower.ends_with(".json") || lower.ends_with(".toml") {
                let (exists, size_bytes, modified_ms) = file_stats(&canon);
                out.insert(
                    rel.clone(),
                    ConfigFileSummary {
                        format: detect_format(&rel).to_string(),
                        path: rel,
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
    let lower = rel_path.to_ascii_lowercase();
    if lower.ends_with(".json") {
        "json"
    } else if lower.ends_with(".toml") {
        "toml"
    } else {
        "ss13_txt"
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
    let (clean_rel, full_path) = resolve_sandboxed_config_path(game_root, rel_path, false)?;
    let raw = fs::read_to_string(&full_path)
        .with_context(|| format!("read config file '{clean_rel}'"))?;
    let format = detect_format(&clean_rel);
    let entries = match format {
        "json" => parse_json_entries(&raw),
        _ => parse_ss13_config(&raw),
    };
    let (_, size_bytes, modified_ms) = file_stats(&full_path);
    Ok(ConfigFilePayload {
        path: clean_rel,
        format: format.to_string(),
        raw,
        entries,
        size_bytes,
        modified_ms,
    })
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
    let (clean_rel, full_path) = resolve_sandboxed_config_path(game_root, rel_path, true)?;
    let format = detect_format(&clean_rel);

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

    if format == "json" {
        serde_json::from_str::<serde_json::Value>(&new_raw)
            .with_context(|| format!("invalid JSON for '{clean_rel}'"))?;
    }

    let previous_raw = if full_path.exists() {
        fs::read_to_string(&full_path).unwrap_or_default()
    } else {
        String::new()
    };

    // Write timestamped backup before replacing existing file.
    let backup_path = if full_path.exists() {
        let backup_dir = data_dir.join("backups").join(instance_id);
        fs::create_dir_all(&backup_dir)
            .with_context(|| format!("create backup dir {}", backup_dir.display()))?;
        let ts = Utc::now().format("%Y%m%d-%H%M%S-%3f");
        let safe_name = clean_rel.replace('/', "__");
        let dest = backup_dir.join(format!("{safe_name}.{ts}.bak"));
        dmrun_core::persistence::replace(&dest, previous_raw.as_bytes())
            .with_context(|| format!("write backup {}", dest.display()))?;
        Some(dest.to_string_lossy().into_owned())
    } else {
        None
    };

    // Atomic write via dmrun_core::persistence::replace.
    dmrun_core::persistence::replace(&full_path, new_raw.as_bytes())
        .with_context(|| format!("write config file '{clean_rel}'"))?;

    let (diff, added_lines, removed_lines) =
        unified_diff_summary(&format!("a/{clean_rel}"), &format!("b/{clean_rel}"), &previous_raw, &new_raw);
    let entries = match format {
        "json" => parse_json_entries(&new_raw),
        _ => parse_ss13_config(&new_raw),
    };

    Ok(ConfigSaveResult {
        ok: true,
        path: clean_rel,
        format: format.to_string(),
        backup_path,
        diff,
        added_lines,
        removed_lines,
        raw: new_raw,
        entries,
    })
}

/// Infer the relative config path (e.g. `config/config.txt`) from a backup filename.
pub fn infer_backup_target_path(backup_name: &str) -> Option<String> {
    let stem = backup_name.strip_suffix(".bak")?;
    let (safe_name, _ts) = stem.rsplit_once('.')?;
    if safe_name.is_empty() {
        return None;
    }
    Some(safe_name.replace("__", "/"))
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
    let raw = fs::read_to_string(&full)
        .with_context(|| format!("read backup {}", full.display()))?;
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
    let (inferred, raw) = read_backup(data_dir, instance_id, backup_name)?;
    let target = target_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&inferred);
    save_config_file(game_root, data_dir, instance_id, target, Some(&raw), None)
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
    items.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| b.name.cmp(&a.name)));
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
}
