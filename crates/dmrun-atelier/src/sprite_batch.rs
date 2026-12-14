//! Batched DMI frame / sheet bundle and GAGS sprite resolver for World Studio 2.0.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use anyhow::{anyhow, ensure, Result};
use dm::dmi::{Dir, Metadata};
use lodepng::RGBA;
use serde::{Deserialize, Serialize};

use crate::base64;
use crate::dmi_codec::{encode_rgba_png, extract_sprite_frame, inspect_dmi_bytes, DmiMetaResponse};
use crate::gags_preview::{list_gags_configs, render_gags_preview, GagsListEntry, GagsRenderRequest};
use crate::{error_response, json_error, json_ok, require_param, resolve_sandboxed_path, AtelierHttpResponse};

const MAX_BUNDLE_BATCH: usize = 16;
const MAX_RESOLVE_BATCH: usize = 64;
const MAX_REQUEST_BYTES: usize = 1 << 20;
const MAX_CACHED_BUNDLES: usize = 128;
const MAX_CACHED_SHEETS: usize = 32;
const MAX_CACHED_FRAMES: usize = 4096;
const FRAME_EVICT_BATCH: usize = 512;

fn default_south_dir() -> i32 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DmiBundleResponse {
    pub path: String,
    pub meta: DmiMetaResponse,
    pub png_base64: String,
}

#[derive(Debug, Deserialize)]
struct DmiBundleBatchRequest {
    paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DmiBundleBatchItem {
    pub path: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<DmiMetaResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DmiBundleBatchResponse {
    pub bundles: Vec<DmiBundleBatchItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpriteResolveItemRequest {
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default, alias = "icon_state")]
    pub state: Option<String>,
    #[serde(default = "default_south_dir")]
    pub dir: i32,
    #[serde(default)]
    pub frame: u32,
    #[serde(default, alias = "greyscale_config")]
    pub gags_config: Option<String>,
    #[serde(default, alias = "greyscale_colors")]
    pub gags_colors: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SpriteResolveRequest {
    items: Vec<SpriteResolveItemRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpriteResolveItemResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl SpriteResolveItemResult {
    fn ok(width: u32, height: u32, png_base64: String) -> Self {
        Self {
            ok: true,
            width: Some(width),
            height: Some(height),
            png_base64: Some(png_base64),
            error: None,
        }
    }

    fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            width: None,
            height: None,
            png_base64: None,
            error: Some(message.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpriteResolveResponse {
    pub items: Vec<SpriteResolveItemResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

struct CachedBundle {
    stamp: FileStamp,
    last_used: AtomicU64,
    meta: DmiMetaResponse,
    png_base64: String,
}

struct CachedDecodedSheet {
    stamp: FileStamp,
    last_used: AtomicU64,
    bitmap: lodepng::Bitmap<RGBA>,
    meta: Metadata,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FrameCacheKey {
    path: PathBuf,
    stamp: FileStamp,
    extra_stamp: Option<FileStamp>,
    state: String,
    dir: i32,
    frame: u32,
    gags_colors: String,
}

struct CachedFrame {
    width: u32,
    height: u32,
    png_base64: String,
    last_used: u64,
}

static BUNDLE_CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<CachedBundle>>>> = OnceLock::new();
static SHEET_CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<CachedDecodedSheet>>>> = OnceLock::new();
static FRAME_CACHE: OnceLock<Mutex<HashMap<FrameCacheKey, CachedFrame>>> = OnceLock::new();
static CACHE_CLOCK: AtomicU64 = AtomicU64::new(1);

fn bundle_cache() -> &'static Mutex<HashMap<PathBuf, Arc<CachedBundle>>> {
    BUNDLE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sheet_cache() -> &'static Mutex<HashMap<PathBuf, Arc<CachedDecodedSheet>>> {
    SHEET_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn frame_cache() -> &'static Mutex<HashMap<FrameCacheKey, CachedFrame>> {
    FRAME_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_tick() -> u64 {
    CACHE_CLOCK.fetch_add(1, Ordering::Relaxed)
}

fn file_stamp(path: &Path) -> Result<FileStamp> {
    let meta = std::fs::metadata(path)?;
    ensure!(meta.is_file(), "'{}' is not a regular file", path.display());
    Ok(FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn has_icon_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dmi") || e.eq_ignore_ascii_case("png"))
}

/// Dispatch `/api/v1/atelier/sprite/*` and `/api/v1/atelier/dmi/bundle` HTTP routes.
pub(crate) fn dispatch(
    method: &str,
    sub: &str,
    params: &HashMap<String, String>,
    body: &[u8],
    workspace_root: &Path,
) -> AtelierHttpResponse {
    let upper = method.to_ascii_uppercase();
    match (upper.as_str(), sub) {
        ("GET", "dmi/bundle") => match require_param(params, "path") {
            Ok(rel) => match load_dmi_bundle(workspace_root, rel.trim()) {
                Ok(bundle) => json_ok(&bundle),
                Err(err) => error_response(err),
            },
            Err(resp) => resp,
        },
        ("POST", "dmi/bundle") => {
            if body.len() > MAX_REQUEST_BYTES {
                return json_error(413, "dmi/bundle request exceeds 1 MiB");
            }
            let req: DmiBundleBatchRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(err) => return json_error(400, &format!("invalid dmi/bundle JSON: {err}")),
            };
            if req.paths.len() > MAX_BUNDLE_BATCH {
                return json_error(
                    400,
                    &format!("too many paths ({}, max {MAX_BUNDLE_BATCH})", req.paths.len()),
                );
            }
            let bundles = req
                .paths
                .iter()
                .map(|raw| {
                    let rel = raw.trim();
                    match load_dmi_bundle(workspace_root, rel) {
                        Ok(b) => DmiBundleBatchItem {
                            path: b.path,
                            ok: true,
                            meta: Some(b.meta),
                            png_base64: Some(b.png_base64),
                            error: None,
                        },
                        Err(err) => DmiBundleBatchItem {
                            path: rel.to_owned(),
                            ok: false,
                            meta: None,
                            png_base64: None,
                            error: Some(err.to_string()),
                        },
                    }
                })
                .collect();
            json_ok(&DmiBundleBatchResponse { bundles })
        }
        ("POST", "sprite/resolve") => {
            if body.len() > MAX_REQUEST_BYTES {
                return json_error(413, "sprite/resolve request exceeds 1 MiB");
            }
            let req: SpriteResolveRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(err) => return json_error(400, &format!("invalid sprite/resolve JSON: {err}")),
            };
            if req.items.len() > MAX_RESOLVE_BATCH {
                return json_error(
                    400,
                    &format!("too many items ({}, max {MAX_RESOLVE_BATCH})", req.items.len()),
                );
            }
            let mut gags_catalog: Option<Vec<GagsListEntry>> = None;
            let items = req
                .items
                .iter()
                .map(|item| resolve_single_item(workspace_root, item, &mut gags_catalog))
                .collect();
            json_ok(&SpriteResolveResponse { items })
        }
        (_, "dmi/bundle" | "sprite/resolve") => json_error(
            405,
            &format!("method {method} not allowed for /api/v1/atelier/{sub}"),
        ),
        _ => json_error(404, &format!("unknown sprite endpoint: /api/v1/atelier/{sub}")),
    }
}

/// Load a sandboxed `.dmi` (or `.png`) sheet with mtime-keyed caching, returning metadata + base64 PNG.
pub fn load_dmi_bundle(workspace_root: &Path, rel_path: &str) -> Result<DmiBundleResponse> {
    let full = resolve_sandboxed_path(workspace_root, rel_path)?;
    ensure!(
        has_icon_ext(&full),
        "path must point to a .dmi or .png file: '{rel_path}'"
    );
    let stamp = file_stamp(&full)?;
    let canon = std::fs::canonicalize(&full)?;

    {
        let guard = bundle_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = guard.get(&canon) {
            if entry.stamp == stamp {
                entry.last_used.store(next_tick(), Ordering::Relaxed);
                let mut meta = entry.meta.clone();
                meta.path = rel_path.to_owned();
                return Ok(DmiBundleResponse {
                    path: rel_path.to_owned(),
                    meta,
                    png_base64: entry.png_base64.clone(),
                });
            }
        }
    }

    let bytes = dm::dmi::read_png(&canon)?;
    let meta = inspect_dmi_bytes(&bytes, rel_path)?;
    let png_base64 = base64::encode(&bytes);

    let entry = Arc::new(CachedBundle {
        stamp,
        last_used: AtomicU64::new(next_tick()),
        meta: meta.clone(),
        png_base64: png_base64.clone(),
    });

    {
        let mut guard = bundle_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.contains_key(&canon) && guard.len() >= MAX_CACHED_BUNDLES {
            if let Some(victim) = guard
                .iter()
                .min_by_key(|(_, v)| v.last_used.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone())
            {
                guard.remove(&victim);
            }
        }
        guard.insert(canon, entry);
    }

    Ok(DmiBundleResponse {
        path: rel_path.to_owned(),
        meta,
        png_base64,
    })
}

fn load_decoded_sheet(canon: &Path, stamp: FileStamp) -> Result<Arc<CachedDecodedSheet>> {
    {
        let guard = sheet_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = guard.get(canon) {
            if entry.stamp == stamp {
                entry.last_used.store(next_tick(), Ordering::Relaxed);
                return Ok(Arc::clone(entry));
            }
        }
    }

    let bytes = dm::dmi::read_png(canon)?;
    let (bitmap, meta) =
        Metadata::from_bytes(&bytes).map_err(|e| anyhow!("invalid DMI/PNG data: {e}"))?;
    let entry = Arc::new(CachedDecodedSheet {
        stamp,
        last_used: AtomicU64::new(next_tick()),
        bitmap,
        meta,
    });

    {
        let mut guard = sheet_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.contains_key(canon) && guard.len() >= MAX_CACHED_SHEETS {
            if let Some(victim) = guard
                .iter()
                .min_by_key(|(_, v)| v.last_used.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone())
            {
                guard.remove(&victim);
            }
        }
        guard.insert(canon.to_path_buf(), Arc::clone(&entry));
    }

    Ok(entry)
}

fn cache_get_frame(key: &FrameCacheKey) -> Option<(u32, u32, String)> {
    let mut guard = frame_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = guard.get_mut(key)?;
    entry.last_used = next_tick();
    Some((entry.width, entry.height, entry.png_base64.clone()))
}

fn cache_put_frame(key: FrameCacheKey, width: u32, height: u32, png_base64: String) {
    let mut guard = frame_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !guard.contains_key(&key) && guard.len() >= MAX_CACHED_FRAMES {
        let mut by_age: Vec<(u64, FrameCacheKey)> = guard
            .iter()
            .map(|(k, v)| (v.last_used, k.clone()))
            .collect();
        by_age.sort_unstable_by_key(|(ts, _)| *ts);
        for (_, victim) in by_age.into_iter().take(FRAME_EVICT_BATCH) {
            guard.remove(&victim);
        }
    }
    guard.insert(
        key,
        CachedFrame {
            width,
            height,
            png_base64,
            last_used: next_tick(),
        },
    );
}

fn resolve_single_item(
    workspace_root: &Path,
    item: &SpriteResolveItemRequest,
    gags_catalog: &mut Option<Vec<GagsListEntry>>,
) -> SpriteResolveItemResult {
    let gags_cfg = item
        .gags_config
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(cfg_spec) = gags_cfg {
        return resolve_gags_item(workspace_root, cfg_spec, item, gags_catalog);
    }

    let Some(icon_rel) = item
        .icon
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return SpriteResolveItemResult::err("missing required 'icon' or 'gags_config'");
    };

    resolve_dmi_frame_item(workspace_root, icon_rel, item)
}

fn resolve_dmi_frame_item(
    workspace_root: &Path,
    icon_rel: &str,
    item: &SpriteResolveItemRequest,
) -> SpriteResolveItemResult {
    let full = match resolve_sandboxed_path(workspace_root, icon_rel) {
        Ok(p) => p,
        Err(err) => return SpriteResolveItemResult::err(err.to_string()),
    };
    if !has_icon_ext(&full) {
        return SpriteResolveItemResult::err(format!(
            "icon must be a .dmi or .png file: '{icon_rel}'"
        ));
    }
    let stamp = match file_stamp(&full) {
        Ok(s) => s,
        Err(err) => return SpriteResolveItemResult::err(format!("icon '{icon_rel}': {err}")),
    };
    let canon = match std::fs::canonicalize(&full) {
        Ok(c) => c,
        Err(err) => return SpriteResolveItemResult::err(err.to_string()),
    };

    let dir = Dir::from_int(item.dir).unwrap_or(Dir::South);
    let state = item.state.as_deref().unwrap_or("");
    let key = FrameCacheKey {
        path: canon.clone(),
        stamp,
        extra_stamp: None,
        state: state.to_owned(),
        dir: dir.to_int(),
        frame: item.frame,
        gags_colors: String::new(),
    };

    if let Some((w, h, b64)) = cache_get_frame(&key) {
        return SpriteResolveItemResult::ok(w, h, b64);
    }

    let sheet = match load_decoded_sheet(&canon, stamp) {
        Ok(s) => s,
        Err(err) => return SpriteResolveItemResult::err(err.to_string()),
    };

    let (pixels, width, height) = if sheet.meta.states.is_empty() && state.is_empty() {
        let w = sheet.bitmap.width as u32;
        let h = sheet.bitmap.height as u32;
        (sheet.bitmap.buffer.clone(), w, h)
    } else {
        let Some(cropped) =
            extract_sprite_frame(&sheet.bitmap, &sheet.meta, state, dir, item.frame)
        else {
            return SpriteResolveItemResult::err(format!(
                "icon_state '{state}' not found in '{icon_rel}'"
            ));
        };
        (cropped, sheet.meta.width.max(1), sheet.meta.height.max(1))
    };

    let png = match encode_rgba_png(&pixels, width, height) {
        Ok(bytes) => bytes,
        Err(err) => return SpriteResolveItemResult::err(err.to_string()),
    };
    let png_base64 = base64::encode(&png);
    cache_put_frame(key, width, height, png_base64.clone());
    SpriteResolveItemResult::ok(width, height, png_base64)
}

fn resolve_gags_item(
    workspace_root: &Path,
    cfg_spec: &str,
    item: &SpriteResolveItemRequest,
    gags_catalog: &mut Option<Vec<GagsListEntry>>,
) -> SpriteResolveItemResult {
    let (config_rel, inferred_icon) =
        match resolve_gags_config_path(workspace_root, cfg_spec, gags_catalog) {
            Ok(found) => found,
            Err(err) => return SpriteResolveItemResult::err(err.to_string()),
        };

    let config_full = match resolve_sandboxed_path(workspace_root, &config_rel) {
        Ok(p) => p,
        Err(err) => return SpriteResolveItemResult::err(err.to_string()),
    };
    let stamp = match file_stamp(&config_full) {
        Ok(s) => s,
        Err(err) => {
            return SpriteResolveItemResult::err(format!("GAGS config '{config_rel}': {err}"));
        }
    };
    let canon_cfg = match std::fs::canonicalize(&config_full) {
        Ok(c) => c,
        Err(err) => return SpriteResolveItemResult::err(err.to_string()),
    };

    let effective_icon = item
        .icon
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or(inferred_icon);

    let extra_stamp = match effective_icon.as_deref() {
        Some(icon_rel) => match resolve_sandboxed_path(workspace_root, icon_rel) {
            Ok(p) => file_stamp(&p).ok(),
            Err(err) => return SpriteResolveItemResult::err(err.to_string()),
        },
        None => None,
    };

    let colors = item
        .gags_colors
        .as_deref()
        .map(parse_gags_colors)
        .unwrap_or_default();
    let colors_key = colors.join("");
    let dir = Dir::from_int(item.dir).unwrap_or(Dir::South);
    let state_opt = item
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let cache_key = FrameCacheKey {
        path: canon_cfg,
        stamp,
        extra_stamp,
        state: state_opt.clone().unwrap_or_default(),
        dir: dir.to_int(),
        frame: item.frame,
        gags_colors: colors_key,
    };

    if let Some((w, h, b64)) = cache_get_frame(&cache_key) {
        return SpriteResolveItemResult::ok(w, h, b64);
    }

    let req = GagsRenderRequest {
        config_path: config_rel,
        icon_state: state_opt,
        icon_path: effective_icon,
        colors,
        dir: dir.to_int(),
        frame: item.frame,
    };

    match render_gags_preview(workspace_root, &req) {
        Ok(res) => {
            cache_put_frame(cache_key, res.width, res.height, res.png_base64.clone());
            SpriteResolveItemResult::ok(res.width, res.height, res.png_base64)
        }
        Err(err) => SpriteResolveItemResult::err(err.to_string()),
    }
}

fn resolve_gags_config_path(
    workspace_root: &Path,
    cfg_spec: &str,
    gags_catalog: &mut Option<Vec<GagsListEntry>>,
) -> Result<(String, Option<String>)> {
    let trimmed = cfg_spec.trim();
    if trimmed.is_empty() {
        anyhow::bail!("empty gags_config");
    }

    // Direct workspace-relative JSON path (not a DM `/datum/...` typepath).
    if !trimmed.starts_with('/') {
        let full = resolve_sandboxed_path(workspace_root, trimmed)?;
        ensure!(
            full.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json")),
            "gags_config path must be a .json file: '{trimmed}'"
        );
        ensure!(full.is_file(), "GAGS config file not found: '{trimmed}'");
        return Ok((trimmed.replace('\\', "/"), None));
    }

    // DM `/datum/greyscale_config/...` typepath: first consult indexed ObjectTree if present.
    if let Some((json_rel, icon_rel)) =
        crate::project_index::resolve_gags_config_typepath(workspace_root, trimmed)
    {
        if resolve_sandboxed_path(workspace_root, &json_rel).is_ok_and(|p| p.is_file()) {
            return Ok((json_rel, icon_rel));
        }
    }

    // Fallback: match against discovered workspace GAGS JSON configs by stem/suffix.
    let catalog = gags_catalog.get_or_insert_with(|| list_gags_configs(workspace_root));
    let tail = trimmed
        .strip_prefix("/datum/greyscale_config/")
        .unwrap_or_else(|| trimmed.trim_start_matches('/'));
    let last_seg = tail.rsplit('/').next().unwrap_or(tail);
    let underscored = tail.replace('/', "_");
    let suffix_json = format!("/{tail}.json").to_ascii_lowercase();

    if let Some(entry) = catalog.iter().find(|e| {
        let lower = e.path.to_ascii_lowercase();
        lower.ends_with(&suffix_json) || lower == format!("{tail}.json").to_ascii_lowercase()
    }) {
        return Ok((entry.path.clone(), None));
    }
    if let Some(entry) = catalog
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(&underscored))
    {
        return Ok((entry.path.clone(), None));
    }
    if let Some(entry) = catalog
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(last_seg))
    {
        return Ok((entry.path.clone(), None));
    }

    Err(anyhow!("GAGS config not found for '{trimmed}'"))
}

/// Parse packed GAGS color strings such as `"#ff0000#00ff00"` or `"#ff0000, #00ff00"` into a Vec.
pub(crate) fn parse_gags_colors(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.contains('#') {
        let mut out = Vec::new();
        for part in trimmed.split('#') {
            let clean = part
                .trim()
                .trim_matches(|c: char| c == ',' || c == ';' || c.is_whitespace());
            if !clean.is_empty() {
                out.push(format!("#{clean}"));
            }
        }
        return out;
    }
    trimmed
        .split([',', ';', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dmi_codec::{write_dmi_bytes, DmiStateDto};
    use crate::dispatch_http;

    fn write_test_dmi(path: &Path) {
        // 32x32 cells, 2 states:
        // - "floor" (1 dir, 1 frame) filled with solid blue (20, 80, 220, 255)
        // - "door"  (4 dirs: S/N/E/W, 2 frames) with distinct colors per (dir, frame)
        // Total = 1 + 8 = 9 slots -> 3x3 grid = 96x96 sheet.
        let w = 32u32;
        let h = 32u32;
        let cols = 3u32;
        let sw = cols * w;
        let sh = 3 * h;
        let mut rgba = vec![0u8; (sw * sh * 4) as usize];

        let mut fill_slot = |slot: u32, color: [u8; 4]| {
            let cx = (slot % cols) * w;
            let cy = (slot / cols) * h;
            for y in 0..h {
                for x in 0..w {
                    let idx = (((cy + y) * sw + (cx + x)) * 4) as usize;
                    rgba[idx..idx + 4].copy_from_slice(&color);
                }
            }
        };

        // Slot 0: floor
        fill_slot(0, [20, 80, 220, 255]);
        // Slots 1..9: door (frame 0: dirs S=1, N=2, E=3, W=4; frame 1: dirs S=5, N=6, E=7, W=8)
        fill_slot(1, [255, 0, 0, 255]); // dir=2 (S), frame=0
        fill_slot(2, [0, 255, 0, 255]); // dir=1 (N), frame=0
        fill_slot(3, [0, 0, 255, 255]); // dir=4 (E), frame=0
        fill_slot(4, [255, 255, 0, 255]); // dir=8 (W), frame=0
        fill_slot(5, [128, 0, 0, 255]); // dir=2 (S), frame=1
        fill_slot(6, [0, 128, 0, 255]); // dir=1 (N), frame=1
        fill_slot(7, [0, 0, 128, 255]); // dir=4 (E), frame=1
        fill_slot(8, [128, 128, 0, 255]); // dir=8 (W), frame=1

        let states = vec![
            DmiStateDto {
                name: "floor".to_owned(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: 0,
            },
            DmiStateDto {
                name: "door".to_owned(),
                dirs: 4,
                frames: 2,
                delays: vec![1.0, 2.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: 1,
            },
        ];

        let bytes = write_dmi_bytes(w, h, &states, &rgba, sw, sh).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn dmi_bundle_single_and_batch_and_sandbox_rejection() {
        let ws = tempfile::tempdir().unwrap();
        write_test_dmi(&ws.path().join("icons/turfs.dmi"));

        // Single GET dmi/bundle.
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/dmi/bundle",
            "path=icons/turfs.dmi",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let bundle: DmiBundleResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(bundle.path, "icons/turfs.dmi");
        assert_eq!(bundle.meta.width, 32);
        assert_eq!(bundle.meta.height, 32);
        assert_eq!(bundle.meta.states.len(), 2);
        let raw_png = base64::decode(&bundle.png_base64).unwrap();
        assert_eq!(&raw_png[..8], b"\x89PNG\r\n\x1a\n");

        // Sandbox escape on GET returns 403.
        let escape = dispatch_http(
            "GET",
            "/api/v1/atelier/dmi/bundle",
            "path=../../etc/passwd.dmi",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(escape.status, 403);

        // Batch POST dmi/bundle handles mixed valid + missing + escape gracefully.
        let body = serde_json::to_vec(&serde_json::json!({
            "paths": ["icons/turfs.dmi", "icons/missing.dmi", "../escape.dmi"]
        }))
        .unwrap();
        let batch_resp =
            dispatch_http("POST", "/api/v1/atelier/dmi/bundle", "", &body, ws.path()).unwrap();
        assert_eq!(batch_resp.status, 200);
        let parsed: DmiBundleBatchResponse = serde_json::from_slice(&batch_resp.body).unwrap();
        assert_eq!(parsed.bundles.len(), 3);
        assert!(parsed.bundles[0].ok);
        assert!(parsed.bundles[0].meta.is_some());
        assert!(parsed.bundles[0].png_base64.is_some());
        assert!(!parsed.bundles[1].ok);
        assert!(parsed.bundles[1].error.is_some());
        assert!(!parsed.bundles[2].ok);
        assert!(parsed.bundles[2].error.is_some());
    }

    #[test]
    fn sprite_resolve_crops_exact_state_dir_frame_and_isolates_errors() {
        let ws = tempfile::tempdir().unwrap();
        write_test_dmi(&ws.path().join("icons/turfs.dmi"));

        let body = serde_json::to_vec(&serde_json::json!({
            "items": [
                { "icon": "icons/turfs.dmi", "state": "floor", "dir": 2, "frame": 0 },
                { "icon": "icons/turfs.dmi", "state": "door", "dir": 4, "frame": 0 },
                { "icon": "icons/turfs.dmi", "state": "door", "dir": 1, "frame": 1 },
                { "icon": "icons/turfs.dmi", "state": "no_such_state", "dir": 2, "frame": 0 },
                { "icon": "icons/missing.dmi", "state": "floor" },
                { "icon": "../../etc/passwd.dmi", "state": "floor" }
            ]
        }))
        .unwrap();

        let resp =
            dispatch_http("POST", "/api/v1/atelier/sprite/resolve", "", &body, ws.path()).unwrap();
        assert_eq!(resp.status, 200);
        let resolved: SpriteResolveResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(resolved.items.len(), 6);

        // Item 0: floor -> blue (20, 80, 220, 255)
        assert!(resolved.items[0].ok);
        assert_eq!(resolved.items[0].width, Some(32));
        assert_eq!(resolved.items[0].height, Some(32));
        let bmp0 = lodepng::decode32(
            base64::decode(resolved.items[0].png_base64.as_deref().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(bmp0.buffer[0], RGBA::new(20, 80, 220, 255));

        // Item 1: door dir=4 (East) frame=0 -> slot 3 -> (0, 0, 255, 255)
        assert!(resolved.items[1].ok);
        let bmp1 = lodepng::decode32(
            base64::decode(resolved.items[1].png_base64.as_deref().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(bmp1.buffer[0], RGBA::new(0, 0, 255, 255));

        // Item 2: door dir=1 (North) frame=1 -> slot 6 -> (0, 128, 0, 255)
        assert!(resolved.items[2].ok);
        let bmp2 = lodepng::decode32(
            base64::decode(resolved.items[2].png_base64.as_deref().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(bmp2.buffer[0], RGBA::new(0, 128, 0, 255));

        // Items 3, 4, 5: missing state, missing file, sandbox escape -> ok=false without failing batch.
        for idx in [3, 4, 5] {
            assert!(!resolved.items[idx].ok, "item {idx} should fail");
            assert!(resolved.items[idx].error.is_some());
        }

        // Second call hits frame cache and returns identical pixels.
        let resp2 =
            dispatch_http("POST", "/api/v1/atelier/sprite/resolve", "", &body, ws.path()).unwrap();
        assert_eq!(resp2.status, 200);
        let resolved2: SpriteResolveResponse = serde_json::from_slice(&resp2.body).unwrap();
        assert_eq!(resolved2.items[0].png_base64, resolved.items[0].png_base64);
    }

    #[test]
    fn sprite_resolve_renders_gags_by_json_path_and_by_typepath() {
        let ws = tempfile::tempdir().unwrap();

        // Create a white 32x32 DMI for GAGS tinting.
        let white_rgba = vec![255u8; 32 * 32 * 4];
        let dmi = write_dmi_bytes(
            32,
            32,
            &[DmiStateDto {
                name: "cloth".to_owned(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: 0,
            }],
            &white_rgba,
            32,
            32,
        )
        .unwrap();
        std::fs::create_dir_all(ws.path().join("icons")).unwrap();
        std::fs::write(ws.path().join("icons/jumpsuit.dmi"), dmi).unwrap();

        let cfg_rel = "code/modules/greyscale/json_configs/jumpsuit.json";
        let cfg_full = ws.path().join(cfg_rel);
        std::fs::create_dir_all(cfg_full.parent().unwrap()).unwrap();
        std::fs::write(
            &cfg_full,
            r#"{
                "icon_file": "icons/jumpsuit.dmi",
                "jumpsuit": [
                    { "type": "icon_state", "icon_state": "cloth", "blend_mode": "overlay", "color_ids": [0] }
                ]
            }"#,
        )
        .unwrap();

        let body = serde_json::to_vec(&serde_json::json!({
            "items": [
                {
                    "gags_config": cfg_rel,
                    "state": "jumpsuit",
                    "gags_colors": "#cc2244#00ff00",
                    "dir": 2,
                    "frame": 0
                },
                {
                    "gags_config": "/datum/greyscale_config/jumpsuit",
                    "state": "jumpsuit",
                    "gags_colors": "#1188ee",
                    "dir": 2,
                    "frame": 0
                }
            ]
        }))
        .unwrap();

        let resp =
            dispatch_http("POST", "/api/v1/atelier/sprite/resolve", "", &body, ws.path()).unwrap();
        assert_eq!(resp.status, 200);
        let parsed: SpriteResolveResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(parsed.items.len(), 2);

        assert!(parsed.items[0].ok, "err: {:?}", parsed.items[0].error);
        let bmp0 = lodepng::decode32(
            base64::decode(parsed.items[0].png_base64.as_deref().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(bmp0.buffer[0], RGBA::new(0xcc, 0x22, 0x44, 255));

        assert!(parsed.items[1].ok, "err: {:?}", parsed.items[1].error);
        let bmp1 = lodepng::decode32(
            base64::decode(parsed.items[1].png_base64.as_deref().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(bmp1.buffer[0], RGBA::new(0x11, 0x88, 0xee, 255));
    }

    #[test]
    fn sprite_resolve_maps_gags_typepath_via_dme_object_tree() {
        let ws = tempfile::tempdir().unwrap();

        let white_rgba = vec![255u8; 32 * 32 * 4];
        let dmi = write_dmi_bytes(
            32,
            32,
            &[DmiStateDto {
                name: "base_layer".to_owned(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                hotspot: None,
                first_slot: 0,
            }],
            &white_rgba,
            32,
            32,
        )
        .unwrap();
        std::fs::create_dir_all(ws.path().join("icons/custom")).unwrap();
        std::fs::write(ws.path().join("icons/custom/suit_src.dmi"), dmi).unwrap();

        // Notice the JSON file name does NOT match the typepath name (`alpha_cfg.json` vs `special_suit`).
        let cfg_rel = "code/gags/alpha_cfg.json";
        std::fs::create_dir_all(ws.path().join("code/gags")).unwrap();
        std::fs::write(
            ws.path().join(cfg_rel),
            r#"{
                "suit_state": [
                    { "type": "icon_state", "icon_state": "base_layer", "blend_mode": "overlay", "color_ids": [0] }
                ]
            }"#,
        )
        .unwrap();

        std::fs::write(
            ws.path().join("game.dme"),
            r#"
/datum/greyscale_config/special_suit
	var/json_config = 'code/gags/alpha_cfg.json'
	var/icon_file = 'icons/custom/suit_src.dmi'
"#,
        )
        .unwrap();

        let body = serde_json::to_vec(&serde_json::json!({
            "items": [
                {
                    "gags_config": "/datum/greyscale_config/special_suit",
                    "state": "suit_state",
                    "gags_colors": "#33aa55"
                }
            ]
        }))
        .unwrap();

        let resp =
            dispatch_http("POST", "/api/v1/atelier/sprite/resolve", "", &body, ws.path()).unwrap();
        assert_eq!(resp.status, 200);
        let parsed: SpriteResolveResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert!(parsed.items[0].ok, "err: {:?}", parsed.items[0].error);
        let bmp = lodepng::decode32(
            base64::decode(parsed.items[0].png_base64.as_deref().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(bmp.buffer[0], RGBA::new(0x33, 0xaa, 0x55, 255));
    }

    #[test]
    fn parse_gags_colors_handles_packed_and_delimited_formats() {
        assert_eq!(
            parse_gags_colors("#ff0000#00ff00#0000ff"),
            vec!["#ff0000", "#00ff00", "#0000ff"]
        );
        assert_eq!(
            parse_gags_colors("#ff0000, #00ff00"),
            vec!["#ff0000", "#00ff00"]
        );
        assert_eq!(parse_gags_colors("red blue"), vec!["red", "blue"]);
        assert!(parse_gags_colors("   ").is_empty());
    }

    #[test]
    fn batch_limits_are_enforced() {
        let ws = tempfile::tempdir().unwrap();
        let too_many_paths: Vec<String> = (0..17).map(|i| format!("icons/{i}.dmi")).collect();
        let body = serde_json::to_vec(&serde_json::json!({ "paths": too_many_paths })).unwrap();
        let resp =
            dispatch_http("POST", "/api/v1/atelier/dmi/bundle", "", &body, ws.path()).unwrap();
        assert_eq!(resp.status, 400);

        let too_many_items: Vec<serde_json::Value> = (0..65)
            .map(|i| serde_json::json!({ "icon": format!("icons/{i}.dmi") }))
            .collect();
        let body2 = serde_json::to_vec(&serde_json::json!({ "items": too_many_items })).unwrap();
        let resp2 =
            dispatch_http("POST", "/api/v1/atelier/sprite/resolve", "", &body2, ws.path()).unwrap();
        assert_eq!(resp2.status, 400);
    }

    #[test]
    fn dmi_bundle_and_frame_cache_invalidate_when_file_changes() {
        let ws = tempfile::tempdir().unwrap();
        let dmi_path = ws.path().join("icons/mutable.dmi");
        std::fs::create_dir_all(dmi_path.parent().unwrap()).unwrap();

        let make_solid = |color: [u8; 4], state_name: &str| {
            let mut rgba = Vec::with_capacity(32 * 32 * 4);
            for _ in 0..(32 * 32) {
                rgba.extend_from_slice(&color);
            }
            write_dmi_bytes(
                32,
                32,
                &[DmiStateDto {
                    name: state_name.to_owned(),
                    dirs: 1,
                    frames: 1,
                    delays: vec![1.0],
                    rewind: false,
                    loop_count: 0,
                    movement: false,
                    hotspot: None,
                    first_slot: 0,
                }],
                &rgba,
                32,
                32,
            )
            .unwrap()
        };

        std::fs::write(&dmi_path, make_solid([200, 10, 10, 255], "tile")).unwrap();
        let b1: DmiBundleResponse = serde_json::from_slice(
            &dispatch_http(
                "GET",
                "/api/v1/atelier/dmi/bundle",
                "path=icons/mutable.dmi",
                b"",
                ws.path(),
            )
            .unwrap()
            .body,
        )
        .unwrap();
        assert_eq!(b1.meta.states[0].name, "tile");

        let resolve_body = serde_json::to_vec(&serde_json::json!({
            "items": [{ "icon": "icons/mutable.dmi", "state": "tile" }]
        }))
        .unwrap();
        let r1: SpriteResolveResponse = serde_json::from_slice(
            &dispatch_http("POST", "/api/v1/atelier/sprite/resolve", "", &resolve_body, ws.path())
                .unwrap()
                .body,
        )
        .unwrap();
        let p1 = lodepng::decode32(base64::decode(r1.items[0].png_base64.as_deref().unwrap()).unwrap())
            .unwrap();
        assert_eq!(p1.buffer[0], RGBA::new(200, 10, 10, 255));

        // Overwrite with a 2-state DMI (different byte length and pixels guarantee stamp change).
        let mut rgba2 = Vec::with_capacity(64 * 32 * 4);
        for y in 0..32 {
            for x in 0..64 {
                if x < 32 {
                    rgba2.extend_from_slice(&[10, 220, 40, 255]);
                } else {
                    rgba2.extend_from_slice(&[x as u8, y as u8, 99, 255]);
                }
            }
        }
        let dmi2 = write_dmi_bytes(
            32,
            32,
            &[
                DmiStateDto {
                    name: "tile".to_owned(),
                    dirs: 1,
                    frames: 1,
                    delays: vec![1.0],
                    rewind: false,
                    loop_count: 0,
                    movement: false,
                    hotspot: None,
                    first_slot: 0,
                },
                DmiStateDto {
                    name: "tile_alt".to_owned(),
                    dirs: 1,
                    frames: 1,
                    delays: vec![1.0],
                    rewind: false,
                    loop_count: 0,
                    movement: false,
                    hotspot: None,
                    first_slot: 1,
                },
            ],
            &rgba2,
            64,
            32,
        )
        .unwrap();
        std::fs::write(&dmi_path, dmi2).unwrap();

        let b2: DmiBundleResponse = serde_json::from_slice(
            &dispatch_http(
                "GET",
                "/api/v1/atelier/dmi/bundle",
                "path=icons/mutable.dmi",
                b"",
                ws.path(),
            )
            .unwrap()
            .body,
        )
        .unwrap();
        assert_eq!(b2.meta.states.len(), 2);

        let r2: SpriteResolveResponse = serde_json::from_slice(
            &dispatch_http("POST", "/api/v1/atelier/sprite/resolve", "", &resolve_body, ws.path())
                .unwrap()
                .body,
        )
        .unwrap();
        let p2 = lodepng::decode32(base64::decode(r2.items[0].png_base64.as_deref().unwrap()).unwrap())
            .unwrap();
        assert_eq!(p2.buffer[0], RGBA::new(10, 220, 40, 255));
    }
}
