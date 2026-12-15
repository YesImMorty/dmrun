//! Native Rust DMM (standard + TGM) parser, minimap renderer, tile inspector, and prefab search.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use anyhow::{ensure, Context, Result};
use lodepng::RGBA;
use serde::{Deserialize, Serialize};

use crate::base64;
use crate::dmi_codec::encode_rgba_png;
use crate::FileEntry;

pub(crate) const MAX_DMM_BYTES: usize = 64 << 20;

/// Single variable override on a DMM prefab (e.g. `dir = 4`, `name = "Airlock"`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct DmmVarDto {
    pub key: String,
    pub value: String,
}

/// Ordered prefab entry inside a DMM tile definition.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct DmmPrefabDto {
    pub path: String,
    pub kind: String,
    pub vars: Vec<DmmVarDto>,
}

/// Parsed representation of a Standard or TGM `.dmm` map file.
#[derive(Debug, Clone)]
pub struct ParsedDmm {
    pub dict: HashMap<String, Vec<DmmPrefabDto>>,
    pub blocks: Vec<((i32, i32, i32), Vec<String>)>,
    pub keylen: usize,
}

/// Color-coded legend entry for the generated minimap PNG.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MinimapLegendItem {
    pub id: String,
    pub label: String,
    pub color: String,
    pub count: usize,
}

/// High-level map dimensions, entity counts, and color-coded minimap PNG.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmmSummaryResponse {
    pub path: String,
    pub z_level: i32,
    pub width: u32,
    pub height: u32,
    pub z_levels: Vec<i32>,
    pub total_keys: usize,
    pub areas: usize,
    pub unique_areas: usize,
    pub turfs: usize,
    pub objs: usize,
    pub mobs: usize,
    pub minimap_width: u32,
    pub minimap_height: u32,
    pub scale: u32,
    pub minimap_png_base64: String,
    /// Optional one-based world coordinate for opening the first editing window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_center: Option<[u32; 2]>,
    pub legend: Vec<MinimapLegendItem>,
}

/// Detailed prefab stack at a single `(x, y, z)` map coordinate.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmmTileResponse {
    pub path: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub key: Option<String>,
    pub prefabs: Vec<DmmPrefabDto>,
}

/// Single search hit locating a prefab path at `(x, y, z)`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmmSearchMatch {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub path: String,
    pub kind: String,
    pub key: String,
}

/// Search response across all placed prefabs in a `.dmm` file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmmSearchResponse {
    pub path: String,
    pub query: String,
    pub total_matches: usize,
    pub truncated: bool,
    pub matches: Vec<DmmSearchMatch>,
}

/// Station map preset discovered from `_maps/*.json` or `maps/*.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmmStationPreset {
    pub name: String,
    pub json_path: String,
    pub files: Vec<String>,
    pub z_levels_hint: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub z_names: Vec<String>,
}

/// Response payload for `GET /api/v1/atelier/dmm/stations`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmmStationsResponse {
    pub stations: Vec<DmmStationPreset>,
}

/// List `.dmm` files in the workspace matching an optional case-insensitive substring query.
pub fn list_dmm_files(workspace_root: &Path, query: Option<&str>) -> Vec<FileEntry> {
    crate::list_files_by_ext(workspace_root, "dmm", query, 1000)
}

const MAX_STATION_JSON_ENTRIES: usize = 512;
const MAX_STATION_JSON_BYTES: u64 = 1 << 20;
const MAX_STATION_MAP_FILES: usize = 32;

fn has_unsafe_rel_component(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.contains('\0') || trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    let normalized = trimmed.replace('\\', "/");
    normalized.split('/').any(|seg| seg == "..")
}

fn join_rel_parts(parts: &[&str]) -> String {
    parts
        .iter()
        .copied()
        .map(|s| s.trim().trim_matches('/'))
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

fn resolve_station_dmm_file(
    workspace_root: &Path,
    base_dir: &str,
    map_path: &str,
    raw_file: &str,
) -> Option<String> {
    let clean_file = raw_file.trim().replace('\\', "/");
    if clean_file.is_empty() || has_unsafe_rel_component(&clean_file) {
        return None;
    }
    if !Path::new(&clean_file)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dmm"))
    {
        return None;
    }

    let clean_map_path = map_path.trim().replace('\\', "/");
    if !clean_map_path.is_empty() && has_unsafe_rel_component(&clean_map_path) {
        return None;
    }
    let trimmed_mp = clean_map_path.trim_matches('/');

    let primary = if trimmed_mp.is_empty() {
        join_rel_parts(&[base_dir, &clean_file])
    } else if trimmed_mp == base_dir || trimmed_mp.starts_with(&format!("{base_dir}/")) {
        join_rel_parts(&[trimmed_mp, &clean_file])
    } else {
        join_rel_parts(&[base_dir, trimmed_mp, &clean_file])
    };

    let check_candidate = |rel: &str| -> std::result::Result<bool, ()> {
        match crate::resolve_sandboxed_path(workspace_root, rel) {
            Ok(full) => Ok(full.is_file()
                && full
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("dmm"))),
            Err(_) => Err(()),
        }
    };

    match check_candidate(&primary) {
        Ok(true) => return Some(primary),
        Err(()) => return None,
        Ok(false) => {}
    }

    // Secondary convenience check when `map_path` omits `map_files/` under `_maps/`.
    if !trimmed_mp.is_empty()
        && !trimmed_mp.starts_with("map_files/")
        && trimmed_mp != "map_files"
        && trimmed_mp != base_dir
        && !trimmed_mp.starts_with(&format!("{base_dir}/"))
    {
        let fallback = join_rel_parts(&[base_dir, "map_files", trimmed_mp, &clean_file]);
        if let Ok(true) = check_candidate(&fallback) {
            return Some(fallback);
        }
    }

    None
}

/// Discover SS13/TGStation-style station map config JSON presets under `_maps/*.json` and `maps/*.json`.
pub fn list_dmm_stations(workspace_root: &Path) -> DmmStationsResponse {
    if std::fs::canonicalize(workspace_root).is_err() {
        return DmmStationsResponse {
            stations: Vec::new(),
        };
    }

    let mut stations = Vec::new();

    for base_dir in ["_maps", "maps"] {
        let Ok(dir_full) = crate::resolve_sandboxed_path(workspace_root, base_dir) else {
            continue;
        };
        if !dir_full.is_dir() {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir_full) else {
            continue;
        };

        for (seen, entry) in rd.flatten().enumerate() {
            if seen >= MAX_STATION_JSON_ENTRIES {
                break;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_file() {
                continue;
            }
            let file_name_os = entry.file_name();
            let Some(file_name) = file_name_os.to_str() else {
                continue;
            };
            let is_json = Path::new(file_name)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
            if !is_json {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.len() > MAX_STATION_JSON_BYTES {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };

            let raw_files: Vec<&str> = match obj.get("map_file") {
                Some(serde_json::Value::String(s)) => {
                    let s = s.trim();
                    if s.is_empty() {
                        continue;
                    }
                    vec![s]
                }
                Some(serde_json::Value::Array(arr)) => {
                    if arr.is_empty() || arr.len() > MAX_STATION_MAP_FILES {
                        continue;
                    }
                    let mut out = Vec::with_capacity(arr.len());
                    let mut valid = true;
                    for item in arr {
                        match item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            Some(s) => out.push(s),
                            None => {
                                valid = false;
                                break;
                            }
                        }
                    }
                    if !valid {
                        continue;
                    }
                    out
                }
                _ => continue,
            };

            let map_path = obj
                .get("map_path")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !map_path.trim().is_empty() && has_unsafe_rel_component(map_path) {
                continue;
            }

            let mut resolved_files = Vec::with_capacity(raw_files.len());
            let mut all_valid = true;
            for raw_file in &raw_files {
                match resolve_station_dmm_file(workspace_root, base_dir, map_path, raw_file) {
                    Some(rel) => resolved_files.push(rel),
                    None => {
                        all_valid = false;
                        break;
                    }
                }
            }
            if !all_valid || resolved_files.is_empty() {
                continue;
            }

            let fallback_name = Path::new(file_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(file_name);
            let name = obj
                .get("map_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback_name)
                .to_owned();

            let mut trait_count = 0usize;
            let mut z_names = Vec::new();
            if let Some(traits) = obj.get("traits").and_then(|v| v.as_array()) {
                trait_count = traits.len();
                let mut any_named = false;
                let mut candidate_names = Vec::with_capacity(traits.len());
                for (idx, tr_val) in traits.iter().enumerate() {
                    let t_name = tr_val
                        .as_object()
                        .and_then(|m| {
                            m.get("Name")
                                .or_else(|| m.get("name"))
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                        });
                    if let Some(n) = t_name {
                        any_named = true;
                        candidate_names.push(n.to_owned());
                    } else {
                        candidate_names.push(format!("Z{}", idx + 1));
                    }
                }
                if any_named {
                    z_names = candidate_names;
                }
            }

            let z_levels_hint = trait_count.max(resolved_files.len()).max(1);
            stations.push(DmmStationPreset {
                name,
                json_path: format!("{base_dir}/{file_name}"),
                files: resolved_files,
                z_levels_hint,
                z_names,
            });
        }
    }

    stations.sort_by(|a, b| {
        (a.name.to_ascii_lowercase(), a.json_path.as_str())
            .cmp(&(b.name.to_ascii_lowercase(), b.json_path.as_str()))
    });

    DmmStationsResponse { stations }
}

/// Read and parse a Standard or TGM `.dmm` file from disk.
pub fn parse_dmm_file(path: &Path) -> Result<ParsedDmm> {
    let meta = std::fs::metadata(path)
        .with_context(|| format!("failed to stat DMM file '{}'", path.display()))?;
    ensure!(
        meta.len() <= MAX_DMM_BYTES as u64,
        "DMM file '{}' exceeds {} MiB limit",
        path.display(),
        MAX_DMM_BYTES >> 20
    );
    let src = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read DMM file '{}'", path.display()))?;
    parse_dmm_str(&src)
}

/// Parse Standard and TGM `.dmm` source text into dictionary entries and coordinate blocks.
pub fn parse_dmm_str(src: &str) -> Result<ParsedDmm> {
    let b = src.as_bytes();
    let mut i = 0usize;
    let mut dict: HashMap<String, Vec<DmmPrefabDto>> = HashMap::new();
    let mut blocks: Vec<((i32, i32, i32), Vec<String>)> = Vec::new();
    let mut keylen = 0usize;

    let read_quoted = |i: &mut usize, quote: u8| -> String {
        *i += 1;
        let start = *i;
        while *i < b.len() && b[*i] != quote {
            if b[*i] == b'\\' && *i + 1 < b.len() {
                *i += 1;
            }
            *i += 1;
        }
        let s = String::from_utf8_lossy(&b[start..(*i).min(b.len())]).into_owned();
        if *i < b.len() {
            *i += 1;
        }
        s
    };

    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
            }
            b'"' => {
                let key = read_quoted(&mut i, b'"');
                if !key.is_empty() {
                    keylen = key.len();
                }
                while i < b.len() && b[i] != b'(' {
                    i += 1;
                }
                if i >= b.len() {
                    break;
                }
                i += 1; // skip '('

                let mut prefabs = Vec::new();
                loop {
                    while i < b.len() {
                        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
                            while i < b.len() && b[i] != b'\n' {
                                i += 1;
                            }
                            continue;
                        }
                        if (b[i] as char).is_whitespace() || b[i] == b',' {
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    if i >= b.len() || b[i] == b')' {
                        if i < b.len() {
                            i += 1;
                        }
                        break;
                    }

                    let start = i;
                    while i < b.len()
                        && !matches!(b[i], b'{' | b',' | b')')
                        && !(b[i] as char).is_whitespace()
                    {
                        i += 1;
                    }
                    let path = String::from_utf8_lossy(&b[start..i]).into_owned();
                    let mut raw_vars = Vec::new();

                    while i < b.len() && (b[i] as char).is_whitespace() {
                        i += 1;
                    }
                    if b.get(i) == Some(&b'{') {
                        i += 1; // skip '{'
                        let mut cur = String::new();
                        let mut paren_depth = 0usize;
                        while i < b.len() {
                            if b[i] == b'}' && paren_depth == 0 {
                                break;
                            }
                            match b[i] {
                                b'"' | b'\'' => {
                                    let q = b[i];
                                    let s0 = i;
                                    let _ = read_quoted(&mut i, q);
                                    cur.push_str(&String::from_utf8_lossy(&b[s0..i.min(b.len())]));
                                    continue;
                                }
                                b'(' => {
                                    paren_depth += 1;
                                    cur.push('(');
                                }
                                b')' => {
                                    paren_depth = paren_depth.saturating_sub(1);
                                    cur.push(')');
                                }
                                b';' if paren_depth == 0 => {
                                    raw_vars.push(std::mem::take(&mut cur));
                                }
                                _ => {
                                    cur.push(b[i] as char);
                                }
                            }
                            i += 1;
                        }
                        if !cur.trim().is_empty() {
                            raw_vars.push(cur);
                        }
                        if i < b.len() && b[i] == b'}' {
                            i += 1;
                        }
                    }

                    let vars = raw_vars
                        .into_iter()
                        .filter_map(|entry| {
                            let (k, v) = entry.split_once('=')?;
                            let key = k.trim();
                            if key.is_empty() {
                                return None;
                            }
                            Some(DmmVarDto {
                                key: key.to_owned(),
                                value: v.trim().to_owned(),
                            })
                        })
                        .collect();

                    if !path.is_empty() {
                        let kind = classify_prefab_kind(&path).to_owned();
                        prefabs.push(DmmPrefabDto { path, kind, vars });
                    }
                }
                dict.insert(key, prefabs);
            }
            b'(' => {
                let start = i + 1;
                while i < b.len() && b[i] != b')' {
                    i += 1;
                }
                let coords: Vec<i32> = String::from_utf8_lossy(&b[start..i.min(b.len())])
                    .split(',')
                    .filter_map(|s| s.trim().parse().ok())
                    .collect();
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                if i >= b.len() {
                    break;
                }
                i += 1; // skip opening '"'
                let body_start = i;
                while i + 1 < b.len() && !(b[i] == b'"' && b[i + 1] == b'}') {
                    i += 1;
                }
                let body = String::from_utf8_lossy(&b[body_start..i.min(b.len())]).into_owned();
                i = (i + 2).min(b.len());
                let rows: Vec<String> = body
                    .lines()
                    .map(|l| l.trim().to_owned())
                    .filter(|l| !l.is_empty())
                    .collect();
                if coords.len() == 3 {
                    // All of the legacy inspector views add row/column offsets.
                    ensure!(
                        coords[0].checked_add(rows.iter().map(String::len).max().unwrap_or(0) as i32).is_some()
                            && coords[1].checked_add(rows.len() as i32).is_some(),
                        "DMM block coordinates overflow the inspector range"
                    );
                    blocks.push(((coords[0], coords[1], coords[2]), rows));
                }
            }
            _ => i += 1,
        }
    }

    Ok(ParsedDmm {
        dict,
        blocks,
        keylen,
    })
}

/// Summarize a `.dmm` map and render a color-coded minimap PNG for `z_level`.
pub fn summarize_dmm(
    workspace_root: &Path,
    rel_path: &str,
    z_level: i32,
) -> Result<DmmSummaryResponse> {
    let full_path = crate::resolve_sandboxed_path(workspace_root, rel_path)?;
    let dmm = parse_dmm_file(&full_path)?;
    summarize_parsed_dmm(&dmm, rel_path, z_level)
}

/// Summarize an already-parsed DMM and render its minimap PNG.
pub fn summarize_parsed_dmm(
    dmm: &ParsedDmm,
    rel_path: &str,
    requested_z: i32,
) -> Result<DmmSummaryResponse> {
    let keylen = dmm.keylen.max(1);
    let mut z_set = BTreeSet::new();
    let mut max_x = 0i32;
    let mut max_y = 0i32;

    for &((x0, y0, z0), ref rows) in &dmm.blocks {
        z_set.insert(z0);
        let n = rows.len() as i32;
        if n > 0 {
            max_y = max_y.max(y0 + n - 1);
        }
        for row in rows {
            let cols = (row.len() / keylen) as i32;
            if cols > 0 {
                max_x = max_x.max(x0 + cols - 1);
            }
        }
    }

    let z_levels: Vec<i32> = z_set.into_iter().collect();
    let active_z = if requested_z <= 0 {
        z_levels.first().copied().unwrap_or(1)
    } else {
        requested_z
    };
    let width = max_x.max(1) as u32;
    let height = max_y.max(1) as u32;
    ensure!(
        width <= 4096 && height <= 4096,
        "DMM dimensions {width}x{height} exceed minimap safety limit"
    );

    // Precompute tile classification and entity counts per dictionary key.
    let mut key_classes: HashMap<&str, TileClass> = HashMap::with_capacity(dmm.dict.len());
    let mut key_counts: HashMap<&str, (usize, usize, usize, usize)> =
        HashMap::with_capacity(dmm.dict.len());
    for (k, prefabs) in &dmm.dict {
        key_classes.insert(k.as_str(), classify_tile(prefabs));
        let mut a = 0usize;
        let mut t = 0usize;
        let mut o = 0usize;
        let mut m = 0usize;
        for p in prefabs {
            match p.kind.as_str() {
                "area" => a += 1,
                "turf" => t += 1,
                "obj" => o += 1,
                "mob" => m += 1,
                _ => {}
            }
        }
        key_counts.insert(k.as_str(), (a, t, o, m));
    }

    // Build tile class grid for `active_z` and compute map-wide counts.
    let mut grid = vec![TileClass::Space; (width as usize) * (height as usize)];
    let mut areas = 0usize;
    let mut turfs = 0usize;
    let mut objs = 0usize;
    let mut mobs = 0usize;
    let mut unique_areas = BTreeSet::new();

    for &((x0, y0, z0), ref rows) in &dmm.blocks {
        let n = rows.len() as i32;
        for (r, row) in rows.iter().enumerate() {
            let cols = row.len() / keylen;
            for c in 0..cols {
                let Some(key) = row.get(c * keylen..(c + 1) * keylen) else {
                    continue;
                };
                if let Some(&(a, t, o, m)) = key_counts.get(key) {
                    areas += a;
                    turfs += t;
                    objs += o;
                    mobs += m;
                }
                if let Some(prefabs) = dmm.dict.get(key) {
                    for p in prefabs {
                        if p.kind == "area" {
                            unique_areas.insert(p.path.as_str());
                        }
                    }
                }
                if z0 == active_z {
                    let x = x0 + c as i32;
                    let y = y0 + (n - 1 - r as i32);
                    if x >= 1 && x <= width as i32 && y >= 1 && y <= height as i32 {
                        let gx = (x - 1) as usize;
                        // BYOND y=1 is south (bottom), y=height is north (top).
                        let gy = (height as i32 - y) as usize;
                        let class = key_classes.get(key).copied().unwrap_or(TileClass::Space);
                        grid[gy * (width as usize) + gx] = class;
                    }
                }
            }
        }
    }

    // Count minimap tiles per semantic class for the legend.
    let mut class_counts = [0usize; TileClass::ALL.len()];
    for &cls in &grid {
        class_counts[cls as usize] += 1;
    }

    // Render crisp minimap PNG: 2x2 per tile for compact maps (<= 128), 1x1 for full stations.
    let scale = if width.max(height) <= 128 { 2u32 } else { 1u32 };
    let minimap_width = width * scale;
    let minimap_height = height * scale;
    let mut pixels =
        vec![TileClass::Space.rgba(); (minimap_width as usize) * (minimap_height as usize)];

    for ty in 0..height as usize {
        for tx in 0..width as usize {
            let rgba = grid[ty * (width as usize) + tx].rgba();
            for sy in 0..scale as usize {
                let py = ty * (scale as usize) + sy;
                let row_start = py * (minimap_width as usize) + tx * (scale as usize);
                for sx in 0..scale as usize {
                    pixels[row_start + sx] = rgba;
                }
            }
        }
    }

    let png = encode_rgba_png(&pixels, minimap_width, minimap_height)?;
    let legend = TileClass::ALL
        .iter()
        .map(|&cls| MinimapLegendItem {
            id: cls.id().to_owned(),
            label: cls.label().to_owned(),
            color: cls.hex().to_owned(),
            count: class_counts[cls as usize],
        })
        .collect();

    Ok(DmmSummaryResponse {
        path: rel_path.to_owned(),
        z_level: active_z,
        width,
        height,
        z_levels,
        total_keys: dmm.dict.len(),
        areas,
        unique_areas: unique_areas.len(),
        turfs,
        objs,
        mobs,
        minimap_width,
        minimap_height,
        scale,
        minimap_png_base64: base64::encode(&png),
        suggested_center: editing_center(&grid, width as usize, height as usize),
        legend,
    })
}

/// Inspect the exact key and ordered prefab stack at `(x, y, z)`.
pub fn inspect_dmm_tile(
    workspace_root: &Path,
    rel_path: &str,
    x: i32,
    y: i32,
    z: i32,
) -> Result<DmmTileResponse> {
    let full_path = crate::resolve_sandboxed_path(workspace_root, rel_path)?;
    let dmm = parse_dmm_file(&full_path)?;
    inspect_parsed_tile(&dmm, rel_path, x, y, z)
}

/// Inspect a tile in an already-parsed DMM.
pub fn inspect_parsed_tile(
    dmm: &ParsedDmm,
    rel_path: &str,
    x: i32,
    y: i32,
    z: i32,
) -> Result<DmmTileResponse> {
    let keylen = dmm.keylen.max(1);
    let mut found_key: Option<String> = None;

    for &((x0, y0, z0), ref rows) in &dmm.blocks {
        if z0 != z {
            continue;
        }
        let n = rows.len() as i32;
        if y < y0 || y >= y0 + n {
            continue;
        }
        let r = (y0 + n - 1 - y) as usize;
        let Some(row) = rows.get(r) else {
            continue;
        };
        let cols = (row.len() / keylen) as i32;
        if x < x0 || x >= x0 + cols {
            continue;
        }
        let c = (x - x0) as usize;
        if let Some(key) = row.get(c * keylen..(c + 1) * keylen) {
            found_key = Some(key.to_owned());
        }
    }

    let prefabs = found_key
        .as_deref()
        .and_then(|k| dmm.dict.get(k))
        .cloned()
        .unwrap_or_default();

    Ok(DmmTileResponse {
        path: rel_path.to_owned(),
        x,
        y,
        z,
        key: found_key,
        prefabs,
    })
}

/// Case-insensitive substring search over all placed prefab paths in a `.dmm` map.
pub fn search_dmm(
    workspace_root: &Path,
    rel_path: &str,
    query: &str,
    limit: usize,
) -> Result<DmmSearchResponse> {
    let full_path = crate::resolve_sandboxed_path(workspace_root, rel_path)?;
    let dmm = parse_dmm_file(&full_path)?;
    search_parsed_dmm(&dmm, rel_path, query, limit)
}

/// Search an already-parsed DMM by pre-filtering matching dictionary keys.
pub fn search_parsed_dmm(
    dmm: &ParsedDmm,
    rel_path: &str,
    query: &str,
    limit: usize,
) -> Result<DmmSearchResponse> {
    let needle = query.trim().to_ascii_lowercase();
    ensure!(!needle.is_empty(), "search query must not be empty");
    let effective_limit = if limit == 0 { 200 } else { limit.min(5000) };

    // Pre-filter dictionary keys once for O(dict) string matching instead of O(grid).
    let mut matching_keys: HashMap<&str, Vec<&DmmPrefabDto>> = HashMap::new();
    for (k, prefabs) in &dmm.dict {
        let hits: Vec<&DmmPrefabDto> = prefabs
            .iter()
            .filter(|p| p.path.to_ascii_lowercase().contains(&needle))
            .collect();
        if !hits.is_empty() {
            matching_keys.insert(k.as_str(), hits);
        }
    }

    let keylen = dmm.keylen.max(1);
    let mut all_matches = Vec::new();
    let mut total_matches = 0usize;

    for &((x0, y0, z0), ref rows) in &dmm.blocks {
        let n = rows.len() as i32;
        for (r, row) in rows.iter().enumerate() {
            let cols = row.len() / keylen;
            for c in 0..cols {
                let Some(key) = row.get(c * keylen..(c + 1) * keylen) else {
                    continue;
                };
                let Some(hits) = matching_keys.get(key) else {
                    continue;
                };
                let x = x0 + c as i32;
                let y = y0 + (n - 1 - r as i32);
                for prefab in hits {
                    total_matches += 1;
                    if all_matches.len() < effective_limit {
                        all_matches.push(DmmSearchMatch {
                            x,
                            y,
                            z: z0,
                            path: prefab.path.clone(),
                            kind: prefab.kind.clone(),
                            key: key.to_owned(),
                        });
                    }
                }
            }
        }
    }

    all_matches.sort_by(|a, b| (a.z, a.y, a.x, &a.path).cmp(&(b.z, b.y, b.x, &b.path)));
    let truncated = total_matches > all_matches.len();

    Ok(DmmSearchResponse {
        path: rel_path.to_owned(),
        query: query.to_owned(),
        total_matches,
        truncated,
        matches: all_matches,
    })
}

pub(crate) fn classify_prefab_kind(path: &str) -> &'static str {
    if path == "/area" || path.starts_with("/area/") {
        "area"
    } else if path == "/turf" || path.starts_with("/turf/") {
        "turf"
    } else if path == "/obj" || path.starts_with("/obj/") {
        "obj"
    } else if path == "/mob" || path.starts_with("/mob/") {
        "mob"
    } else {
        "other"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum TileClass {
    Space = 0,
    Floor = 1,
    Wall = 2,
    ReinforcedWall = 3,
    Window = 4,
    Airlock = 5,
    Machinery = 6,
    Pipe = 7,
    Mob = 8,
}

impl TileClass {
    const ALL: [TileClass; 9] = [
        TileClass::Space,
        TileClass::Floor,
        TileClass::Wall,
        TileClass::ReinforcedWall,
        TileClass::Window,
        TileClass::Airlock,
        TileClass::Machinery,
        TileClass::Pipe,
        TileClass::Mob,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Space => "space",
            Self::Floor => "floor",
            Self::Wall => "wall",
            Self::ReinforcedWall => "rwall",
            Self::Window => "window",
            Self::Airlock => "airlock",
            Self::Machinery => "machinery",
            Self::Pipe => "pipe",
            Self::Mob => "mob",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Space => "Space / Open",
            Self::Floor => "Floor / Plating",
            Self::Wall => "Closed Wall",
            Self::ReinforcedWall => "Reinforced Wall",
            Self::Window => "Window / Grille",
            Self::Airlock => "Airlock / Door",
            Self::Machinery => "Machinery / Computer",
            Self::Pipe => "Pipe / Cable",
            Self::Mob => "Mob",
        }
    }

    fn hex(self) -> &'static str {
        match self {
            Self::Space => "#0B0F18",
            Self::Floor => "#2B3445",
            Self::Wall => "#8B9BB4",
            Self::ReinforcedWall => "#C4D1E4",
            Self::Window => "#38BDF8",
            Self::Airlock => "#F59E0B",
            Self::Machinery => "#10B981",
            Self::Pipe => "#F43F5E",
            Self::Mob => "#A855F7",
        }
    }

    fn rgba(self) -> RGBA {
        match self {
            Self::Space => RGBA::new(0x0B, 0x0F, 0x18, 255),
            Self::Floor => RGBA::new(0x2B, 0x34, 0x45, 255),
            Self::Wall => RGBA::new(0x8B, 0x9B, 0xB4, 255),
            Self::ReinforcedWall => RGBA::new(0xC4, 0xD1, 0xE4, 255),
            Self::Window => RGBA::new(0x38, 0xBD, 0xF8, 255),
            Self::Airlock => RGBA::new(0xF5, 0x9E, 0x0B, 255),
            Self::Machinery => RGBA::new(0x10, 0xB9, 0x81, 255),
            Self::Pipe => RGBA::new(0xF4, 0x3F, 0x5E, 255),
            Self::Mob => RGBA::new(0xA8, 0x55, 0xF7, 255),
        }
    }
}

// Many maps have a void between several stations. Find a populated 35 × 23
// window with a rolling sum in O(tiles) time and O(width) extra space. This
// hint is for framing the minimap, never a spawn or collision decision.
fn editing_center(grid: &[TileClass], width: usize, height: usize) -> Option<[u32; 2]> {
    let (cols, rows) = (width.min(35), height.min(23));
    let weight = |tile: TileClass| match tile {
        TileClass::Space => 0u32,
        TileClass::Wall | TileClass::ReinforcedWall | TileClass::Window => 1,
        TileClass::Floor | TileClass::Pipe => 2,
        TileClass::Airlock | TileClass::Machinery | TileClass::Mob => 3,
    };
    let mut sums = vec![0u32; width];
    let mut best = (0, usize::MAX);
    let mut center = None;
    for y in 0..height {
        let mut sum = 0;
        for x in 0..width {
            sums[x] += weight(grid[y * width + x]);
            if y >= rows {
                sums[x] -= weight(grid[(y - rows) * width + x]);
            }
            sum += sums[x];
            if x >= cols {
                sum -= sums[x - cols];
            }
            if x + 1 < cols || y + 1 < rows || sum == 0 || sum < best.0 {
                continue;
            }
            let left = x + 1 - cols;
            let bottom = height - 1 - y;
            let dx = (2 * left + cols).abs_diff(width);
            let dy = (2 * bottom + rows).abs_diff(height);
            let distance = dx * dx + dy * dy;
            if sum > best.0 || distance < best.1 {
                best = (sum, distance);
                center = Some([(left + cols / 2 + 1) as u32, (bottom + rows / 2 + 1) as u32]);
            }
        }
    }
    center
}

fn classify_tile(prefabs: &[DmmPrefabDto]) -> TileClass {
    let mut has_airlock = false;
    let mut has_window = false;
    let mut has_rwall = false;
    let mut has_wall = false;
    let mut has_mob = false;
    let mut has_machinery = false;
    let mut has_pipe = false;
    let mut has_floor = false;

    for p in prefabs {
        let lower = p.path.to_ascii_lowercase();
        match p.kind.as_str() {
            "turf" => {
                if lower.contains("/space")
                    || lower.ends_with("/space")
                    || lower.contains("template_noop")
                    || lower.contains("baseturf")
                {
                    // Space / open void.
                } else if lower.contains("/closed") || lower.contains("/wall") {
                    if lower.contains("r_wall")
                        || lower.contains("rwall")
                        || lower.contains("reinforced")
                        || lower.contains("indestructible")
                        || lower.contains("vault")
                    {
                        has_rwall = true;
                    } else {
                        has_wall = true;
                    }
                } else {
                    has_floor = true;
                }
            }
            "obj" => {
                if lower.contains("airlock")
                    || lower.contains("/door")
                    || lower.contains("firelock")
                    || lower.contains("poddoor")
                    || lower.contains("blast")
                {
                    has_airlock = true;
                } else if lower.contains("window") || lower.contains("grille") {
                    has_window = true;
                } else if lower.contains("atmospherics")
                    || lower.contains("pipe")
                    || lower.contains("disposal")
                    || lower.contains("cable")
                {
                    has_pipe = true;
                } else if lower.contains("/machinery")
                    || lower.contains("computer")
                    || lower.contains("console")
                    || lower.contains("vending")
                    || lower.contains("apc")
                    || lower.contains("smes")
                {
                    has_machinery = true;
                }
            }
            "mob" => {
                has_mob = true;
            }
            _ => {}
        }
    }

    if has_airlock {
        TileClass::Airlock
    } else if has_window {
        TileClass::Window
    } else if has_rwall {
        TileClass::ReinforcedWall
    } else if has_wall {
        TileClass::Wall
    } else if has_mob {
        TileClass::Mob
    } else if has_machinery {
        TileClass::Machinery
    } else if has_pipe {
        TileClass::Pipe
    } else if has_floor {
        TileClass::Floor
    } else {
        TileClass::Space
    }
}

/// Expose minimap RGB color lookup for test assertions without leaking internal enum details.
#[cfg(test)]
pub(crate) fn class_rgba_hex(id: &str) -> Option<RGBA> {
    TileClass::ALL
        .iter()
        .find(|c| c.id() == id)
        .map(|c| c.rgba())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STANDARD_DMM: &str = r#"// Standard DMM fixture
"aa" = (/turf/open/space, /area/space)
"bb" = (/turf/closed/wall, /area/station/hallway)
"cc" = (/turf/closed/wall/r_wall, /area/station/bridge)
"dd" = (/turf/open/floor/iron, /area/station/hallway)
"ee" = (/obj/machinery/door/airlock{name = "Bridge Airlock"; dir = 4; id_tag = "bridge_1"}, /turf/open/floor/iron, /area/station/bridge)
"ff" = (/obj/structure/window/reinforced, /obj/structure/grille, /turf/open/floor/plating, /area/station/bridge)
"gg" = (/obj/machinery/computer/communications, /turf/open/floor/iron, /area/station/bridge)
"hh" = (/mob/living/simple_animal/pet/dog/corgi{name = "Ian"}, /turf/open/floor/iron, /area/station/bridge)

(1,1,1) = {"
aaaabbbbbbbb
aabbddddffbb
aabbgghheebb
aabbccccbbbb
"}
(1,1,2) = {"
aaaaaaaaaaaa
aaaaddddaaaa
aaaaaaaaaaaa
aaaaaaaaaaaa
"}
"#;

    const TGM_DMM: &str = r#"//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE
"a" = (
/turf/open/space,
/area/space)
"b" = (
/turf/closed/wall,
/area/station/cargo)
"c" = (
/obj/machinery/conveyor{
	dir = 4;
	id = "cargo_belt"
	},
/turf/open/floor/plating,
/area/station/cargo)
"d" = (
/obj/machinery/door/airlock/cargo{
	name = "Cargo Bay";
	dir = 2
	},
/turf/open/floor/iron,
/area/station/cargo)

(1,1,1) = {"
a
b
b
"}
(2,1,1) = {"
b
c
d
"}
(3,1,1) = {"
b
b
a
"}
"#;

    #[test]
    fn first_editing_window_follows_the_station_on_the_requested_level() {
        use TileClass::{Floor, Space};
        assert_eq!(editing_center(&[Space; 6], 3, 2), None);
        assert_eq!(editing_center(&[Floor; 6], 3, 2), Some([2, 2]));
        let mut grid = vec![Space; 101 * 81];
        // Top left in the minimap is north-west in the DM world.
        for y in 0..23 {
            grid[y * 101..y * 101 + 35].fill(Floor);
        }
        assert_eq!(editing_center(&grid, 101, 81), Some([18, 70]));
        grid.reverse();
        assert_eq!(editing_center(&grid, 101, 81), Some([84, 12]));
        grid.fill(Floor);
        assert_eq!(editing_center(&grid, 101, 81), Some([51, 41]));
        let dmm = parse_dmm_str(
            "\"a\" = (/turf/open/floor,/area)\n\"b\" = (/turf/open/space,/area)\n\n(1,1,3) = {\"\na\n\"}\n(1,1,7) = {\"\nb\n\"}\n",
        )
        .unwrap();
        let first = summarize_parsed_dmm(&dmm, "test.dmm", 0).unwrap();
        assert_eq!(first.z_level, 3);
        assert_eq!(first.suggested_center, Some([1, 1]));
        let other = summarize_parsed_dmm(&dmm, "test.dmm", 7).unwrap();
        assert_eq!(other.suggested_center, None);
    }

    #[test]
    fn standard_dmm_summary_minimap_tile_and_search() {
        let dir = tempfile::tempdir().unwrap();
        let map_rel = "_maps/test_station.dmm";
        let map_path = dir.path().join(map_rel);
        std::fs::create_dir_all(map_path.parent().unwrap()).unwrap();
        std::fs::write(&map_path, STANDARD_DMM).unwrap();

        let listed = list_dmm_files(dir.path(), Some("station"));
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, map_rel);

        let summary = summarize_dmm(dir.path(), map_rel, 1).unwrap();
        assert_eq!(summary.width, 6);
        assert_eq!(summary.height, 4);
        assert_eq!(summary.z_levels, vec![1, 2]);
        assert_eq!(summary.total_keys, 8);
        assert_eq!(summary.unique_areas, 3);
        assert!(summary.turfs >= 24);
        assert!(summary.objs >= 4);
        assert_eq!(summary.mobs, 1);

        // Decode minimap PNG and verify distinct semantic colors and north-up mapping.
        let png = base64::decode(&summary.minimap_png_base64).unwrap();
        let bmp = lodepng::decode32(&png).unwrap();
        assert_eq!(bmp.width, summary.minimap_width as usize);
        assert_eq!(bmp.height, summary.minimap_height as usize);

        let px_at = |x: u32, y: u32| -> RGBA {
            let gx = (x - 1) * summary.scale;
            let gy = (summary.height - y) * summary.scale;
            bmp.buffer[(gy as usize) * bmp.width + (gx as usize)]
        };

        let space_col = px_at(1, 4); // "aa"
        let wall_col = px_at(3, 4); // "bb"
        let floor_col = px_at(3, 3); // "dd"
        let window_col = px_at(5, 3); // "ff"
        let airlock_col = px_at(5, 2); // "ee"
        let rwall_col = px_at(3, 1); // "cc"
        let comp_col = px_at(3, 2); // "gg"

        assert_eq!(space_col, class_rgba_hex("space").unwrap());
        assert_eq!(wall_col, class_rgba_hex("wall").unwrap());
        assert_eq!(floor_col, class_rgba_hex("floor").unwrap());
        assert_eq!(window_col, class_rgba_hex("window").unwrap());
        assert_eq!(airlock_col, class_rgba_hex("airlock").unwrap());
        assert_eq!(rwall_col, class_rgba_hex("rwall").unwrap());
        assert_eq!(comp_col, class_rgba_hex("machinery").unwrap());
        assert_ne!(wall_col, floor_col);
        assert_ne!(floor_col, space_col);

        // Inspect airlock tile at (5, 2, 1) -> "ee".
        let tile = inspect_dmm_tile(dir.path(), map_rel, 5, 2, 1).unwrap();
        assert_eq!(tile.key.as_deref(), Some("ee"));
        assert_eq!(tile.prefabs.len(), 3);
        assert_eq!(tile.prefabs[0].path, "/obj/machinery/door/airlock");
        assert_eq!(tile.prefabs[0].kind, "obj");
        assert_eq!(
            tile.prefabs[0].vars,
            vec![
                DmmVarDto {
                    key: "name".to_owned(),
                    value: "\"Bridge Airlock\"".to_owned(),
                },
                DmmVarDto {
                    key: "dir".to_owned(),
                    value: "4".to_owned(),
                },
                DmmVarDto {
                    key: "id_tag".to_owned(),
                    value: "\"bridge_1\"".to_owned(),
                },
            ]
        );
        assert_eq!(tile.prefabs[1].kind, "turf");
        assert_eq!(tile.prefabs[2].kind, "area");

        // Search prefabs case-insensitively.
        let search = search_dmm(dir.path(), map_rel, "AIRLOCK", 50).unwrap();
        assert_eq!(search.total_matches, 1);
        assert!(!search.truncated);
        assert_eq!(search.matches[0].x, 5);
        assert_eq!(search.matches[0].y, 2);
        assert_eq!(search.matches[0].z, 1);
        assert_eq!(search.matches[0].path, "/obj/machinery/door/airlock");
    }

    #[test]
    fn tgm_dmm_parses_columns_and_multiline_vars() {
        let dir = tempfile::tempdir().unwrap();
        let map_rel = "_maps/cargo_tgm.dmm";
        let map_path = dir.path().join(map_rel);
        std::fs::create_dir_all(map_path.parent().unwrap()).unwrap();
        std::fs::write(&map_path, TGM_DMM).unwrap();

        let summary = summarize_dmm(dir.path(), map_rel, 1).unwrap();
        assert_eq!(summary.width, 3);
        assert_eq!(summary.height, 3);
        assert_eq!(summary.total_keys, 4);

        // Column x=2 has rows top-to-bottom: b (y=3), c (y=2), d (y=1).
        let belt = inspect_dmm_tile(dir.path(), map_rel, 2, 2, 1).unwrap();
        assert_eq!(belt.key.as_deref(), Some("c"));
        assert_eq!(belt.prefabs[0].path, "/obj/machinery/conveyor");
        assert_eq!(belt.prefabs[0].vars.len(), 2);
        assert_eq!(belt.prefabs[0].vars[0].key, "dir");
        assert_eq!(belt.prefabs[0].vars[0].value, "4");
        assert_eq!(belt.prefabs[0].vars[1].key, "id");
        assert_eq!(belt.prefabs[0].vars[1].value, "\"cargo_belt\"");

        let door = inspect_dmm_tile(dir.path(), map_rel, 2, 1, 1).unwrap();
        assert_eq!(door.key.as_deref(), Some("d"));
        assert_eq!(door.prefabs[0].vars[0].value, "\"Cargo Bay\"");

        let hits = search_dmm(dir.path(), map_rel, "conveyor", 10).unwrap();
        assert_eq!(hits.total_matches, 1);
        assert_eq!((hits.matches[0].x, hits.matches[0].y, hits.matches[0].z), (2, 2, 1));

        // Out-of-bounds tile returns key = None and empty prefabs cleanly.
        let oob = inspect_dmm_tile(dir.path(), map_rel, 99, 99, 1).unwrap();
        assert!(oob.key.is_none());
        assert!(oob.prefabs.is_empty());

        // Search truncation when limit < total matches.
        let wall_hits = search_dmm(dir.path(), map_rel, "wall", 2).unwrap();
        assert!(wall_hits.total_matches > 2);
        assert!(wall_hits.truncated);
        assert_eq!(wall_hits.matches.len(), 2);
    }

    #[test]
    fn real_repo_dmm_fixture_parses_cleanly() {
        let workspace_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let rel = "tests/diff/map_startup.dmm";
        let summary = summarize_dmm(&workspace_root, rel, 1).unwrap();
        assert_eq!((summary.width, summary.height), (2, 1));
        assert_eq!(summary.total_keys, 2);
        let tile = inspect_dmm_tile(&workspace_root, rel, 2, 1, 1).unwrap();
        assert_eq!(tile.key.as_deref(), Some("b"));
        assert!(tile.prefabs.iter().any(|p| p.kind == "mob"));
    }
}
