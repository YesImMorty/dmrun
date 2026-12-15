//! Pure-Rust DMRun Atelier engines: lossless BYOND DMI codec, GAGS previewer, and DMM inspector.

pub mod base64;
mod cache;
pub mod dmi_codec;
mod dmm_edit;
pub mod dmm_inspector;
pub mod dmm_lint;
pub mod gags_preview;
pub mod prefabs;
pub mod project_index;
pub mod sprite_batch;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

pub use dmi_codec::{
    create_blank_dmi, format_dmi_description, inspect_dmi, inspect_dmi_bytes,
    save_dmi_from_png_base64, write_dmi_bytes, DmiCreateRequest, DmiMetaResponse, DmiSaveRequest,
    DmiSaveResult, DmiStateDto,
};
pub use dmm_inspector::{
    inspect_dmm_tile, list_dmm_files, list_dmm_stations, parse_dmm_file, parse_dmm_str, search_dmm,
    summarize_dmm, DmmPrefabDto, DmmSearchMatch, DmmSearchResponse, DmmStationPreset,
    DmmStationsResponse, DmmSummaryResponse, DmmTileResponse, DmmVarDto, MinimapLegendItem,
    ParsedDmm,
};
pub use gags_preview::{
    inspect_gags_config, list_gags_configs, render_gags_preview, GagsConfigInfo, GagsLayerTrace,
    GagsListEntry, GagsRenderRequest, GagsRenderResponse,
};

/// File entry returned by workspace tree discovery helpers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub name: String,
    pub size: u64,
}

/// Self-contained HTTP response returned by [`dispatch_http`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtelierHttpResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

/// Marker error indicating a workspace sandbox boundary violation.
#[derive(Debug)]
pub struct SandboxViolation(pub String);

impl fmt::Display for SandboxViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SandboxViolation {}

/// Resolve `rel_path` strictly inside `workspace_root`.
///
/// Rejects empty paths, NUL bytes, absolute paths, Windows drive prefixes, `..` traversal,
/// and any symlink (existing or dangling, intermediate or leaf) that escapes `workspace_root`.
/// Supports non-existent leaf files (and non-existent nested subdirectories) for creation flows
/// such as `dmi/create` by canonicalizing all existing ancestor components.
pub fn resolve_sandboxed_path(workspace_root: &Path, rel_path: &str) -> Result<PathBuf> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() {
        return Err(SandboxViolation("path must not be empty".to_owned()).into());
    }
    if trimmed.contains('\0') {
        return Err(SandboxViolation("path contains NUL byte".to_owned()).into());
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(
            SandboxViolation(format!("absolute path rejected: '{rel_path}'")).into(),
        );
    }
    // Reject Windows drive prefixes (e.g. `C:foo` or `C:\foo`) on every OS.
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(
            SandboxViolation(format!("drive-prefixed path rejected: '{rel_path}'")).into(),
        );
    }

    let normalized = trimmed.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(os) => {
                let s = os
                    .to_str()
                    .ok_or_else(|| SandboxViolation("non-UTF-8 path component".to_owned()))?;
                if s == ".." {
                    return Err(
                        SandboxViolation(format!("parent traversal rejected: '{rel_path}'")).into(),
                    );
                }
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(
                    SandboxViolation(format!("sandbox traversal rejected: '{rel_path}'")).into(),
                );
            }
        }
    }
    if parts.is_empty() {
        return Err(SandboxViolation("path resolves to workspace root".to_owned()).into());
    }

    let canon_root = std::fs::canonicalize(workspace_root).with_context(|| {
        format!(
            "failed to canonicalize workspace root '{}'",
            workspace_root.display()
        )
    })?;

    let mut current = canon_root.clone();
    let mut missing_tail = false;

    for part in parts {
        current.push(part);
        if missing_tail {
            continue;
        }
        match std::fs::symlink_metadata(&current) {
            Ok(_) => {
                let resolved = std::fs::canonicalize(&current).map_err(|_| {
                    SandboxViolation(format!(
                        "dangling or unresolvable symlink rejected: '{rel_path}'"
                    ))
                })?;
                if !resolved.starts_with(&canon_root) {
                    return Err(SandboxViolation(format!(
                        "symlink escape outside workspace rejected: '{rel_path}'"
                    ))
                    .into());
                }
                current = resolved;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                missing_tail = true;
            }
            Err(err) => {
                bail!("failed to inspect path '{}': {err}", current.display());
            }
        }
    }

    if !current.starts_with(&canon_root) {
        return Err(SandboxViolation(format!(
            "resolved path escapes workspace root: '{rel_path}'"
        ))
        .into());
    }

    Ok(current)
}

const MAX_SCAN_ENTRIES: usize = 60_000;
const MAX_SCAN_DURATION: Duration = Duration::from_millis(1500);
const MAX_SCAN_DEPTH: usize = 14;
const MAX_DME_SCAN_DEPTH: usize = 6;

/// Breadth-first workspace file discovery for files with extension `ext`
/// (case-insensitive, without leading dot).
///
/// Uses shallow-first BFS with strict entry, time, and depth budgets so scanning
/// a broad directory never hangs or burns 100% CPU. Skips version control, build,
/// cache, and OS/home system directories, never follows symlinks, stops after depth 0
/// when searching for `.dme` files if at least one root `.dme` is found, sorts results
/// lexicographically by relative path, and applies `limit` when `limit > 0`.
pub fn list_files_by_ext(
    workspace_root: &Path,
    ext: &str,
    query: Option<&str>,
    limit: usize,
) -> Vec<FileEntry> {
    let Ok(canon_root) = std::fs::canonicalize(workspace_root) else {
        return Vec::new();
    };
    let want_ext = ext.trim_start_matches('.').to_ascii_lowercase();
    let needle = query
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_ascii_lowercase);
    let max_depth = if want_ext == "dme" {
        MAX_DME_SCAN_DEPTH
    } else {
        MAX_SCAN_DEPTH
    };

    let started = Instant::now();
    let mut scanned_entries: usize = 0;
    let mut queue: VecDeque<(PathBuf, String, usize)> = VecDeque::new();
    queue.push_back((canon_root, String::new(), 0));
    let mut current_depth: usize = 0;
    let mut out = Vec::new();

    'scan: while let Some((dir, rel_dir, depth)) = queue.pop_front() {
        if depth > current_depth {
            if want_ext == "dme" && current_depth == 0 && !out.is_empty() {
                break 'scan;
            }
            if limit > 0 && out.len() >= limit {
                break 'scan;
            }
            current_depth = depth;
        }
        if depth > max_depth || scanned_entries >= MAX_SCAN_ENTRIES {
            break 'scan;
        }
        if started.elapsed() >= MAX_SCAN_DURATION {
            break 'scan;
        }

        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            scanned_entries += 1;
            if scanned_entries > MAX_SCAN_ENTRIES {
                break 'scan;
            }
            if scanned_entries % 512 == 0 && started.elapsed() >= MAX_SCAN_DURATION {
                break 'scan;
            }

            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            let rel = if rel_dir.is_empty() {
                name_str.to_owned()
            } else {
                format!("{rel_dir}/{name_str}")
            };

            if ft.is_dir() {
                if depth < max_depth && !should_skip_dir(name_str, &rel) {
                    queue.push_back((entry.path(), rel, depth + 1));
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }

            let matches_ext = Path::new(name_str)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(&want_ext));
            if !matches_ext {
                continue;
            }
            if let Some(ref q) = needle {
                if !rel.to_ascii_lowercase().contains(q) {
                    continue;
                }
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(FileEntry {
                path: rel,
                name: name_str.to_owned(),
                size,
            });
        }

        if want_ext == "dme" && depth == 0 && !out.is_empty() {
            break 'scan;
        }
    }

    out.sort_by(|a, b| a.path.cmp(&b.path));
    if limit > 0 && out.len() > limit {
        out.truncate(limit);
    }
    out
}

fn should_skip_dir(name: &str, rel_path: &str) -> bool {
    if matches!(
        name,
        ".git"
            | ".hg"
            | ".svn"
            | "target"
            | "node_modules"
            | ".dmrun-cache"
            | ".cache"
            | ".local"
            | ".cargo"
            | ".rustup"
            | ".npm"
            | ".nvm"
            | ".venv"
            | "__pycache__"
            | ".idea"
            | ".vscode"
    ) {
        return true;
    }
    if rel_path.eq_ignore_ascii_case("data/dmrun-cache")
        || rel_path
            .rsplit_once("/data/dmrun-cache")
            .is_some_and(|(_, tail)| tail.is_empty())
    {
        return true;
    }
    // Case-insensitive skip for common heavy Windows/macOS OS & home directories.
    if name.eq_ignore_ascii_case("AppData")
        || name.eq_ignore_ascii_case("Program Files")
        || name.eq_ignore_ascii_case("Program Files (x86)")
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
    {
        return true;
    }
    // Skip macOS `Library` and Windows `Windows` dirs at top level (case-insensitive)
    // or exact-cased anywhere, without skipping lowercase nested project dirs like `code/modules/library`.
    if name == "Library"
        || name == "Windows"
        || (!rel_path.contains('/')
            && (name.eq_ignore_ascii_case("Library") || name.eq_ignore_ascii_case("Windows")))
    {
        return true;
    }
    false
}

/// Alias for [`dispatch_http`] for callers expecting `handle_api`.
pub fn handle_api(
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    workspace_root: &Path,
) -> Option<AtelierHttpResponse> {
    dispatch_http(method, path, query, body, workspace_root)
}

/// Unified HTTP route dispatcher for all `/api/v1/atelier/*` endpoints.
///
/// Returns `None` when `path` does not start with `/api/v1/atelier/`, allowing parent routers
/// (such as `dmrun-studio`) to delegate with minimal glue code.
pub fn dispatch_http(
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    workspace_root: &Path,
) -> Option<AtelierHttpResponse> {
    let (clean_path, inline_query) = match path.split_once('?') {
        Some((p, q)) => (p, q),
        None => (path, ""),
    };
    let sub = clean_path.strip_prefix("/api/v1/atelier/")?;
    let sub = sub.trim_end_matches('/');
    let effective_query = if query.is_empty() { inline_query } else { query };
    let params = parse_query(effective_query);

    let resp = match (method.to_ascii_uppercase().as_str(), sub) {
        ("GET", "dmi/tree") => {
            let q = params.get("q").map(String::as_str);
            let limit = parse_limit(&params, 500, 5000);
            let files = list_files_by_ext(workspace_root, "dmi", q, limit);
            let total = files.len();
            json_ok(&serde_json::json!({ "files": files, "total": total }))
        }
        ("GET", "dmi/meta") => match require_param(&params, "path") {
            Ok(rel) => match resolve_sandboxed_path(workspace_root, rel)
                .and_then(|full| inspect_dmi(&full, rel))
            {
                Ok(meta) => json_ok(&meta),
                Err(err) => error_response(err),
            },
            Err(resp) => resp,
        },
        ("GET", "dmi/image") => match require_param(&params, "path") {
            Ok(rel) => match resolve_sandboxed_path(workspace_root, rel) {
                Ok(full) => {
                    let allowed_ext = full
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| {
                            e.eq_ignore_ascii_case("dmi") || e.eq_ignore_ascii_case("png")
                        });
                    if !allowed_ext {
                        json_error(400, "path must point to a .dmi or .png file")
                    } else {
                        match dm::dmi::read_png(&full) {
                            Ok(bytes) => AtelierHttpResponse {
                                status: 200,
                                content_type: "image/png",
                                body: bytes,
                            },
                            Err(err) => error_response(err.into()),
                        }
                    }
                }
                Err(err) => error_response(err),
            },
            Err(resp) => resp,
        },
        ("POST", "dmi/save") => match serde_json::from_slice::<DmiSaveRequest>(body) {
            Ok(req) => match save_dmi_from_png_base64(workspace_root, &req) {
                Ok(res) => json_ok(&res),
                Err(err) => error_response(err),
            },
            Err(err) => json_error(400, &format!("invalid dmi/save JSON: {err}")),
        },
        ("POST", "dmi/create") => match serde_json::from_slice::<DmiCreateRequest>(body) {
            Ok(req) => match create_blank_dmi(workspace_root, &req) {
                Ok(res) => json_ok(&res),
                Err(err) => error_response(err),
            },
            Err(err) => json_error(400, &format!("invalid dmi/create JSON: {err}")),
        },
        ("GET", "gags/list") => {
            let q = params
                .get("q")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase);
            let limit = parse_limit(&params, 500, 5000);
            let mut configs = list_gags_configs(workspace_root);
            if let Some(ref needle) = q {
                configs.retain(|c| {
                    c.path.to_ascii_lowercase().contains(needle)
                        || c.name.to_ascii_lowercase().contains(needle)
                });
            }
            if configs.len() > limit {
                configs.truncate(limit);
            }
            let total = configs.len();
            json_ok(&serde_json::json!({ "configs": configs, "total": total }))
        }
        ("GET", "gags/config") => match require_param(&params, "path") {
            Ok(rel) => match inspect_gags_config(workspace_root, rel) {
                Ok(info) => json_ok(&info),
                Err(err) => error_response(err),
            },
            Err(resp) => resp,
        },
        ("POST", "gags/render") => match serde_json::from_slice::<GagsRenderRequest>(body) {
            Ok(req) => match render_gags_preview(workspace_root, &req) {
                Ok(res) => json_ok(&res),
                Err(err) => error_response(err),
            },
            Err(err) => json_error(400, &format!("invalid gags/render JSON: {err}")),
        },
        ("POST", "dmm/region" | "dmm/export" | "dmm/map" | "dmm/save" | "dmm/export-full" | "dmm/create" | "dmm/merge" | "dmm/save-merged") => {
            dmm_edit::dispatch(sub, body, workspace_root)
        }
        ("POST", "dmm/lint") => dmm_lint::dispatch(body, workspace_root),
        ("GET" | "POST", sub) if sub.starts_with("project/") => {
            project_index::dispatch(method, sub, &params, body, workspace_root)
        }
        ("GET" | "POST", "dmi/bundle") | ("POST", "sprite/resolve") => {
            sprite_batch::dispatch(method, sub, &params, body, workspace_root)
        }
        ("GET" | "POST", sub) if sub.starts_with("prefabs/") => {
            prefabs::dispatch(method, sub, body, workspace_root)
        }
        ("GET", "dmm/list") => {
            let q = params.get("q").map(String::as_str);
            let limit = parse_limit(&params, 500, 5000);
            let mut files = list_dmm_files(workspace_root, q);
            if files.len() > limit {
                files.truncate(limit);
            }
            let total = files.len();
            json_ok(&serde_json::json!({ "files": files, "total": total }))
        }
        ("GET", "dmm/stations") => json_ok(&list_dmm_stations(workspace_root)),
        ("GET", "dmm/summary") => match require_param(&params, "path") {
            Ok(rel) => {
                let z = params
                    .get("z")
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(1);
                match summarize_dmm(workspace_root, rel, z) {
                    Ok(summary) => json_ok(&summary),
                    Err(err) => error_response(err),
                }
            }
            Err(resp) => resp,
        },
        ("GET", "dmm/tile") => match (
            require_param(&params, "path"),
            parse_i32_param(&params, "x"),
            parse_i32_param(&params, "y"),
        ) {
            (Ok(rel), Ok(x), Ok(y)) => {
                let z = params
                    .get("z")
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(1);
                match inspect_dmm_tile(workspace_root, rel, x, y, z) {
                    Ok(tile) => json_ok(&tile),
                    Err(err) => error_response(err),
                }
            }
            (Err(resp), _, _) | (_, Err(resp), _) | (_, _, Err(resp)) => resp,
        },
        ("GET", "dmm/search") => match require_param(&params, "path") {
            Ok(rel) => {
                let q = params
                    .get("q")
                    .or_else(|| params.get("query"))
                    .map(String::as_str)
                    .unwrap_or("");
                if q.trim().is_empty() {
                    json_error(400, "missing required query parameter 'q'")
                } else {
                    let limit = parse_limit(&params, 200, 5000);
                    match search_dmm(workspace_root, rel, q, limit) {
                        Ok(res) => json_ok(&res),
                        Err(err) => error_response(err),
                    }
                }
            }
            Err(resp) => resp,
        },
        (_, known)
            if matches!(
                known,
                "dmi/tree"
                    | "dmi/meta"
                    | "dmi/image"
                    | "dmi/save"
                    | "dmi/create"
                    | "gags/list"
                    | "gags/config"
                    | "gags/render"
                    | "dmm/list"
                    | "dmm/stations"
                    | "dmm/region"
                    | "dmm/export"
                    | "dmm/map"
                    | "dmm/save"
                    | "dmm/export-full"
                    | "dmm/create"
                    | "dmm/merge"
                    | "dmm/save-merged"
                    | "dmm/lint"
                    | "dmm/summary"
                    | "dmm/tile"
                    | "dmm/search"
                    | "dmi/bundle"
                    | "sprite/resolve"
                    | "project/dmes"
                    | "project/index"
                    | "project/type"
                    | "project/types-vars"
                    | "prefabs/list"
                    | "prefabs/save"
                    | "prefabs/delete"
            ) =>
        {
            json_error(405, &format!("method {method} not allowed for /api/v1/atelier/{known}"))
        }
        _ => json_error(404, &format!("unknown atelier endpoint: {path}")),
    };

    Some(resp)
}

fn json_ok<T: Serialize>(value: &T) -> AtelierHttpResponse {
    match serde_json::to_vec(value) {
        Ok(body) => AtelierHttpResponse {
            status: 200,
            content_type: "application/json; charset=utf-8",
            body,
        },
        Err(err) => json_error(500, &format!("JSON serialization failed: {err}")),
    }
}

fn json_error(status: u16, message: &str) -> AtelierHttpResponse {
    let body = serde_json::to_vec(&serde_json::json!({ "error": message }))
        .unwrap_or_else(|_| b"{\"error\":\"internal error\"}".to_vec());
    AtelierHttpResponse {
        status,
        content_type: "application/json; charset=utf-8",
        body,
    }
}

fn error_response(err: anyhow::Error) -> AtelierHttpResponse {
    if err.downcast_ref::<SandboxViolation>().is_some() {
        return json_error(403, &err.to_string());
    }
    if let Some(io_err) = err.downcast_ref::<std::io::Error>() {
        if io_err.kind() == std::io::ErrorKind::NotFound {
            return json_error(404, &err.to_string());
        }
    }
    for cause in err.chain() {
        if let Some(io_err) = cause.downcast_ref::<std::io::Error>() {
            if io_err.kind() == std::io::ErrorKind::NotFound {
                return json_error(404, &err.to_string());
            }
        }
    }
    json_error(400, &err.to_string())
}

fn require_param<'a>(
    params: &'a HashMap<String, String>,
    key: &str,
) -> std::result::Result<&'a str, AtelierHttpResponse> {
    params
        .get(key)
        .map(String::as_str)
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| json_error(400, &format!("missing required query parameter '{key}'")))
}

fn parse_i32_param(
    params: &HashMap<String, String>,
    key: &str,
) -> std::result::Result<i32, AtelierHttpResponse> {
    let raw = require_param(params, key)?;
    raw.parse::<i32>()
        .map_err(|_| json_error(400, &format!("invalid integer for query parameter '{key}'")))
}

fn parse_limit(params: &HashMap<String, String>, default: usize, max: usize) -> usize {
    params
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .map(|n| n.clamp(1, max))
        .unwrap_or(default)
}

fn parse_query(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let q = query.strip_prefix('?').unwrap_or(query);
    if q.is_empty() {
        return map;
    }
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_rejects_traversal_absolute_and_symlink_escapes() {
        let ws = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();

        let outside_file = outside.path().join("secret.dmi");
        std::fs::write(&outside_file, b"secret").unwrap();

        // Standard traversal and absolute paths.
        for bad in [
            "",
            "   ",
            "../../etc/passwd",
            "icons/../../../etc/passwd",
            "/etc/passwd",
            "\\etc\\passwd",
            "C:\\Windows\\System32",
            "icons/bad\0.dmi",
            ".",
        ] {
            let err = resolve_sandboxed_path(ws.path(), bad).unwrap_err();
            assert!(
                err.downcast_ref::<SandboxViolation>().is_some(),
                "expected SandboxViolation for {bad:?}, got {err:?}"
            );
        }

        // Valid non-existent leaf path (for creation) succeeds.
        let created = resolve_sandboxed_path(ws.path(), "icons/sub/new.dmi").unwrap();
        assert!(created.starts_with(std::fs::canonicalize(ws.path()).unwrap()));

        // Unix symlink escape tests (file symlink, dir symlink with new leaf, dangling symlink).
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&outside_file, ws.path().join("evil_file.dmi")).unwrap();
            symlink(outside.path(), ws.path().join("evil_dir")).unwrap();
            symlink(outside.path().join("nonexistent.dmi"), ws.path().join("dangling.dmi")).unwrap();

            assert!(resolve_sandboxed_path(ws.path(), "evil_file.dmi").is_err());
            assert!(resolve_sandboxed_path(ws.path(), "evil_dir/secret.dmi").is_err());
            assert!(resolve_sandboxed_path(ws.path(), "evil_dir/brand_new.dmi").is_err());
            assert!(resolve_sandboxed_path(ws.path(), "dangling.dmi").is_err());
        }
    }

    #[test]
    fn list_files_skips_ignored_directories() {
        let ws = tempfile::tempdir().unwrap();
        for rel in [
            "icons/a.dmi",
            "icons/sub/b.dmi",
            ".git/ignored.dmi",
            "target/ignored.dmi",
            "node_modules/ignored.dmi",
            "data/dmrun-cache/ignored.dmi",
        ] {
            let full = ws.path().join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"x").unwrap();
        }
        let files = list_files_by_ext(ws.path(), "dmi", None, 100);
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["icons/a.dmi", "icons/sub/b.dmi"]);
    }

    #[test]
    fn list_files_bfs_short_circuits_root_dme_skips_heavy_dirs_and_respects_depth_and_limit() {
        // 1. Root `.dme` short-circuits immediately without descending into subdirs or skipped dirs.
        let ws = tempfile::tempdir().unwrap();
        for rel in [
            "root.dme",
            "sub/nested.dme",
            ".cargo/ignored.dme",
            "AppData/Local/ignored.dme",
            "Library/Caches/ignored.dme",
            "Windows/System32/ignored.dme",
        ] {
            let full = ws.path().join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"// dme\n").unwrap();
        }
        let root_dmes = list_files_by_ext(ws.path(), "dme", None, 50);
        let root_paths: Vec<&str> = root_dmes.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(root_paths, vec!["root.dme"]);

        // 2. Without root `.dme`, BFS skips heavy OS/tool dirs and respects MAX_DME_SCAN_DEPTH (6).
        let ws2 = tempfile::tempdir().unwrap();
        for rel in [
            "examples/station/station.dme",
            ".cache/bad.dme",
            ".local/bad.dme",
            ".rustup/bad.dme",
            "__pycache__/bad.dme",
            "Program Files/bad.dme",
            "a/b/c/d/e/f/g/too_deep.dme", // depth 7 > MAX_DME_SCAN_DEPTH (6)
        ] {
            let full = ws2.path().join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"// dme\n").unwrap();
        }
        let sub_dmes = list_files_by_ext(ws2.path(), "dme", None, 50);
        let sub_paths: Vec<&str> = sub_dmes.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(sub_paths, vec!["examples/station/station.dme"]);

        // 3. BFS respects `limit` at shallow depth before recursing deeper.
        let ws3 = tempfile::tempdir().unwrap();
        for rel in [
            "a.dmi",
            "b.dmi",
            "c.dmi",
            "sub/d.dmi",
        ] {
            let full = ws3.path().join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"x").unwrap();
        }
        let limited = list_files_by_ext(ws3.path(), "dmi", None, 2);
        let limited_paths: Vec<&str> = limited.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(limited_paths, vec!["a.dmi", "b.dmi"]);
    }

    #[test]
    fn http_dispatcher_handles_all_twelve_atelier_routes() {
        let ws = tempfile::tempdir().unwrap();

        // Non-atelier route returns None.
        assert!(dispatch_http("GET", "/api/v1/status", "", b"", ws.path()).is_none());

        // 1. POST dmi/create
        let create_body = serde_json::to_vec(&DmiCreateRequest {
            path: "icons/demo.dmi".to_owned(),
            width: 32,
            height: 32,
            initial_state: "base".to_owned(),
            dirs: 1,
            frames: 1,
        })
        .unwrap();
        let resp = dispatch_http("POST", "/api/v1/atelier/dmi/create", "", &create_body, ws.path())
            .unwrap();
        assert_eq!(resp.status, 200);

        // 2. GET dmi/tree
        let resp = dispatch_http("GET", "/api/v1/atelier/dmi/tree", "q=demo", b"", ws.path())
            .unwrap();
        assert_eq!(resp.status, 200);
        let tree: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(tree["total"], 1);

        // 3. GET dmi/meta
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/dmi/meta",
            "path=icons%2Fdemo.dmi",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let meta: DmiMetaResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(meta.states[0].name, "base");

        // 4. GET dmi/image
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/dmi/image",
            "path=icons/demo.dmi",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.content_type, "image/png");
        assert_eq!(&resp.body[..8], b"\x89PNG\r\n\x1a\n");

        // 5. POST dmi/save (paint opaque white pixel sheet)
        let white = vec![lodepng::RGBA::new(255, 255, 255, 255); 32 * 32];
        let png = dmi_codec::encode_rgba_png(&white, 32, 32).unwrap();
        let save_body = serde_json::to_vec(&DmiSaveRequest {
            path: "icons/demo.dmi".to_owned(),
            width: 32,
            height: 32,
            states: meta.states.clone(),
            png_base64: base64::encode(&png),
        })
        .unwrap();
        let resp =
            dispatch_http("POST", "/api/v1/atelier/dmi/save", "", &save_body, ws.path()).unwrap();
        assert_eq!(resp.status, 200);

        // Prepare GAGS config & DMM map in temp workspace.
        let gags_rel = "code/modules/greyscale/json_configs/demo.json";
        let gags_full = ws.path().join(gags_rel);
        std::fs::create_dir_all(gags_full.parent().unwrap()).unwrap();
        std::fs::write(
            &gags_full,
            r#"{"icon_file":"icons/demo.dmi","demo":[{"type":"icon_state","icon_state":"base","blend_mode":"overlay","color_ids":[0]}]}"#,
        )
        .unwrap();

        // 6. GET gags/list
        let resp = dispatch_http("GET", "/api/v1/atelier/gags/list", "", b"", ws.path()).unwrap();
        assert_eq!(resp.status, 200);
        let gags_list: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(gags_list["total"], 1);

        // 7. GET gags/config
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/gags/config",
            &format!("path={gags_rel}"),
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let gags_info: GagsConfigInfo = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(gags_info.color_slots, 1);

        // 8. POST gags/render
        let render_body = serde_json::to_vec(&GagsRenderRequest {
            config_path: gags_rel.to_owned(),
            icon_state: Some("demo".to_owned()),
            icon_path: None,
            colors: vec!["#11aaee".to_owned()],
            dir: 2,
            frame: 0,
        })
        .unwrap();
        let resp = dispatch_http("POST", "/api/v1/atelier/gags/render", "", &render_body, ws.path())
            .unwrap();
        assert_eq!(resp.status, 200);
        let rendered: GagsRenderResponse = serde_json::from_slice(&resp.body).unwrap();
        assert!(rendered.missing_icon.is_none());

        // Create DMM fixture.
        let dmm_rel = "_maps/mini.dmm";
        let dmm_full = ws.path().join(dmm_rel);
        std::fs::create_dir_all(dmm_full.parent().unwrap()).unwrap();
        std::fs::write(
            &dmm_full,
            "\"a\" = (/turf/closed/wall, /area/station)\n\"b\" = (/obj/machinery/door/airlock, /turf/open/floor/iron, /area/station)\n(1,1,1) = {\"\nab\n\"}\n",
        )
        .unwrap();

        // 9. GET dmm/list
        let resp = dispatch_http("GET", "/api/v1/atelier/dmm/list", "", b"", ws.path()).unwrap();
        assert_eq!(resp.status, 200);

        // 10. GET dmm/summary
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/dmm/summary",
            "path=_maps/mini.dmm&z=1",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let summary: DmmSummaryResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!((summary.width, summary.height), (2, 1));

        // 11. GET dmm/tile
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/dmm/tile",
            "path=_maps/mini.dmm&x=2&y=1&z=1",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let tile: DmmTileResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(tile.key.as_deref(), Some("b"));

        // 12. GET dmm/search
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/dmm/search",
            "path=_maps/mini.dmm&q=airlock",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let search: DmmSearchResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(search.total_matches, 1);

        // Security, 405, 404 checks.
        let esc = handle_api("GET", "/api/v1/atelier/dmi/meta", "path=../../etc/passwd", b"", ws.path()).unwrap();
        assert_eq!(esc.status, 403);
        let bad_method = dispatch_http("GET", "/api/v1/atelier/dmi/save", "", b"", ws.path()).unwrap();
        assert_eq!(bad_method.status, 405);
        let missing_route = dispatch_http("GET", "/api/v1/atelier/nope", "", b"", ws.path()).unwrap();
        assert_eq!(missing_route.status, 404);
    }
}
