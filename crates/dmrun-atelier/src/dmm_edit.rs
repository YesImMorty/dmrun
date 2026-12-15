//! Lossless DMM/TGM map reading, editing, atomic saving, and creation endpoints.
//! Every request operates on a strict, non-executing parsed snapshot of the `.dmm`
//! source and splices only validated dictionary definitions and tile keys.
pub(crate) mod syntax;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::dmm_inspector::MAX_DMM_BYTES;
use crate::project_index::ProjectIndexSnapshot;
use crate::{
    error_response, json_error, json_ok, resolve_sandboxed_path, AtelierHttpResponse, DmmPrefabDto,
    DmmVarDto, SandboxViolation,
};
use syntax::{
    is_valid_identifier, path_kind, validate_var_value, Map, MAX_COORD, MAX_KEYS, MAX_KEY_BYTES,
    MAX_STACK,
};

const SIDE: u32 = 128;
const MAX_EDITS: usize = (SIDE * SIDE) as usize;
const FULL_SIDE: u32 = 512;
const FULL_MAX_EDITS: usize = (FULL_SIDE * FULL_SIDE) as usize;
const MAX_CREATE_Z_LEVELS: u32 = 16;
const MAX_MERGE_PATHS: usize = 32;
const MAX_MERGE_Z_LEVELS: usize = 64;

const REGION_BODY_LIMIT: usize = 1024 * 1024;
const EXPORT_BODY_LIMIT: usize = 4 * 1024 * 1024;
const FULL_EDIT_BODY_LIMIT: usize = 16 * 1024 * 1024;

const REGION_DICT_COST_LIMIT: usize = 4 * 1024 * 1024;
const FULL_MAP_DICT_COST_LIMIT: usize = 32 * 1024 * 1024;
const LEGACY_PATCH_COST_LIMIT: usize = 128 * 1024 * 1024;
const FULL_PATCH_COST_LIMIT: usize = 512 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Region {
    path: String,
    x: u32,
    y: u32,
    z: u32,
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct Tiles<'a> {
    #[serde(flatten)]
    region: Region,
    sha256: String,
    keys: Vec<Option<&'a str>>,
    dictionary: BTreeMap<&'a str, &'a [DmmPrefabDto]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapRequest {
    path: String,
    #[serde(default)]
    z: Option<u32>,
    #[serde(default)]
    x: Option<u32>,
    #[serde(default)]
    y: Option<u32>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[derive(Serialize)]
struct FullMapResponse<'a> {
    path: String,
    sha256: String,
    tgm: bool,
    width: u32,
    height: u32,
    z: u32,
    z_levels: Vec<u32>,
    x: u32,
    y: u32,
    keys: Vec<Option<&'a str>>,
    dictionary: BTreeMap<&'a str, &'a [DmmPrefabDto]>,
}

// An absent field means preserve the layer. Explicit JSON null is ambiguous.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Object {
    #[serde(default, deserialize_with = "present")]
    source_index: Option<usize>,
    #[serde(default, deserialize_with = "present")]
    path: Option<String>,
    #[serde(default, deserialize_with = "present")]
    dir: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StackPrefabInput {
    path: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    vars: Vec<DmmVarDto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    // Optional additional destinations for one immutable definition. Applying a
    // room-sized brush must not serialize its whole object stack for every tile.
    #[serde(default, deserialize_with = "present")]
    repeat: Option<Vec<[u32; 3]>>,
    x: u32,
    y: u32,
    z: u32,
    #[serde(default, deserialize_with = "present")]
    key: Option<String>,
    #[serde(default, deserialize_with = "present")]
    turf: Option<String>,
    #[serde(default, deserialize_with = "present")]
    area: Option<String>,
    #[serde(default, deserialize_with = "present")]
    objects: Option<Vec<Object>>,
    #[serde(default, deserialize_with = "present")]
    stack: Option<Vec<StackPrefabInput>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    #[serde(default, deserialize_with = "present")]
    path: Option<String>,
    #[serde(default, deserialize_with = "present")]
    sha256: Option<String>,
    #[serde(default, deserialize_with = "present")]
    width: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    height: Option<u32>,
    edits: Vec<Edit>,
    #[serde(default)]
    prune_unused_keys: Option<bool>,
    #[serde(default)]
    sanitize: Option<bool>,
    #[serde(default)]
    dme: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveRequest {
    path: String,
    sha256: String,
    edits: Vec<Edit>,
    #[serde(default)]
    prune_unused_keys: Option<bool>,
    #[serde(default)]
    sanitize: Option<bool>,
    #[serde(default)]
    dme: Option<String>,
    #[serde(default)]
    create_backup: Option<bool>,
}

#[derive(Serialize)]
struct SaveMapResponse {
    ok: bool,
    path: String,
    sha256: String,
    bytes: usize,
    edited_tiles: usize,
    new_keys: usize,
    pruned_keys: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateMapRequest {
    path: String,
    width: u32,
    height: u32,
    #[serde(default)]
    z_levels: Option<u32>,
    #[serde(default)]
    turf: Option<String>,
    #[serde(default)]
    area: Option<String>,
    #[serde(default)]
    tgm: Option<bool>,
    #[serde(default)]
    overwrite: Option<bool>,
}

#[derive(Serialize)]
struct CreateMapResponse {
    ok: bool,
    path: String,
    sha256: String,
    width: u32,
    height: u32,
    z_levels: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeRequest {
    paths: Vec<String>,
    #[serde(default)]
    save_as: Option<String>,
    #[serde(default)]
    overwrite: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct MergeLayerSource {
    z: u32,
    path: String,
    source_z: u32,
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct OwnedFullMapResponse {
    path: String,
    sha256: String,
    tgm: bool,
    width: u32,
    height: u32,
    z: u32,
    z_levels: Vec<u32>,
    x: u32,
    y: u32,
    keys: Vec<Option<String>>,
    dictionary: BTreeMap<String, Vec<DmmPrefabDto>>,
}

#[derive(Serialize)]
struct MergeResponse {
    width: u32,
    height: u32,
    z_levels: Vec<u32>,
    sources: Vec<MergeLayerSource>,
    first_layer: OwnedFullMapResponse,
    #[serde(skip_serializing_if = "Option::is_none")]
    saved_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveMergedRequest {
    path: String,
    content: String,
    #[serde(default)]
    overwrite: Option<bool>,
    #[serde(default)]
    create_backup: Option<bool>,
}

#[derive(Serialize)]
struct SaveMergedResponse {
    ok: bool,
    path: String,
    sha256: String,
    bytes: usize,
    z_levels: Vec<u32>,
}

struct PatchOptions<'a> {
    prune_unused_keys: bool,
    sanitize_index: Option<&'a ProjectIndexSnapshot>,
    max_cost: usize,
}

impl Default for PatchOptions<'_> {
    fn default() -> Self {
        Self {
            prune_unused_keys: false,
            sanitize_index: None,
            max_cost: LEGACY_PATCH_COST_LIMIT,
        }
    }
}

struct PatchOutput {
    text: String,
    edited_tiles: usize,
    new_keys: usize,
    pruned_keys: usize,
}

fn resolve_dmm_path(root: &Path, path: &str) -> Result<PathBuf> {
    ensure!(
        path.len() <= 2048 && path.trim() == path && !path.chars().any(char::is_control),
        "invalid DMM file name"
    );
    let file = resolve_sandboxed_path(root, path)?;
    let is_map = |p: &Path| {
        p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dmm"))
    };
    ensure!(
        is_map(Path::new(path)) && is_map(&file),
        "expected a .dmm file"
    );
    Ok(file)
}

fn source(root: &Path, path: &str) -> Result<(String, String)> {
    let file = resolve_dmm_path(root, path)?;
    let meta = std::fs::metadata(&file)?;
    ensure!(
        meta.is_file() && meta.len() <= MAX_DMM_BYTES as u64,
        "DMM must be a regular file up to 64 MiB"
    );
    let mut src = String::new();
    std::fs::File::open(file)?
        .take(MAX_DMM_BYTES as u64 + 1)
        .read_to_string(&mut src)?;
    ensure!(src.len() <= MAX_DMM_BYTES, "DMM too large");
    let digest = format!("{:x}", Sha256::digest(src.as_bytes()));
    Ok((src, digest))
}

fn dimensions(width: u32, height: u32, max_side: u32) -> Result<()> {
    ensure!(
        (1..=max_side).contains(&width) && (1..=max_side).contains(&height),
        "dimensions must be 1..{max_side}"
    );
    Ok(())
}

fn region(r: Region, root: &Path) -> Result<AtelierHttpResponse> {
    dimensions(r.width, r.height, SIDE)?;
    ensure!(
        (1..=MAX_COORD).contains(&r.z)
            && (1..=MAX_COORD + 1 - r.width).contains(&r.x)
            && (1..=MAX_COORD + 1 - r.height).contains(&r.y),
        "invalid region coordinates"
    );
    let (src, sha256) = source(root, &r.path)?;
    let map = Map::parse(&src)?;
    let mut dictionary = BTreeMap::new();
    let mut keys = Vec::new();
    let mut cost = 0;
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            let key = map.offset(x, y, r.z).map(|at| map.key(at));
            if let Some(k) = key {
                if let std::collections::btree_map::Entry::Vacant(entry) = dictionary.entry(k) {
                    let def = &map.dict[k];
                    cost += def.cost;
                    ensure!(
                        cost <= REGION_DICT_COST_LIMIT,
                        "region contains too many variables, select a smaller region"
                    );
                    entry.insert(def.stack.as_slice());
                }
            }
            keys.push(key);
        }
    }
    Ok(json_ok(&Tiles {
        region: r,
        sha256,
        keys,
        dictionary,
    }))
}

fn full_map(req: MapRequest, root: &Path) -> Result<AtelierHttpResponse> {
    let (src, sha256) = source(root, &req.path)?;
    let map = Map::parse(&src)?;
    let z_levels = map.z_levels();
    let z = match req.z {
        Some(z) => {
            ensure!((1..=MAX_COORD).contains(&z), "invalid z coordinate");
            z
        }
        None => {
            if z_levels.contains(&1) {
                1
            } else {
                z_levels.first().copied().unwrap_or(1)
            }
        }
    };
    let x = req.x.unwrap_or(1);
    let y = req.y.unwrap_or(1);
    ensure!(
        (1..=MAX_COORD).contains(&x) && (1..=MAX_COORD).contains(&y),
        "invalid map origin coordinates"
    );

    let (default_w, default_h) = match map.bounds_for_z(z) {
        Some((_min_x, max_x, _min_y, max_y)) => (
            max_x.saturating_sub(x - 1).max(1),
            max_y.saturating_sub(y - 1).max(1),
        ),
        None => (1, 1),
    };
    let width = req.width.unwrap_or(default_w);
    let height = req.height.unwrap_or(default_h);
    dimensions(width, height, FULL_SIDE)?;
    ensure!(
        (1..=MAX_COORD + 1 - width).contains(&x) && (1..=MAX_COORD + 1 - height).contains(&y),
        "invalid map region coordinates"
    );

    let mut dictionary = BTreeMap::new();
    let mut keys = Vec::with_capacity((width as usize) * (height as usize));
    let mut cost = 0usize;
    for ty in y..y + height {
        for tx in x..x + width {
            let key = map.offset(tx, ty, z).map(|at| map.key(at));
            if let Some(k) = key {
                if let std::collections::btree_map::Entry::Vacant(entry) = dictionary.entry(k) {
                    let def = &map.dict[k];
                    cost += def.cost;
                    ensure!(
                        cost <= FULL_MAP_DICT_COST_LIMIT,
                        "map dictionary exceeds memory limit, select a smaller window"
                    );
                    entry.insert(def.stack.as_slice());
                }
            }
            keys.push(key);
        }
    }

    Ok(json_ok(&FullMapResponse {
        path: req.path,
        sha256,
        tgm: map.tgm,
        width,
        height,
        z,
        z_levels,
        x,
        y,
        keys,
        dictionary,
    }))
}

fn prefab(path: &str, kind: &str) -> Result<DmmPrefabDto> {
    ensure!(path_kind(path)? == kind, "expected a /{kind} type");
    Ok(DmmPrefabDto {
        path: path.into(),
        kind: kind.into(),
        vars: vec![],
    })
}

fn validate_stack(raw_stack: &[StackPrefabInput]) -> Result<Vec<DmmPrefabDto>> {
    ensure!(
        !raw_stack.is_empty() && raw_stack.len() <= MAX_STACK,
        "tile stack must contain 1..={MAX_STACK} prefabs"
    );
    let mut out = Vec::with_capacity(raw_stack.len());
    let mut turf_count = 0usize;
    let mut area_count = 0usize;

    for item in raw_stack {
        let kind = path_kind(&item.path)?;
        if let Some(ref declared) = item.kind {
            if !declared.is_empty() {
                let matches = declared == kind || (kind == "other" && declared == "unknown");
                ensure!(
                    matches,
                    "prefab kind '{}' does not match path '{}'",
                    declared,
                    item.path
                );
            }
        }
        match kind {
            "turf" => {
                turf_count += 1;
                ensure!(turf_count <= 1, "multiple turfs in one tile stack");
            }
            "area" => {
                area_count += 1;
                ensure!(area_count <= 1, "multiple areas in one tile stack");
            }
            _ => {}
        }

        ensure!(item.vars.len() <= 128, "too many DMM variables");
        let mut vars: Vec<DmmVarDto> = Vec::with_capacity(item.vars.len());
        for v in &item.vars {
            ensure!(is_valid_identifier(&v.key), "invalid DMM variable");
            let val = v.value.trim();
            validate_var_value(val)?;
            if let Some(prior) = vars.iter().find(|existing| existing.key == v.key) {
                ensure!(
                    v.key != "dir"
                        && prior.value == "null"
                        && val.starts_with("list(")
                        && vars.iter().filter(|existing| existing.key == v.key).count() == 1,
                    "duplicate DMM variable"
                );
            }
            vars.push(DmmVarDto {
                key: v.key.clone(),
                value: val.to_owned(),
            });
        }

        out.push(DmmPrefabDto {
            path: item.path.clone(),
            kind: kind.to_owned(),
            vars,
        });
    }

    ensure!(turf_count == 1, "tile stack must contain exactly one /turf");
    ensure!(area_count == 1, "tile stack must contain exactly one /area");
    Ok(out)
}

pub(crate) fn sanitize_stack(stack: &mut [DmmPrefabDto], index: &ProjectIndexSnapshot) {
    for prefab in stack.iter_mut() {
        let Some(type_snap) = index.types.get(&prefab.path) else {
            continue;
        };
        // Preserve the legacy `x = null; x = list(...)` reset entry when a list follows.
        let list_reset_keys: HashSet<String> = prefab
            .vars
            .iter()
            .filter(|v| v.value.trim().starts_with("list("))
            .map(|v| v.key.clone())
            .collect();
        prefab.vars.retain(|v| {
            let trimmed = v.value.trim();
            if trimmed == "null" && list_reset_keys.contains(&v.key) {
                return true;
            }
            match type_snap.defaults.get(&v.key) {
                Some(default_val) => trimmed != default_val.trim(),
                None => true,
            }
        });
    }
}

impl Edit {
    fn apply(&self, base: &[DmmPrefabDto]) -> Result<Vec<DmmPrefabDto>> {
        if let Some(raw_stack) = &self.stack {
            ensure!(
                self.turf.is_none() && self.area.is_none() && self.objects.is_none(),
                "cannot combine stack with turf, area, or objects"
            );
            return validate_stack(raw_stack);
        }

        let mut out = base.to_vec();
        for (kind, layer) in [("turf", &self.turf), ("area", &self.area)] {
            if let Some(path) = layer {
                if let Some(old) = out.iter_mut().find(|p| p.kind == kind) {
                    if old.path != *path {
                        *old = prefab(path, kind)?;
                    }
                } else {
                    let i = out
                        .iter()
                        .position(|p| p.kind == "area")
                        .unwrap_or(out.len());
                    out.insert(i, prefab(path, kind)?);
                }
            }
        }
        if let Some(objects) = &self.objects {
            ensure!(objects.len() <= MAX_STACK, "too many objects");
            let mut used = HashSet::new();
            let mut replacements = Vec::new();
            for obj in objects {
                let mut p = match (obj.source_index, &obj.path) {
                    (Some(i), None) => {
                        ensure!(used.insert(i), "duplicate object source_index");
                        base.get(i)
                            .filter(|p| p.kind == "obj")
                            .context("source_index must reference an /obj prefab")?
                            .clone()
                    }
                    (None, Some(path)) => prefab(path, "obj")?,
                    _ => bail!("objects require exactly one of source_index or path"),
                };
                if let Some(dir) = obj.dir {
                    ensure!(
                        matches!(dir, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10),
                        "invalid DM direction"
                    );
                    if let Some(v) = p.vars.iter_mut().find(|v| v.key == "dir") {
                        v.value = dir.to_string();
                    } else {
                        p.vars.push(DmmVarDto {
                            key: "dir".into(),
                            value: dir.to_string(),
                        });
                    }
                }
                replacements.push((obj.source_index, p));
            }
            // Keep surviving objects anchored across intervening mobs and
            // unknown types. Explicit reordering refills the slots in order.
            let anchored = objects.iter().filter_map(|p| p.source_index).is_sorted();
            let mut slots = base.iter().enumerate().filter(|(_, p)| p.kind == "obj");
            let mut objects = replacements.into_iter();
            let mut insertion = None;
            let mut rebuilt = Vec::new();
            for p in out {
                if p.kind == "obj" {
                    if anchored {
                        let (index, _) = slots.next().context("invalid DMM object slot")?;
                        if used.contains(&index) {
                            for (source, next) in objects.by_ref() {
                                rebuilt.push(next);
                                if source.is_some() {
                                    break;
                                }
                            }
                        }
                    } else if let Some((_, next)) = objects.next() {
                        rebuilt.push(next);
                    }
                    insertion = Some(rebuilt.len());
                } else {
                    rebuilt.push(p);
                }
            }
            let index = insertion.unwrap_or_else(|| {
                rebuilt
                    .iter()
                    .position(|p| matches!(p.kind.as_str(), "turf" | "area"))
                    .unwrap_or(rebuilt.len())
            });
            rebuilt.splice(index..index, objects.map(|(_, p)| p));
            out = rebuilt;
        }
        ensure!(
            !out.is_empty() && out.len() <= MAX_STACK,
            "invalid resulting prefab stack"
        );
        Ok(out)
    }
}

fn render_stack(stack: &[DmmPrefabDto], tgm: bool, nl: &str) -> String {
    let mut result = String::from("(");
    for (i, p) in stack.iter().enumerate() {
        if i > 0 {
            result.push(',');
        }
        if tgm {
            result.push_str(nl);
        }
        result.push_str(&p.path);
        if !p.vars.is_empty() {
            result.push('{');
            for (j, v) in p.vars.iter().enumerate() {
                if j > 0 {
                    result.push(';');
                }
                if tgm {
                    result.push_str(nl);
                    result.push('\t');
                } else if j > 0 {
                    result.push(' ');
                }
                result.push_str(&v.key);
                result.push_str(" = ");
                result.push_str(&v.value);
            }
            if tgm {
                result.push_str(nl);
                result.push('\t');
            }
            result.push('}');
        }
    }
    result.push(')');
    result
}

const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
fn next_key(map: &Map<'_>, cursor: &mut usize) -> Option<String> {
    loop {
        let mut n = *cursor;
        *cursor += 1;
        let mut key = String::new();
        for _ in 0..map.width {
            key.push(ALPHABET[n % ALPHABET.len()] as char);
            n /= ALPHABET.len();
        }
        if n != 0 {
            return None;
        }
        if !map.dict.contains_key(key.as_str()) {
            return Some(key);
        }
    }
}

fn estimate_stack_cost(stack: &[DmmPrefabDto]) -> usize {
    stack
        .iter()
        .map(|p| {
            p.path.len()
                + p.vars
                    .iter()
                    .map(|v| v.key.len() + v.value.len() + 6)
                    .sum::<usize>()
                + 4
        })
        .sum()
}

// Return None when the fixed-width alphabet was exhausted. In that case all
// original keys are prefixed uniformly and the same plan is validated again.
fn patch(
    map: &Map<'_>,
    edits: &[Edit],
    prefix: &str,
    options: &PatchOptions<'_>,
) -> Result<Option<PatchOutput>> {
    let nl = if map.src.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut existing = HashMap::new();
    for (&k, def) in &map.dict {
        existing.entry(def.stack.as_slice()).or_insert(k);
    }
    let mut generated: HashMap<Vec<DmmPrefabDto>, String> = HashMap::new();
    let mut cursor = 0;
    let mut changes: BTreeMap<usize, String> = BTreeMap::new();
    let mut additions = String::new();
    let mut cost = 0usize;

    for e in edits {
        let at = map
            .offset(e.x, e.y, e.z)
            .context("edit falls outside a populated DMM tile")?;
        ensure!(!changes.contains_key(&at), "duplicate edit coordinate");
        let key = match &e.key {
            Some(k) => format!("{prefix}{k}"),
            None => map.key(at).to_owned(),
        };
        let def = map.dict.get(key.as_str()).context("unknown source key")?;
        let target = if e.stack.is_none()
            && e.objects.is_none()
            && e.turf.is_none()
            && e.area.is_none()
        {
            ensure!(e.key.is_some(), "empty tile edit");
            key
        } else {
            let mut stack = e.apply(&def.stack)?;
            let step_cost = if e.stack.is_some() {
                estimate_stack_cost(&stack)
            } else {
                def.cost
            };
            cost += step_cost;
            ensure!(cost <= options.max_cost, "DMM edit batch too complex");

            if let Some(index) = options.sanitize_index {
                sanitize_stack(&mut stack, index);
            }

            if stack == def.stack {
                key
            } else if let Some(k) = existing.get(stack.as_slice()) {
                (*k).to_owned()
            } else if let Some(k) = generated.get(&stack) {
                k.clone()
            } else {
                ensure!(
                    map.dict.len() + generated.len() < MAX_KEYS,
                    "DMM dictionary full"
                );
                let Some(k) = next_key(map, &mut cursor) else {
                    return Ok(None);
                };
                let text = render_stack(&stack, map.tgm, nl);
                additions.push_str(&format!("\"{k}\" = {text}{nl}"));
                ensure!(
                    map.src.len() + additions.len() <= MAX_DMM_BYTES,
                    "DMM export exceeds size limit"
                );
                generated.insert(stack, k.clone());
                k
            }
        };
        if let Some(repeat) = &e.repeat {
            for &[x, y, z] in repeat {
                let other = map
                    .offset(x, y, z)
                    .context("repeat falls outside a populated DMM tile")?;
                ensure!(
                    other != at && !changes.contains_key(&other),
                    "duplicate edit coordinate"
                );
                changes.insert(other, target.clone());
            }
        }
        changes.insert(at, target);
    }

    let mut deletions: Vec<(usize, usize)> = Vec::new();
    if options.prune_unused_keys {
        let mut used_keys: HashSet<&str> = HashSet::with_capacity(map.dict.len());
        map.visit_all_cells(|at, orig_key| {
            if let Some(new_key) = changes.get(&at) {
                used_keys.insert(new_key.as_str());
            } else {
                used_keys.insert(orig_key);
            }
        });
        for (&k, def) in &map.dict {
            if !used_keys.contains(k) {
                deletions.push(map.removal_span(def));
            }
        }
        deletions.sort_unstable();
    }

    let pruned_keys = deletions.len();
    let new_keys = generated.len();
    let edited_tiles = changes.len();

    let mut result = String::with_capacity(map.src.len() + additions.len());
    let mut prefix_pos = 0usize;
    for (del_start, del_end) in deletions {
        debug_assert!(del_start >= prefix_pos && del_end <= map.insertion);
        result.push_str(&map.src[prefix_pos..del_start]);
        prefix_pos = del_end;
    }
    result.push_str(&map.src[prefix_pos..map.insertion]);

    let bom_end = if map.src.starts_with('\u{feff}') { 3 } else { 0 };
    if !additions.is_empty() {
        if result.len() > bom_end && !result.ends_with('\n') {
            result.push_str(nl);
        }
        result.push_str(&additions);
        result.push_str(nl);
    }
    let mut previous = map.insertion;
    for (at, key) in changes {
        result.push_str(&map.src[previous..at]);
        result.push_str(&key);
        previous = at + map.width;
    }
    result.push_str(&map.src[previous..]);

    Ok(Some(PatchOutput {
        text: result,
        edited_tiles,
        new_keys,
        pruned_keys,
    }))
}

fn edit_source_with_options(
    src: &str,
    edits: &[Edit],
    options: &PatchOptions<'_>,
) -> Result<PatchOutput> {
    let map = Map::parse(src)?;
    if let Some(output) = patch(&map, edits, "", options)? {
        return Ok(output);
    }
    let mut width = map.width + 1;
    let needed = (map.dict.len() + edits.len()) as u64;
    while (ALPHABET.len() as u64).saturating_pow(width as u32) < needed {
        width += 1;
        ensure!(width <= MAX_KEY_BYTES, "cannot widen DMM keys");
    }
    ensure!(width <= MAX_KEY_BYTES, "cannot widen DMM keys");
    let prefix = "a".repeat(width - map.width);
    let wider = map.widen(&prefix)?;
    drop(map);
    patch(&Map::parse(&wider)?, edits, &prefix, options)?.context("no free DMM keys")
}

#[cfg(test)]
fn edit_source(src: &str, edits: &[Edit]) -> Result<String> {
    edit_source_with_options(src, edits, &PatchOptions::default()).map(|out| out.text)
}

fn validate_edit_batch(edits: &[Edit], has_source_path: bool, max_edits: usize) -> Result<()> {
    let mut count = edits.len();
    ensure!(count <= max_edits, "too many tile edits");
    for edit in edits {
        if let Some(repeat) = &edit.repeat {
            // Without a key or full stack, an imported tile inherits the definition
            // already at its location. Reusing it elsewhere would silently replace vars.
            ensure!(
                !has_source_path || edit.key.is_some() || edit.stack.is_some(),
                "repeated edits require a source key"
            );
            ensure!(
                !repeat.is_empty() && repeat.len() <= max_edits - count,
                "invalid repeat count"
            );
            count += repeat.len();
        }
    }
    Ok(())
}

fn validate_sha256_hex(expected: &str) -> Result<()> {
    ensure!(
        expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid SHA-256"
    );
    Ok(())
}

fn export(
    r: Export,
    root: &Path,
    max_side: u32,
    max_edits: usize,
    max_cost: usize,
) -> Result<AtelierHttpResponse> {
    validate_edit_batch(&r.edits, r.path.is_some(), max_edits)?;
    let src = match (r.path, r.sha256, r.width, r.height) {
        (Some(path), Some(expected), None, None) => {
            validate_sha256_hex(&expected)?;
            let (src, sha) = source(root, &path)?;
            if !sha.eq_ignore_ascii_case(&expected) {
                return Ok(json_error(409, "source DMM changed, reload before editing"));
            }
            src
        }
        (None, None, Some(width), Some(height)) => {
            dimensions(width, height, max_side)?;
            let row = "a".repeat(width as usize) + "\n";
            format!(
                "\"a\" = (/turf,/area)\n\n(1,1,1) = {{\"\n{}\"}}\n",
                row.repeat(height as usize)
            )
        }
        _ => bail!("provide path and sha256, or new map width and height"),
    };

    let index_arc = if r.sanitize == Some(true) {
        crate::project_index::lookup_type_defaults(root, r.dme.as_deref())
    } else {
        None
    };
    let options = PatchOptions {
        prune_unused_keys: r.prune_unused_keys.unwrap_or(false),
        sanitize_index: index_arc.as_deref(),
        max_cost,
    };

    let patched = edit_source_with_options(&src, &r.edits, &options)?;
    // Apply the exact input limits to generated definitions too.
    Map::parse(&patched.text)?;
    Ok(AtelierHttpResponse {
        status: 200,
        content_type: "application/octet-stream",
        body: patched.text.into_bytes(),
    })
}

fn atomic_write_file(target: &Path, bytes: &[u8]) -> Result<()> {
    let parent = target
        .parent()
        .context("target path has no parent directory")?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to create temp file in '{}'", parent.display()))?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all().ok();
    tmp.persist(target).map_err(|e| {
        anyhow::anyhow!(
            "failed to atomically persist '{}': {}",
            target.display(),
            e.error
        )
    })?;
    Ok(())
}

fn sanitize_backup_stem(rel_path: &str) -> String {
    let normalized = rel_path.replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    let stripped = if trimmed.len() >= 4 && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case(".dmm")
    {
        &trimmed[..trimmed.len() - 4]
    } else {
        trimmed
    };
    let mut out = String::with_capacity(stripped.len());
    for ch in stripped.chars() {
        if ch == '/' {
            out.push_str("__");
        } else if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let clean = out.trim_matches(['_', '.']);
    let truncated: String = clean.chars().take(120).collect();
    if truncated.is_empty() {
        "map".to_owned()
    } else {
        truncated
    }
}

fn write_map_backup(root: &Path, rel_path: &str, original_bytes: &[u8]) -> Result<PathBuf> {
    let canon_root = std::fs::canonicalize(root)
        .with_context(|| format!("failed to canonicalize workspace root '{}'", root.display()))?;
    let cache_dir = canon_root.join(".dmrun-cache");
    let backup_dir = cache_dir.join("map-backups");
    std::fs::create_dir_all(&backup_dir).with_context(|| {
        format!(
            "failed to create map backup directory '{}'",
            backup_dir.display()
        )
    })?;
    let canon_backup_dir = std::fs::canonicalize(&backup_dir)?;
    if !canon_backup_dir.starts_with(&canon_root) {
        return Err(SandboxViolation("map backup directory escapes workspace root".into()).into());
    }

    let stem = sanitize_backup_stem(rel_path);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let unix_ts = now.as_secs();
    let mut backup_path = canon_backup_dir.join(format!("{stem}.{unix_ts}.dmm"));
    if backup_path.exists() {
        let millis = now.subsec_millis();
        for seq in 0u32..1000 {
            let candidate = if seq == 0 {
                canon_backup_dir.join(format!("{stem}.{unix_ts}_{millis:03}.dmm"))
            } else {
                canon_backup_dir.join(format!("{stem}.{unix_ts}_{millis:03}_{seq}.dmm"))
            };
            if !candidate.exists() {
                backup_path = candidate;
                break;
            }
        }
    }
    atomic_write_file(&backup_path, original_bytes)?;
    Ok(backup_path)
}

fn save(r: SaveRequest, root: &Path) -> Result<AtelierHttpResponse> {
    validate_edit_batch(&r.edits, true, FULL_MAX_EDITS)?;
    validate_sha256_hex(&r.sha256)?;
    let (src, sha) = source(root, &r.path)?;
    if !sha.eq_ignore_ascii_case(&r.sha256) {
        return Ok(json_error(409, "source DMM changed, reload before editing"));
    }

    let index_arc = if r.sanitize == Some(true) {
        crate::project_index::lookup_type_defaults(root, r.dme.as_deref())
    } else {
        None
    };
    let options = PatchOptions {
        prune_unused_keys: r.prune_unused_keys.unwrap_or(false),
        sanitize_index: index_arc.as_deref(),
        max_cost: FULL_PATCH_COST_LIMIT,
    };

    let patched = edit_source_with_options(&src, &r.edits, &options)?;
    // Guarantee 100% valid DMM/TGM syntax before touching disk.
    Map::parse(&patched.text)?;

    // Re-verify sandboxed target immediately before writing.
    let target = resolve_dmm_path(root, &r.path)?;

    if r.create_backup.unwrap_or(true) {
        write_map_backup(root, &r.path, src.as_bytes())?;
    }

    atomic_write_file(&target, patched.text.as_bytes())?;

    let new_sha256 = format!("{:x}", Sha256::digest(patched.text.as_bytes()));
    Ok(json_ok(&SaveMapResponse {
        ok: true,
        path: r.path,
        sha256: new_sha256,
        bytes: patched.text.len(),
        edited_tiles: patched.edited_tiles,
        new_keys: patched.new_keys,
        pruned_keys: patched.pruned_keys,
    }))
}

fn create_map(req: CreateMapRequest, root: &Path) -> Result<AtelierHttpResponse> {
    dimensions(req.width, req.height, FULL_SIDE)?;
    let z_levels = req.z_levels.unwrap_or(1);
    ensure!(
        (1..=MAX_CREATE_Z_LEVELS).contains(&z_levels),
        "z_levels must be 1..={MAX_CREATE_Z_LEVELS}"
    );
    let turf = req.turf.as_deref().unwrap_or("/turf/open/space");
    let area = req.area.as_deref().unwrap_or("/area/space");
    ensure!(path_kind(turf)? == "turf", "expected a /turf type");
    ensure!(path_kind(area)? == "area", "expected an /area type");
    let tgm = req.tgm.unwrap_or(true);
    let overwrite = req.overwrite.unwrap_or(false);

    let target = resolve_dmm_path(root, &req.path)?;
    if target.exists() {
        ensure!(!target.is_dir(), "target path is a directory");
        if !overwrite {
            return Ok(json_error(
                409,
                "target DMM already exists; pass overwrite: true to replace",
            ));
        }
    }

    let row = "a".repeat(req.width as usize);
    let mut block_body = String::with_capacity((row.len() + 1) * req.height as usize);
    for _ in 0..req.height {
        block_body.push_str(&row);
        block_body.push('\n');
    }

    let mut content = String::with_capacity(256 + block_body.len() * z_levels as usize);
    if tgm {
        content.push_str(
            "//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE\n",
        );
        content.push_str(&format!("\"a\" = (\n{turf},\n{area})\n\n"));
    } else {
        content.push_str(&format!("\"a\" = ({turf},{area})\n\n"));
    }
    for z in 1..=z_levels {
        content.push_str(&format!("(1,1,{z}) = {{\"\n{block_body}\"}}\n"));
    }

    // Verify generated map parses strictly.
    Map::parse(&content)?;

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let verified_target = resolve_dmm_path(root, &req.path)?;
    atomic_write_file(&verified_target, content.as_bytes())?;

    let sha256 = format!("{:x}", Sha256::digest(content.as_bytes()));
    Ok(json_ok(&CreateMapResponse {
        ok: true,
        path: req.path,
        sha256,
        width: req.width,
        height: req.height,
        z_levels,
    }))
}

fn default_space_stack() -> Vec<DmmPrefabDto> {
    vec![
        DmmPrefabDto {
            path: "/turf/open/space".to_owned(),
            kind: "turf".to_owned(),
            vars: Vec::new(),
        },
        DmmPrefabDto {
            path: "/area/space".to_owned(),
            kind: "area".to_owned(),
            vars: Vec::new(),
        },
    ]
}

fn encode_tgm_key(mut idx: usize, key_len: usize) -> String {
    let base = ALPHABET.len();
    let mut chars = vec![b'a'; key_len];
    for pos in (0..key_len).rev() {
        chars[pos] = ALPHABET[idx % base];
        idx /= base;
    }
    String::from_utf8(chars).expect("ASCII alphabet")
}

fn alloc_pad_key(
    map: &Map<'_>,
    dictionary: &BTreeMap<String, Vec<DmmPrefabDto>>,
    space_stack: &[DmmPrefabDto],
) -> String {
    for (&k, def) in &map.dict {
        if def.stack == space_stack {
            return k.to_owned();
        }
    }
    for width in map.width.max(1)..=MAX_KEY_BYTES {
        let mut cursor = 0usize;
        let max_try = (ALPHABET.len() as u64).saturating_pow(width as u32).min(4096) as usize;
        while cursor < max_try {
            let candidate = encode_tgm_key(cursor, width);
            cursor += 1;
            if !map.dict.contains_key(candidate.as_str()) && !dictionary.contains_key(&candidate) {
                return candidate;
            }
        }
    }
    "__pad__".to_owned()
}

fn merge_maps(req: MergeRequest, root: &Path) -> Result<AtelierHttpResponse> {
    ensure!(
        !req.paths.is_empty() && req.paths.len() <= MAX_MERGE_PATHS,
        "merge requires 1..={MAX_MERGE_PATHS} map paths"
    );

    if let Some(ref save_rel) = req.save_as {
        let target = resolve_dmm_path(root, save_rel)?;
        if target.exists() {
            ensure!(!target.is_dir(), "target path is a directory");
            if !req.overwrite.unwrap_or(false) {
                return Ok(json_error(
                    409,
                    "target DMM already exists; pass overwrite: true to replace",
                ));
            }
        }
    }

    let need_save = req.save_as.is_some();
    let mut sources: Vec<MergeLayerSource> = Vec::new();
    let mut max_w = 1u32;
    let mut max_h = 1u32;
    let mut next_z = 1u32;
    let mut first_raw: Option<(String, String, u32)> = None;

    let mut stack_to_id: HashMap<Vec<DmmPrefabDto>, usize> = HashMap::new();
    let mut unique_stacks: Vec<Vec<DmmPrefabDto>> = Vec::new();
    let mut saved_layers: Vec<(u32, u32, u32, Vec<Option<usize>>)> = Vec::new();

    for rel_path in &req.paths {
        let (src, _sha) = source(root, rel_path)?;
        let map = Map::parse(&src)?;
        let file_zs = map.z_levels();
        ensure!(!file_zs.is_empty(), "DMM '{rel_path}' has no Z-levels");

        let mut local_key_ids: HashMap<&str, usize> = HashMap::new();
        for src_z in file_zs {
            ensure!(
                (next_z as usize) <= MAX_MERGE_Z_LEVELS,
                "merged map exceeds {MAX_MERGE_Z_LEVELS} Z-levels"
            );
            let (w, h) = match map.bounds_for_z(src_z) {
                Some((_min_x, max_x, _min_y, max_y)) => (max_x.max(1), max_y.max(1)),
                None => (1, 1),
            };
            dimensions(w, h, FULL_SIDE)?;
            max_w = max_w.max(w);
            max_h = max_h.max(h);

            sources.push(MergeLayerSource {
                z: next_z,
                path: rel_path.clone(),
                source_z: src_z,
                width: w,
                height: h,
            });

            if need_save {
                let mut cell_ids = Vec::with_capacity((w as usize) * (h as usize));
                for ty in 1..=h {
                    for tx in 1..=w {
                        let id = if let Some(at) = map.offset(tx, ty, src_z) {
                            let k = map.key(at);
                            if let Some(&existing_id) = local_key_ids.get(k) {
                                Some(existing_id)
                            } else {
                                let stack = &map.dict[k].stack;
                                let global_id = if let Some(&gid) = stack_to_id.get(stack) {
                                    gid
                                } else {
                                    ensure!(unique_stacks.len() < MAX_KEYS, "merged DMM dictionary full");
                                    let gid = unique_stacks.len();
                                    unique_stacks.push(stack.clone());
                                    stack_to_id.insert(stack.clone(), gid);
                                    gid
                                };
                                local_key_ids.insert(k, global_id);
                                Some(global_id)
                            }
                        } else {
                            None
                        };
                        cell_ids.push(id);
                    }
                }
                saved_layers.push((next_z, w, h, cell_ids));
            }

            next_z += 1;
        }

        if first_raw.is_none() {
            let first_source_z = sources[0].source_z;
            drop(local_key_ids);
            drop(map);
            first_raw = Some((rel_path.clone(), src, first_source_z));
        }
    }

    let z_levels: Vec<u32> = (1..=sources.len() as u32).collect();
    let (first_path, first_src, first_source_z) =
        first_raw.context("merge produced no Z-levels")?;
    let first_map = Map::parse(&first_src)?;
    let space_stack = default_space_stack();

    let mut dictionary: BTreeMap<String, Vec<DmmPrefabDto>> = BTreeMap::new();
    let mut keys: Vec<Option<String>> = Vec::with_capacity((max_w as usize) * (max_h as usize));
    let mut cost = 0usize;
    let mut pad_key: Option<String> = None;

    for ty in 1..=max_h {
        for tx in 1..=max_w {
            if let Some(at) = first_map.offset(tx, ty, first_source_z) {
                let k = first_map.key(at);
                if !dictionary.contains_key(k) {
                    let def = &first_map.dict[k];
                    cost += def.cost;
                    ensure!(
                        cost <= FULL_MAP_DICT_COST_LIMIT,
                        "merged map dictionary exceeds memory limit"
                    );
                    dictionary.insert(k.to_owned(), def.stack.clone());
                }
                keys.push(Some(k.to_owned()));
            } else {
                let pk = match &pad_key {
                    Some(existing) => existing.clone(),
                    None => {
                        let allocated = alloc_pad_key(&first_map, &dictionary, &space_stack);
                        dictionary
                            .entry(allocated.clone())
                            .or_insert_with(|| space_stack.clone());
                        pad_key = Some(allocated.clone());
                        allocated
                    }
                };
                keys.push(Some(pk));
            }
        }
    }

    let mut first_layer = OwnedFullMapResponse {
        path: first_path,
        sha256: String::new(),
        tgm: first_map.tgm,
        width: max_w,
        height: max_h,
        z: 1,
        z_levels: z_levels.clone(),
        x: 1,
        y: 1,
        keys,
        dictionary,
    };

    let mut saved_path = None;
    let mut saved_sha256 = None;

    if let Some(save_rel) = req.save_as {
        let needs_pad = unique_stacks.is_empty()
            || saved_layers
                .iter()
                .any(|(_, lw, lh, cells)| *lw < max_w || *lh < max_h || cells.iter().any(Option::is_none));
        let space_id = if needs_pad {
            if let Some(&gid) = stack_to_id.get(&space_stack) {
                gid
            } else {
                ensure!(unique_stacks.len() < MAX_KEYS, "merged DMM dictionary full");
                let gid = unique_stacks.len();
                unique_stacks.push(space_stack.clone());
                stack_to_id.insert(space_stack.clone(), gid);
                gid
            }
        } else {
            0
        };

        let mut key_len = 1usize;
        let mut capacity = ALPHABET.len();
        while capacity < unique_stacks.len().max(1) {
            key_len += 1;
            ensure!(key_len <= MAX_KEY_BYTES, "merged DMM requires too many keys");
            capacity = capacity.saturating_mul(ALPHABET.len());
        }

        let encoded_keys: Vec<String> = (0..unique_stacks.len())
            .map(|i| encode_tgm_key(i, key_len))
            .collect();
        let space_key = &encoded_keys[space_id];

        let mut tgm = String::with_capacity(
            256 + unique_stacks.len() * 64
                + (max_w as usize) * (max_h as usize) * saved_layers.len() * (key_len + 1),
        );
        tgm.push_str(
            "//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE\n",
        );
        for (i, stack) in unique_stacks.iter().enumerate() {
            tgm.push('"');
            tgm.push_str(&encoded_keys[i]);
            tgm.push_str("\" = ");
            tgm.push_str(&render_stack(stack, true, "\n"));
            tgm.push('\n');
        }
        tgm.push('\n');

        let total_cells = (max_w as usize) * (max_h as usize) * saved_layers.len();
        let use_tgm_columns = total_cells <= 2_000_000;
        for (target_z, lw, lh, cell_ids) in &saved_layers {
            if use_tgm_columns {
                for tx in 1..=max_w {
                    tgm.push_str(&format!("({tx},1,{target_z}) = {{\"\n"));
                    for ty in (1..=max_h).rev() {
                        let k = if tx <= *lw && ty <= *lh {
                            cell_ids[((ty - 1) * (*lw) + (tx - 1)) as usize]
                                .map(|id| encoded_keys[id].as_str())
                                .unwrap_or(space_key.as_str())
                        } else {
                            space_key.as_str()
                        };
                        tgm.push_str(k);
                        tgm.push('\n');
                    }
                    tgm.push_str("\"}\n");
                }
            } else {
                tgm.push_str(&format!("(1,1,{target_z}) = {{\"\n"));
                for ty in (1..=max_h).rev() {
                    for tx in 1..=max_w {
                        let k = if tx <= *lw && ty <= *lh {
                            cell_ids[((ty - 1) * (*lw) + (tx - 1)) as usize]
                                .map(|id| encoded_keys[id].as_str())
                                .unwrap_or(space_key.as_str())
                        } else {
                            space_key.as_str()
                        };
                        tgm.push_str(k);
                    }
                    tgm.push('\n');
                }
                tgm.push_str("\"}\n");
            }
        }

        ensure!(tgm.len() <= MAX_DMM_BYTES, "merged DMM exceeds size limit");
        Map::parse(&tgm)?;

        let target = resolve_dmm_path(root, &save_rel)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let verified = resolve_dmm_path(root, &save_rel)?;
        atomic_write_file(&verified, tgm.as_bytes())?;

        let sha = format!("{:x}", Sha256::digest(tgm.as_bytes()));
        first_layer.path = save_rel.clone();
        first_layer.sha256 = sha.clone();
        first_layer.tgm = true;
        saved_path = Some(save_rel);
        saved_sha256 = Some(sha);
    }

    Ok(json_ok(&MergeResponse {
        width: max_w,
        height: max_h,
        z_levels,
        sources,
        first_layer,
        saved_path,
        sha256: saved_sha256,
    }))
}

fn save_merged(req: SaveMergedRequest, root: &Path) -> Result<AtelierHttpResponse> {
    let target = resolve_dmm_path(root, &req.path)?;
    ensure!(
        !req.content.is_empty() && req.content.len() <= MAX_DMM_BYTES,
        "DMM content must be 1..={MAX_DMM_BYTES} bytes"
    );

    // Strictly validate DMM/TGM syntax before touching disk.
    let parsed = Map::parse(&req.content)?;
    let z_levels = parsed.z_levels();
    drop(parsed);

    let overwrite = req.overwrite.unwrap_or(false);
    if target.exists() {
        ensure!(!target.is_dir(), "target path is a directory");
        if !overwrite {
            return Ok(json_error(
                409,
                "target DMM already exists; pass overwrite: true to replace",
            ));
        }
        if req.create_backup.unwrap_or(true) {
            if let Ok(existing) = std::fs::read(&target) {
                write_map_backup(root, &req.path, &existing)?;
            }
        }
    }

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let verified = resolve_dmm_path(root, &req.path)?;
    atomic_write_file(&verified, req.content.as_bytes())?;

    let sha256 = format!("{:x}", Sha256::digest(req.content.as_bytes()));
    Ok(json_ok(&SaveMergedResponse {
        ok: true,
        path: req.path,
        sha256,
        bytes: req.content.len(),
        z_levels,
    }))
}

pub(super) fn dispatch(route: &str, body: &[u8], root: &Path) -> AtelierHttpResponse {
    let limit = match route {
        "dmm/region" | "dmm/map" | "dmm/create" | "dmm/merge" => REGION_BODY_LIMIT,
        "dmm/export" => EXPORT_BODY_LIMIT,
        "dmm/save" | "dmm/export-full" | "dmm/save-merged" => FULL_EDIT_BODY_LIMIT,
        _ => REGION_BODY_LIMIT,
    };
    if body.len() > limit {
        return json_error(
            413,
            &format!("DMM request exceeds {} MiB", limit >> 20),
        );
    }

    let result = match route {
        "dmm/region" => serde_json::from_slice::<Region>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| region(r, root)),
        "dmm/map" => serde_json::from_slice::<MapRequest>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| full_map(r, root)),
        "dmm/export" => serde_json::from_slice::<Export>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| export(r, root, SIDE, MAX_EDITS, LEGACY_PATCH_COST_LIMIT)),
        "dmm/export-full" => serde_json::from_slice::<Export>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| export(r, root, FULL_SIDE, FULL_MAX_EDITS, FULL_PATCH_COST_LIMIT)),
        "dmm/save" => serde_json::from_slice::<SaveRequest>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| save(r, root)),
        "dmm/create" => serde_json::from_slice::<CreateMapRequest>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| create_map(r, root)),
        "dmm/merge" => serde_json::from_slice::<MergeRequest>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| merge_maps(r, root)),
        "dmm/save-merged" => serde_json::from_slice::<SaveMergedRequest>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| save_merged(r, root)),
        _ => return json_error(404, &format!("unknown dmm edit route: {route}")),
    };
    result.unwrap_or_else(error_response)
}
