//! Automatic DreamMaker `.dme` project discovery & ObjectTree metadata indexer (v2)
//! for DMRun World Studio 2.0.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime};

use anyhow::{anyhow, bail, ensure, Context as _, Result};
use dm::ast::{
    AssignOp, Expression, Follow, InputType, PathOp, Prefab, StringLiteral, Term, UnaryOp,
    VarTypeFlags,
};
use dm::constants::{Arguments, ConstFn, Constant, Pop};
use dm::objtree::{ObjectTree, TypeRef, VarDeclaration, VarValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    error_response, json_error, json_ok, list_files_by_ext, require_param, resolve_sandboxed_path,
    AtelierHttpResponse,
};

const FORMAT_V2: &str = "dmrun-atelier-project-v2";
const MAX_CACHED_PROJECTS: usize = 4;
const MAX_WARNINGS: usize = 50;
const MAX_TYPES_VARS_PATHS: usize = 64;
const MAX_REQUEST_BYTES: usize = 1 << 20;

/// Read-only indexed snapshot of a parsed `.dme` ObjectTree shared across atelier modules.
#[derive(Debug, Clone)]
pub struct ProjectIndexSnapshot {
    pub dme: String,
    pub types: HashMap<String, TypeVarSnapshot>,
}

#[derive(Debug, Clone)]
pub struct TypeVarSnapshot {
    pub kind: String,
    pub parent: Option<String>,
    /// Map of var_name -> canonical default literal string (e.g. `"2"`, `"\"floor\""`, `"null"`).
    pub defaults: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmeListResponse {
    pub dmes: Vec<String>,
    pub default: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TypeMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_y: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_w: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_z: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invisibility: Option<i32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub density: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub opacity: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing_flags: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smoothing_groups: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub can_smooth_with: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_icon_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greyscale_config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greyscale_colors: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piping_layer: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectIndexV2 {
    pub format: String,
    pub dme: String,
    pub parse_ms: u64,
    pub type_count: usize,
    pub warnings: Vec<String>,
    pub types: BTreeMap<String, TypeMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TypeVarMeta {
    pub name: String,
    pub default: String,
    pub declared_on: String,
    pub val_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TypeVarsResponse {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub kind: String,
    pub vars: Vec<TypeVarMeta>,
}

#[derive(Debug, Deserialize)]
struct TypesVarsRequest {
    #[serde(default)]
    dme: Option<String>,
    paths: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TypesVarsBatchResponse {
    dme: String,
    types: BTreeMap<String, TypeVarsResponse>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

struct CachedProject {
    workspace_root: PathBuf,
    dme_rel: String,
    dme_rel_dir: String,
    dme_stamp: Option<FileStamp>,
    dmrun_json_stamp: Option<FileStamp>,
    last_used: AtomicU64,
    tree: Arc<ObjectTree>,
    index_json: Arc<Vec<u8>>,
    snapshot: OnceLock<Arc<ProjectIndexSnapshot>>,
}

static PROJECT_CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<CachedProject>>>> = OnceLock::new();
static LRU_CLOCK: AtomicU64 = AtomicU64::new(1);

fn project_cache() -> &'static Mutex<HashMap<PathBuf, Arc<CachedProject>>> {
    PROJECT_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_lru_tick() -> u64 {
    LRU_CLOCK.fetch_add(1, Ordering::Relaxed)
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Dispatch `/api/v1/atelier/project/*` HTTP routes.
pub(crate) fn dispatch(
    method: &str,
    sub: &str,
    params: &HashMap<String, String>,
    body: &[u8],
    workspace_root: &Path,
) -> AtelierHttpResponse {
    let upper = method.to_ascii_uppercase();
    match (upper.as_str(), sub) {
        ("GET", "project/dmes") => json_ok(&discover_dmes(workspace_root)),
        ("GET", "project/index") => {
            let dme = params
                .get("dme")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let refresh = params
                .get("refresh")
                .map(String::as_str)
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            match load_or_build_project(workspace_root, dme, refresh) {
                Ok(cached) => AtelierHttpResponse {
                    status: 200,
                    content_type: "application/json; charset=utf-8",
                    body: (*cached.index_json).clone(),
                },
                Err(err) => error_response(err),
            }
        }
        ("GET", "project/type") => {
            let path = match require_param(params, "path") {
                Ok(p) => p.trim(),
                Err(resp) => return resp,
            };
            let dme = params
                .get("dme")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let cached = match load_or_build_project(workspace_root, dme, false) {
                Ok(c) => c,
                Err(err) => return error_response(err),
            };
            let Some(ty) = cached.tree.find(path) else {
                return json_error(404, &format!("type not found: {path}"));
            };
            let resp = build_type_vars_response(ty);
            json_ok(&resp)
        }
        ("POST", "project/types-vars") => {
            if body.len() > MAX_REQUEST_BYTES {
                return json_error(413, "project/types-vars request exceeds 1 MiB");
            }
            let req: TypesVarsRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(err) => return json_error(400, &format!("invalid project/types-vars JSON: {err}")),
            };
            if req.paths.len() > MAX_TYPES_VARS_PATHS {
                return json_error(
                    400,
                    &format!("too many paths ({}, max {MAX_TYPES_VARS_PATHS})", req.paths.len()),
                );
            }
            let dme = req
                .dme
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let cached = match load_or_build_project(workspace_root, dme, false) {
                Ok(c) => c,
                Err(err) => return error_response(err),
            };
            let mut types = BTreeMap::new();
            for raw_path in &req.paths {
                let p = raw_path.trim();
                if p.is_empty() {
                    continue;
                }
                if let Some(ty) = cached.tree.find(p) {
                    types.insert(ty.path.clone(), build_type_vars_response(ty));
                }
            }
            json_ok(&TypesVarsBatchResponse {
                dme: cached.dme_rel.clone(),
                types,
            })
        }
        (
            _,
            "project/dmes" | "project/index" | "project/type" | "project/types-vars",
        ) => json_error(
            405,
            &format!("method {method} not allowed for /api/v1/atelier/{sub}"),
        ),
        _ => json_error(404, &format!("unknown project endpoint: /api/v1/atelier/{sub}")),
    }
}

/// Optional cached lookup helper used by `dmm_lint` and `dmm_edit` sanitization.
/// Returns `None` if no `.dme` exists or cannot be indexed.
pub(crate) fn lookup_type_defaults(
    workspace_root: &Path,
    dme: Option<&str>,
) -> Option<Arc<ProjectIndexSnapshot>> {
    let cached = load_or_build_project(workspace_root, dme, false).ok()?;
    let snap = cached
        .snapshot
        .get_or_init(|| Arc::new(build_snapshot(&cached.dme_rel, &cached.tree)));
    Some(Arc::clone(snap))
}

/// Resolve a `/datum/greyscale_config/...` DM typepath to `(json_config_rel, optional_icon_file_rel)`
/// using the cached `.dme` ObjectTree if available in `workspace_root`.
pub(crate) fn resolve_gags_config_typepath(
    workspace_root: &Path,
    typepath: &str,
) -> Option<(String, Option<String>)> {
    let trimmed = typepath.trim();
    if !trimmed.starts_with('/') {
        return None;
    }
    let cached = load_or_build_project(workspace_root, None, false).ok()?;
    let ty = cached.tree.find(trimmed)?;
    let canon_ws = std::fs::canonicalize(workspace_root).ok()?;
    let dme_dir = if cached.dme_rel_dir.is_empty() {
        canon_ws.clone()
    } else {
        canon_ws.join(&cached.dme_rel_dir)
    };
    let mut res_cache = HashMap::new();
    let json_val = ty.get_value("json_config")?;
    let json_rel = extract_resource_or_string(
        json_val,
        workspace_root,
        &dme_dir,
        &cached.dme_rel_dir,
        false,
        &mut res_cache,
    )?;
    let icon_rel = ty.get_value("icon_file").and_then(|v| {
        extract_resource_or_string(
            v,
            workspace_root,
            &dme_dir,
            &cached.dme_rel_dir,
            true,
            &mut res_cache,
        )
    });
    Some((json_rel, icon_rel))
}

/// Discover `.dme` files under `workspace_root`, ordered with real game/station
/// projects before benchmark/test `.dme`s, shallowest first, preferring canonical
/// station project names over `hello.dme`, then alphabetically.
pub fn discover_dmes(workspace_root: &Path) -> DmeListResponse {
    let mut dmes: Vec<String> = list_files_by_ext(workspace_root, "dme", None, 200)
        .into_iter()
        .map(|f| f.path)
        .collect();
    dmes.sort_by(|a, b| dme_sort_key(a).cmp(&dme_sort_key(b)));
    let default = dmes.first().cloned();
    DmeListResponse { dmes, default }
}

fn dme_sort_key(path: &str) -> (u8, usize, u8, &str) {
    let depth = path.matches('/').count();
    let (parent, file_name) = match path.rsplit_once('/') {
        Some((p, f)) => (Some(p), f),
        None => (None, path),
    };
    let mut is_bench_or_test = file_name.eq_ignore_ascii_case("bench.dme")
        || file_name.eq_ignore_ascii_case("test.dme");
    if !is_bench_or_test {
        if let Some(p) = parent {
            is_bench_or_test = p.split('/').any(|seg| {
                seg.eq_ignore_ascii_case("bench")
                    || seg.eq_ignore_ascii_case("sync")
                    || seg.eq_ignore_ascii_case("tests")
                    || seg.eq_ignore_ascii_case("test")
            });
        }
    }
    let name_tier = if file_name.eq_ignore_ascii_case("station.dme")
        || file_name.eq_ignore_ascii_case("tgstation.dme")
        || file_name.eq_ignore_ascii_case("baystation12.dme")
    {
        0
    } else if file_name.eq_ignore_ascii_case("hello.dme") {
        2
    } else {
        1
    };
    (u8::from(is_bench_or_test), depth, name_tier, path)
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn find_dmrun_json(dme_dir: &Path, canon_ws: &Path) -> Option<PathBuf> {
    let local = dme_dir.join("dmrun.json");
    if local.is_file() {
        return Some(local);
    }
    if dme_dir != canon_ws {
        let root = canon_ws.join("dmrun.json");
        if root.is_file() {
            return Some(root);
        }
    }
    None
}

fn load_dmrun_defines(dmrun_json_path: Option<&Path>, warnings: &mut Vec<String>) -> Vec<(String, String)> {
    let Some(path) = dmrun_json_path else {
        return Vec::new();
    };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(err) => {
            if warnings.len() < MAX_WARNINGS {
                warnings.push(format!("dmrun.json: failed to read: {err}"));
            }
            return Vec::new();
        }
    };
    let json: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(err) => {
            if warnings.len() < MAX_WARNINGS {
                warnings.push(format!("dmrun.json: invalid JSON: {err}"));
            }
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    match json.get("defines") {
        Some(Value::Array(arr)) => {
            for item in arr {
                if let Some(spec) = item.as_str() {
                    let (k, v) = parse_define_spec(spec);
                    if !k.is_empty() {
                        out.push((k, v));
                    }
                }
            }
        }
        Some(Value::Object(map)) => {
            for (k, v) in map {
                let key = k.trim();
                if key.is_empty() {
                    continue;
                }
                let val = match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => if *b { "1".to_owned() } else { "0".to_owned() },
                    Value::Null => String::new(),
                    _ => continue,
                };
                out.push((key.to_owned(), val));
            }
        }
        _ => {}
    }
    out
}

fn parse_define_spec(spec: &str) -> (String, String) {
    match spec.split_once('=') {
        Some((k, v)) => (k.trim().to_owned(), v.trim().to_owned()),
        None => (spec.trim().to_owned(), String::new()),
    }
}

fn resolve_target_dme(workspace_root: &Path, requested_dme: Option<&str>) -> Result<(PathBuf, String, PathBuf)> {
    let canon_ws = std::fs::canonicalize(workspace_root).with_context(|| {
        format!(
            "failed to canonicalize workspace root '{}'",
            workspace_root.display()
        )
    })?;

    let rel = match requested_dme {
        Some(r) => r.trim().replace('\\', "/"),
        None => discover_dmes(workspace_root).default.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no .dme project found in workspace",
            )
        })?,
    };

    let full = resolve_sandboxed_path(workspace_root, &rel)?;
    let is_dme = full
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dme"));
    ensure!(is_dme, "project path must point to a .dme file: '{rel}'");

    if !full.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("project .dme file not found: '{rel}'"),
        )
        .into());
    }
    let canon_dme = std::fs::canonicalize(&full)?;
    let canonical_rel = canon_dme
        .strip_prefix(&canon_ws)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or(rel);

    Ok((canon_dme, canonical_rel, canon_ws))
}

fn load_or_build_project(
    workspace_root: &Path,
    requested_dme: Option<&str>,
    force_refresh: bool,
) -> Result<Arc<CachedProject>> {
    let (canon_dme, dme_rel, canon_ws) = resolve_target_dme(workspace_root, requested_dme)?;
    let dme_dir = canon_dme
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(canon_ws.as_path());
    let dmrun_json = find_dmrun_json(dme_dir, &canon_ws);
    let dme_stamp = file_stamp(&canon_dme);
    let dmrun_json_stamp = dmrun_json.as_deref().and_then(file_stamp);

    if !force_refresh {
        let guard = project_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = guard.get(&canon_dme) {
            if entry.workspace_root == canon_ws
                && entry.dme_stamp == dme_stamp
                && entry.dmrun_json_stamp == dmrun_json_stamp
            {
                entry.last_used.store(next_lru_tick(), Ordering::Relaxed);
                return Ok(Arc::clone(entry));
            }
        }
    }

    let built = Arc::new(build_project(
        workspace_root,
        &canon_ws,
        &canon_dme,
        &dme_rel,
        dme_dir,
        dmrun_json.as_deref(),
        dme_stamp,
        dmrun_json_stamp,
    )?);

    {
        let mut guard = project_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.contains_key(&canon_dme) && guard.len() >= MAX_CACHED_PROJECTS {
            if let Some(victim) = guard
                .iter()
                .min_by_key(|(_, v)| v.last_used.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone())
            {
                guard.remove(&victim);
            }
        }
        guard.insert(canon_dme, Arc::clone(&built));
    }

    Ok(built)
}

#[allow(clippy::too_many_arguments)]
fn build_project(
    workspace_root: &Path,
    canon_ws: &Path,
    canon_dme: &Path,
    dme_rel: &str,
    dme_dir: &Path,
    dmrun_json: Option<&Path>,
    dme_stamp: Option<FileStamp>,
    dmrun_json_stamp: Option<FileStamp>,
) -> Result<CachedProject> {
    let started = Instant::now();
    let mut warnings: Vec<String> = Vec::new();
    let defines = load_dmrun_defines(dmrun_json, &mut warnings);

    let ctx = dm::Context::default();
    let mut pp = dm::preprocessor::Preprocessor::new(&ctx, canon_dme.to_path_buf())
        .map_err(|e| anyhow!("failed to open '{}': {}", dme_rel, e.description()))?;
    for (key, val) in defines {
        pp.define(&key, &val);
    }

    let indents = dm::indents::IndentProcessor::new(&ctx, pp);
    let (fatal, mut tree) = dm::parser::Parser::new(&ctx, indents).parse_object_tree_2();
    tree.drop_code();

    for err in ctx.errors().iter() {
        if warnings.len() >= MAX_WARNINGS {
            break;
        }
        let loc = err.location();
        let sev = match err.severity() {
            dm::Severity::Error => "error",
            dm::Severity::Warning => "warning",
            dm::Severity::Info => "info",
            dm::Severity::Hint => "hint",
        };
        let file_label = if loc.is_builtins() {
            "(builtins)".to_owned()
        } else {
            let p = ctx.file_path(loc.file);
            p.strip_prefix(canon_ws)
                .or_else(|_| p.strip_prefix(dme_dir))
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/")
        };
        warnings.push(format!("{file_label}:{} [{sev}] {}", loc.line, err.description()));
    }

    if fatal {
        bail!("fatal parse error in '{dme_rel}'");
    }

    let dme_rel_dir = dme_dir
        .strip_prefix(canon_ws)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    let types = extract_atom_types(&tree, workspace_root, dme_dir, &dme_rel_dir);
    if types.is_empty() {
        bail!("parsed '{dme_rel}' produced zero atom types");
    }

    let parse_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    let index = ProjectIndexV2 {
        format: FORMAT_V2.to_owned(),
        dme: dme_rel.to_owned(),
        parse_ms,
        type_count: types.len(),
        warnings,
        types,
    };
    let index_json = serde_json::to_vec(&index).context("failed to serialize project index")?;

    Ok(CachedProject {
        workspace_root: canon_ws.to_path_buf(),
        dme_rel: dme_rel.to_owned(),
        dme_rel_dir,
        dme_stamp,
        dmrun_json_stamp,
        last_used: AtomicU64::new(next_lru_tick()),
        tree: Arc::new(tree),
        index_json: Arc::new(index_json),
        snapshot: OnceLock::new(),
    })
}

fn classify_atom_kind(
    ty: TypeRef<'_>,
    area: Option<TypeRef<'_>>,
    turf: Option<TypeRef<'_>>,
    obj: Option<TypeRef<'_>>,
    mob: Option<TypeRef<'_>>,
) -> Option<&'static str> {
    if area.is_some_and(|a| ty.is_subtype_of(a.get())) {
        Some("area")
    } else if turf.is_some_and(|t| ty.is_subtype_of(t.get())) {
        Some("turf")
    } else if obj.is_some_and(|o| ty.is_subtype_of(o.get())) {
        Some("obj")
    } else if mob.is_some_and(|m| ty.is_subtype_of(m.get())) {
        Some("mob")
    } else {
        None
    }
}

fn extract_atom_types(
    tree: &ObjectTree,
    workspace_root: &Path,
    dme_dir: &Path,
    dme_rel_dir: &str,
) -> BTreeMap<String, TypeMeta> {
    let area = tree.find("/area");
    let turf = tree.find("/turf");
    let obj = tree.find("/obj");
    let mob = tree.find("/mob");

    let mut resource_cache: HashMap<(String, bool), Option<String>> = HashMap::new();
    let mut out = BTreeMap::new();

    for ty in tree.iter_types() {
        if ty.is_root() {
            continue;
        }
        let Some(kind) = classify_atom_kind(ty, area, turf, obj, mob) else {
            continue;
        };

        let parent = ty.parent_type_without_root().map(|p| p.path.clone());
        let name = ty.get_value("name").and_then(extract_string).filter(|s| !s.is_empty());
        let desc = ty.get_value("desc").and_then(extract_string).filter(|s| !s.is_empty());
        let icon = ty.get_value("icon").and_then(|v| {
            extract_icon_resource(v, workspace_root, dme_dir, dme_rel_dir, &mut resource_cache)
        });
        let icon_state = ty.get_value("icon_state").and_then(extract_string);
        let dir = ty.get_value("dir").and_then(extract_dir).filter(|&d| d != 2);
        let color = ty
            .get_value("color")
            .and_then(extract_string)
            .filter(|s| !s.is_empty());
        let alpha = ty
            .get_value("alpha")
            .and_then(extract_u8_clamped)
            .filter(|&a| a != 255);
        let layer = ty.get_value("layer").and_then(extract_finite_f32);
        let plane = ty.get_value("plane").and_then(extract_i32);
        let pixel_x = ty.get_value("pixel_x").and_then(extract_i32).filter(|&v| v != 0);
        let pixel_y = ty.get_value("pixel_y").and_then(extract_i32).filter(|&v| v != 0);
        let pixel_w = ty.get_value("pixel_w").and_then(extract_i32).filter(|&v| v != 0);
        let pixel_z = ty.get_value("pixel_z").and_then(extract_i32).filter(|&v| v != 0);
        let invisibility = ty
            .get_value("invisibility")
            .and_then(extract_i32)
            .filter(|&v| v != 0);
        let density = ty.get_value("density").and_then(extract_bool).unwrap_or(false);
        let opacity = ty.get_value("opacity").and_then(extract_bool).unwrap_or(false);

        let smoothing_flags = ty
            .get_value("smoothing_flags")
            .and_then(extract_i32)
            .filter(|&v| v != 0)
            .or_else(|| ty.get_value("smooth").and_then(extract_i32).filter(|&v| v != 0));

        let smoothing_groups = ty
            .get_value("smoothing_groups")
            .map(extract_stringified_list)
            .unwrap_or_default();

        let can_smooth_with = ty
            .get_value("can_smooth_with")
            .map(extract_stringified_list)
            .filter(|v| !v.is_empty())
            .or_else(|| {
                ty.get_value("canSmoothWith")
                    .map(extract_stringified_list)
                    .filter(|v| !v.is_empty())
            })
            .unwrap_or_default();

        let base_icon_state = ty
            .get_value("base_icon_state")
            .and_then(extract_string)
            .filter(|s| !s.is_empty());

        let greyscale_config = ty.get_value("greyscale_config").and_then(|v| {
            extract_greyscale_config(v, workspace_root, dme_dir, dme_rel_dir, &mut resource_cache)
        });

        let greyscale_colors = ty
            .get_value("greyscale_colors")
            .and_then(extract_string)
            .filter(|s| !s.is_empty());

        let piping_layer = ty.get_value("piping_layer").and_then(extract_i32);

        out.insert(
            ty.path.clone(),
            TypeMeta {
                parent,
                kind: kind.to_owned(),
                name,
                desc,
                icon,
                icon_state,
                dir,
                color,
                alpha,
                layer,
                plane,
                pixel_x,
                pixel_y,
                pixel_w,
                pixel_z,
                invisibility,
                density,
                opacity,
                smoothing_flags,
                smoothing_groups,
                can_smooth_with,
                base_icon_state,
                greyscale_config,
                greyscale_colors,
                piping_layer,
            },
        );
    }

    out
}

fn unwrap_term(expr: &Expression) -> Option<&Term> {
    let mut term = expr.as_term()?;
    let mut depth = 0usize;
    while let Term::Expr(inner) = term {
        depth += 1;
        if depth > 32 {
            return None;
        }
        term = inner.as_term()?;
    }
    Some(term)
}

fn unescape_dm_string(lit: &StringLiteral) -> String {
    if lit.is_raw() {
        return lit.as_str().to_owned();
    }
    let raw = lit.as_str();
    if !raw.contains('\\') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(&next) = chars.peek() else {
            break;
        };
        match next {
            '\\' | '"' | '\'' | '[' | ']' => {
                chars.next();
                out.push(next);
            }
            ' ' => {
                chars.next();
            }
            '\n' => {
                chars.next();
                while chars.peek().is_some_and(|ch| *ch == ' ' || *ch == '\t') {
                    chars.next();
                }
            }
            'x' | 'u' | 'U' => {
                let hex_len = match next {
                    'U' => 6,
                    'u' => 4,
                    _ => 2,
                };
                let ahead: String = chars.clone().skip(1).take(hex_len).collect();
                if ahead.len() == hex_len && ahead.chars().all(|ch| ch.is_ascii_hexdigit()) {
                    if let Some(decoded) = u32::from_str_radix(&ahead, 16).ok().and_then(char::from_u32) {
                        for _ in 0..=hex_len {
                            chars.next();
                        }
                        out.push(decoded);
                        continue;
                    }
                }
                chars.next();
                out.push(next);
            }
            ch if ch.is_ascii_alphabetic() => {
                let mut word = String::new();
                while let Some(&w) = chars.peek() {
                    if w.is_ascii_alphabetic() {
                        word.push(w);
                        chars.next();
                    } else {
                        break;
                    }
                }
                match word.as_str() {
                    "improper" | "proper" => {
                        if chars.peek() == Some(&' ') {
                            chars.next();
                        }
                    }
                    "n" => out.push('\n'),
                    "t" => out.push('\t'),
                    "r" => out.push('\r'),
                    w if w.starts_with('n') && !is_dm_text_macro(w) => {
                        out.push('\n');
                        out.push_str(&w[1..]);
                    }
                    w if w.starts_with('t') && !is_dm_text_macro(w) => {
                        out.push('\t');
                        out.push_str(&w[1..]);
                    }
                    w if is_dm_text_macro(w) => {
                        if chars.peek() == Some(&' ') {
                            chars.next();
                        }
                    }
                    w => out.push_str(w),
                }
            }
            other => {
                chars.next();
                out.push(other);
            }
        }
    }
    out
}

fn is_dm_text_macro(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "The"
            | "a"
            | "A"
            | "an"
            | "An"
            | "s"
            | "he"
            | "He"
            | "she"
            | "She"
            | "his"
            | "His"
            | "him"
            | "himself"
            | "herself"
            | "hers"
            | "th"
            | "icon"
            | "ref"
            | "roman"
            | "Roman"
            | "b"
            | "i"
            | "u"
            | "red"
            | "blue"
            | "green"
            | "black"
            | "white"
            | "yellow"
            | "font"
            | "bold"
            | "italic"
    )
}

fn extract_string(val: &VarValue) -> Option<String> {
    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::String(s) => Some(unescape_dm_string(s)),
            Constant::Null(_) => None,
            _ => None,
        };
    }
    let term = unwrap_term(val.expression.as_ref()?)?;
    match term {
        Term::String(s) => Some(unescape_dm_string(s)),
        _ => None,
    }
}

fn extract_finite_f32(val: &VarValue) -> Option<f32> {
    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::Float(f) if f.is_finite() => Some(if *f == 0.0 { 0.0 } else { *f }),
            _ => None,
        };
    }
    extract_expr_f32(val.expression.as_ref()?)
}

fn extract_expr_f32(expr: &Expression) -> Option<f32> {
    match expr {
        Expression::Base { term, follow } => {
            let mut val = match &term.elem {
                Term::Int(n) => *n as f32,
                Term::Float(f) if f.is_finite() => *f,
                Term::Expr(inner) => extract_expr_f32(inner)?,
                _ => return None,
            };
            for f in follow.iter() {
                match &f.elem {
                    Follow::Unary(UnaryOp::Neg) => val = -val,
                    _ => return None,
                }
            }
            val.is_finite().then_some(if val == 0.0 { 0.0 } else { val })
        }
        _ => None,
    }
}

fn extract_i32(val: &VarValue) -> Option<i32> {
    let f = extract_finite_f32(val)?;
    let clamped = f64::from(f)
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX));
    Some(clamped as i32)
}

fn extract_u8_clamped(val: &VarValue) -> Option<u8> {
    let f = extract_finite_f32(val)?;
    Some(f.round().clamp(0.0, 255.0) as u8)
}

fn extract_dir(val: &VarValue) -> Option<u8> {
    let f = extract_finite_f32(val)?;
    let rounded = f.round() as i32;
    if (f - rounded as f32).abs() > 1e-4 {
        return None;
    }
    match rounded {
        1 | 2 | 4 | 8 | 5 | 6 | 9 | 10 => Some(rounded as u8),
        _ => None,
    }
}

fn extract_bool(val: &VarValue) -> Option<bool> {
    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::Float(f) if f.is_finite() => Some(*f != 0.0),
            Constant::Null(_) => Some(false),
            _ => None,
        };
    }
    extract_expr_f32(val.expression.as_ref()?).map(|f| f != 0.0)
}

fn normalize_resource_path(
    workspace_root: &Path,
    dme_dir: &Path,
    dme_rel_dir: &str,
    raw: &str,
    require_icon_ext: bool,
    cache: &mut HashMap<(String, bool), Option<String>>,
) -> Option<String> {
    let key = (raw.to_owned(), require_icon_ext);
    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }
    let result = normalize_resource_path_uncached(
        workspace_root,
        dme_dir,
        dme_rel_dir,
        raw,
        require_icon_ext,
    );
    cache.insert(key, result.clone());
    result
}

fn normalize_resource_path_uncached(
    workspace_root: &Path,
    dme_dir: &Path,
    dme_rel_dir: &str,
    raw: &str,
    require_icon_ext: bool,
) -> Option<String> {
    let mut norm = raw.trim().replace('\\', "/");
    while let Some(stripped) = norm.strip_prefix("./") {
        norm = stripped.to_owned();
    }
    if norm.is_empty()
        || norm.len() > 512
        || norm.starts_with('/')
        || norm.contains(['\0', ':', '?', '#', '%'])
        || norm.chars().any(char::is_control)
    {
        return None;
    }
    if norm.split('/').any(|seg| matches!(seg, "" | "." | "..")) {
        return None;
    }
    if require_icon_ext {
        let lower = norm.to_ascii_lowercase();
        if !lower.ends_with(".dmi") && !lower.ends_with(".png") {
            return None;
        }
    }

    let candidate = if dme_rel_dir.is_empty() {
        norm
    } else if dme_dir.join(&norm).exists() {
        format!("{dme_rel_dir}/{norm}")
    } else if workspace_root.join(&norm).exists() {
        norm
    } else {
        format!("{dme_rel_dir}/{norm}")
    };

    resolve_sandboxed_path(workspace_root, &candidate).ok()?;
    Some(candidate)
}

fn extract_icon_resource(
    val: &VarValue,
    workspace_root: &Path,
    dme_dir: &Path,
    dme_rel_dir: &str,
    cache: &mut HashMap<(String, bool), Option<String>>,
) -> Option<String> {
    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::Resource(res) => {
                normalize_resource_path(workspace_root, dme_dir, dme_rel_dir, res.as_str(), true, cache)
            }
            Constant::Null(_) => None,
            _ => None,
        };
    }
    let term = unwrap_term(val.expression.as_ref()?)?;
    match term {
        Term::Resource(res) => {
            normalize_resource_path(workspace_root, dme_dir, dme_rel_dir, res, true, cache)
        }
        _ => None,
    }
}

fn extract_resource_or_string(
    val: &VarValue,
    workspace_root: &Path,
    dme_dir: &Path,
    dme_rel_dir: &str,
    require_icon_ext: bool,
    cache: &mut HashMap<(String, bool), Option<String>>,
) -> Option<String> {
    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::Resource(res) => normalize_resource_path(
                workspace_root,
                dme_dir,
                dme_rel_dir,
                res.as_str(),
                require_icon_ext,
                cache,
            ),
            Constant::String(s) => normalize_resource_path(
                workspace_root,
                dme_dir,
                dme_rel_dir,
                &unescape_dm_string(s),
                require_icon_ext,
                cache,
            ),
            _ => None,
        };
    }
    let term = unwrap_term(val.expression.as_ref()?)?;
    match term {
        Term::Resource(res) => normalize_resource_path(
            workspace_root,
            dme_dir,
            dme_rel_dir,
            res,
            require_icon_ext,
            cache,
        ),
        Term::String(s) => normalize_resource_path(
            workspace_root,
            dme_dir,
            dme_rel_dir,
            &unescape_dm_string(s),
            require_icon_ext,
            cache,
        ),
        _ => None,
    }
}

fn extract_greyscale_config(
    val: &VarValue,
    workspace_root: &Path,
    dme_dir: &Path,
    dme_rel_dir: &str,
    cache: &mut HashMap<(String, bool), Option<String>>,
) -> Option<String> {
    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::Prefab(pop) => Some(format_pop_path(pop)),
            Constant::Resource(res) => normalize_resource_path(
                workspace_root,
                dme_dir,
                dme_rel_dir,
                res.as_str(),
                false,
                cache,
            ),
            Constant::String(s) => {
                let text = unescape_dm_string(s);
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.starts_with('/') {
                    Some(trimmed.to_owned())
                } else {
                    normalize_resource_path(workspace_root, dme_dir, dme_rel_dir, trimmed, false, cache)
                }
            }
            Constant::Null(_) => None,
            _ => None,
        };
    }
    let term = unwrap_term(val.expression.as_ref()?)?;
    match term {
        Term::Prefab(prefab) => Some(format_ast_prefab_path(prefab)),
        Term::Resource(res) => {
            normalize_resource_path(workspace_root, dme_dir, dme_rel_dir, res, false, cache)
        }
        Term::String(s) => {
            let text = unescape_dm_string(s);
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else if trimmed.starts_with('/') {
                Some(trimmed.to_owned())
            } else {
                normalize_resource_path(workspace_root, dme_dir, dme_rel_dir, trimmed, false, cache)
            }
        }
        _ => None,
    }
}

fn format_pop_path(pop: &Pop) -> String {
    format!("/{}", pop.path.join("/"))
}

fn format_ast_prefab_path(prefab: &Prefab) -> String {
    let mut out = String::new();
    for (op, part) in &prefab.path {
        out.push(match op {
            PathOp::Slash => '/',
            PathOp::Dot => '.',
            PathOp::Colon => ':',
        });
        out.push_str(part);
    }
    out
}

fn stringify_constant_item(c: &Constant) -> Option<String> {
    match c {
        Constant::Float(f) if f.is_finite() => Some(format_dm_number(*f)),
        Constant::String(s) => {
            let text = unescape_dm_string(s);
            (!text.is_empty()).then_some(text)
        }
        Constant::Prefab(pop) => Some(format_pop_path(pop)),
        Constant::Resource(res) => {
            let norm = res.as_str().replace('\\', "/");
            (!norm.is_empty()).then_some(norm)
        }
        _ => None,
    }
}

fn stringify_expr_item(expr: &Expression) -> Option<String> {
    if let Expression::AssignOp {
        op: AssignOp::Assign,
        lhs,
        ..
    } = expr
    {
        return stringify_expr_item(lhs);
    }
    if let Some(n) = extract_expr_f32(expr) {
        return Some(format_dm_number(n));
    }
    let term = unwrap_term(expr)?;
    match term {
        Term::String(s) => {
            let text = unescape_dm_string(s);
            (!text.is_empty()).then_some(text)
        }
        Term::Prefab(prefab) => Some(format_ast_prefab_path(prefab)),
        Term::Resource(res) => {
            let norm = res.replace('\\', "/");
            (!norm.is_empty()).then_some(norm)
        }
        Term::Ident(id) => {
            let s = id.as_str();
            (!s.is_empty() && s != "null").then(|| s.to_owned())
        }
        _ => None,
    }
}

fn extract_stringified_list(val: &VarValue) -> Vec<String> {
    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::List(args) => args
                .iter()
                .filter_map(|(k, _)| stringify_constant_item(k))
                .collect(),
            Constant::Null(_) => Vec::new(),
            _ => Vec::new(),
        };
    }
    let Some(expr) = val.expression.as_ref() else {
        return Vec::new();
    };
    let Some(Term::List(items)) = unwrap_term(expr) else {
        return Vec::new();
    };
    items.iter().filter_map(stringify_expr_item).collect()
}

fn format_dm_number(f: f32) -> String {
    if !f.is_finite() {
        return "0".to_owned();
    }
    let normalized = if f == 0.0 { 0.0 } else { f };
    if normalized.fract() == 0.0 && normalized.abs() < 16_777_216.0 {
        format!("{}", normalized as i64)
    } else {
        let mut s = format!("{normalized}");
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        if s == "-0" {
            "0".to_owned()
        } else {
            s
        }
    }
}

fn format_dm_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn format_constant_literal(c: &Constant, depth: usize) -> String {
    if depth > 8 {
        return "null".to_owned();
    }
    match c {
        Constant::Null(_) => "null".to_owned(),
        Constant::Float(f) => format_dm_number(*f),
        Constant::String(s) => format_dm_string_literal(&unescape_dm_string(s)),
        Constant::Resource(res) => format!("'{}'", res.as_str().replace('\\', "/")),
        Constant::Prefab(pop) => {
            let base = format_pop_path(pop);
            if pop.vars.is_empty() {
                base
            } else {
                let vars: Vec<String> = pop
                    .vars
                    .iter()
                    .map(|(k, v)| format!("{k} = {}", format_constant_literal(v, depth + 1)))
                    .collect();
                format!("{base}{{{}}}", vars.join("; "))
            }
        }
        Constant::List(args) => format!("list({})", format_const_args(args, depth + 1)),
        Constant::Call(func, args) => {
            let name = match func {
                ConstFn::Icon => "icon",
                ConstFn::Matrix => "matrix",
                ConstFn::Newlist => "newlist",
                ConstFn::Sound => "sound",
                ConstFn::Filter => "filter",
                ConstFn::File => "file",
                ConstFn::Generator => "generator",
            };
            format!("{name}({})", format_const_args(args, depth + 1))
        }
        Constant::New { type_, args } => {
            let mut out = String::from("new");
            if let Some(pop) = type_ {
                out.push(' ');
                out.push_str(&format_pop_path(pop));
            }
            if let Some(args) = args {
                out.push('(');
                out.push_str(&format_const_args(args, depth + 1));
                out.push(')');
            }
            out
        }
    }
}

fn format_const_args(args: &Arguments, depth: usize) -> String {
    args.iter()
        .map(|(k, v)| match v {
            Some(val) => format!(
                "{} = {}",
                format_constant_literal(k, depth),
                format_constant_literal(val, depth)
            ),
            None => format_constant_literal(k, depth),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_expr_literal(expr: &Expression, depth: usize) -> Option<String> {
    if depth > 8 {
        return None;
    }
    if let Expression::AssignOp {
        op: AssignOp::Assign,
        lhs,
        rhs,
    } = expr
    {
        let k = match unwrap_term(lhs) {
            Some(Term::Ident(id)) => format_dm_string_literal(id.as_str()),
            _ => format_expr_literal(lhs, depth + 1)?,
        };
        let v = format_expr_literal(rhs, depth + 1)?;
        return Some(format!("{k} = {v}"));
    }
    if let Some(n) = extract_expr_f32(expr) {
        return Some(format_dm_number(n));
    }
    let term = unwrap_term(expr)?;
    match term {
        Term::Null => Some("null".to_owned()),
        Term::String(s) => Some(format_dm_string_literal(&unescape_dm_string(s))),
        Term::Resource(r) => Some(format!("'{}'", r.replace('\\', "/"))),
        Term::Prefab(prefab) => Some(format_ast_prefab_path(prefab)),
        Term::List(items) => {
            let rendered: Option<Vec<String>> = items
                .iter()
                .map(|e| format_expr_literal(e, depth + 1))
                .collect();
            Some(format!("list({})", rendered?.join(", ")))
        }
        Term::Ident(id) => Some(id.as_str().to_owned()),
        _ => None,
    }
}

fn format_var_default(val: &VarValue) -> String {
    if let Some(c) = val.constant.as_ref() {
        return format_constant_literal(c, 0);
    }
    if let Some(expr) = val.expression.as_ref() {
        if let Some(rendered) = format_expr_literal(expr, 0) {
            return rendered;
        }
        return "<expr>".to_owned();
    }
    "null".to_owned()
}

fn is_hidden_var_flags(flags: VarTypeFlags) -> bool {
    flags.is_tmp() || flags.is_const() || flags.is_static()
}

fn is_known_bool_var(var_name: &str) -> bool {
    matches!(
        var_name,
        "density"
            | "opacity"
            | "mouse_drop_zone"
            | "anchored"
            | "locked"
            | "bolted"
            | "welded"
            | "opened"
            | "emagged"
            | "enabled"
            | "disabled"
            | "active"
            | "powered"
            | "can_buckle"
    ) || var_name.starts_with("is_")
        || var_name.starts_with("has_")
        || var_name.starts_with("allow_")
}

fn is_bool_like_value(val: &VarValue) -> bool {
    match val.constant.as_ref() {
        Some(Constant::Float(f)) => *f == 0.0 || *f == 1.0,
        Some(Constant::Null(_)) | None => true,
        _ => false,
    }
}

fn infer_val_type(var_name: &str, decl: Option<&VarDeclaration>, val: &VarValue) -> &'static str {
    if var_name == "dir" {
        return "dir";
    }
    if var_name == "color" {
        return "color";
    }
    if is_known_bool_var(var_name) && is_bool_like_value(val) {
        return "bool";
    }

    // Check explicit DM var type annotations (e.g. `var/list/...`, `var/icon/...`, `as color`).
    if let Some(d) = decl {
        if let Some(first) = d.var_type.type_path.first() {
            if matches!(first.as_str(), "list" | "alist") {
                return "list";
            }
            if matches!(first.as_str(), "icon" | "sound") {
                return "resource";
            }
        }
        let it = d.var_type.input_type;
        if it.contains(InputType::COLOR) {
            return "color";
        }
        if it.contains(InputType::LIST) {
            return "list";
        }
        if it.contains(InputType::ICON) || it.contains(InputType::FILE) || it.contains(InputType::SOUND)
        {
            return "resource";
        }
        if it.contains(InputType::TEXT) || it.contains(InputType::MESSAGE) {
            return "text";
        }
        if it.contains(InputType::NUM) {
            return "number";
        }
    }

    // Detect boolean literals spelled `TRUE` / `FALSE` before constant-folding turned them into 1/0.
    if let Some(expr) = val.expression.as_ref() {
        if let Some(Term::Ident(id)) = unwrap_term(expr) {
            if matches!(id.as_str(), "TRUE" | "FALSE") {
                return "bool";
            }
        }
    }

    if let Some(c) = val.constant.as_ref() {
        return match c {
            Constant::String(_) => "text",
            Constant::Float(_) => "number",
            Constant::Resource(_) => "resource",
            Constant::Prefab(_) => "path",
            Constant::List(_) => "list",
            Constant::Call(ConstFn::Icon | ConstFn::File | ConstFn::Sound, _) => "resource",
            Constant::Null(_) => infer_null_var_type(var_name),
            _ => "any",
        };
    }

    if let Some(expr) = val.expression.as_ref() {
        if extract_expr_f32(expr).is_some() {
            return "number";
        }
        if let Some(term) = unwrap_term(expr) {
            return match term {
                Term::String(_) => "text",
                Term::Resource(_) => "resource",
                Term::Prefab(_) => "path",
                Term::List(_) => "list",
                Term::Null => infer_null_var_type(var_name),
                _ => "any",
            };
        }
        return "any";
    }

    infer_null_var_type(var_name)
}

fn infer_null_var_type(var_name: &str) -> &'static str {
    match var_name {
        "name" | "desc" | "icon_state" | "base_icon_state" | "gender" | "tag" | "screen_loc"
        | "maptext" | "suffix" | "text" | "greyscale_colors" => "text",
        _ => "null",
    }
}

fn build_type_vars_response(ty: TypeRef<'_>) -> TypeVarsResponse {
    let tree = ty.tree();
    let kind = classify_atom_kind(
        ty,
        tree.find("/area"),
        tree.find("/turf"),
        tree.find("/obj"),
        tree.find("/mob"),
    )
    .unwrap_or("unknown");

    let parent = ty.parent_type_without_root().map(|p| p.path.clone());

    // Collect inheritance chain from root-most ancestor down to `ty` (excluding global root).
    let mut chain: Vec<TypeRef<'_>> = ty
        .iter_parent_types()
        .filter(|t| !t.is_root())
        .collect();
    chain.reverse();

    // Track (effective_value, declared_on, declaration) for each var along the chain.
    let mut collected: HashMap<&str, (&VarValue, &str, Option<&VarDeclaration>)> = HashMap::new();
    for ancestor in &chain {
        for (name, tvar) in ancestor.vars.iter() {
            let entry = collected
                .entry(name.as_str())
                .or_insert((&tvar.value, ancestor.path.as_str(), tvar.declaration.as_deref()));
            entry.0 = &tvar.value;
            if let Some(decl) = tvar.declaration.as_deref() {
                if entry.2.is_none() {
                    entry.1 = ancestor.path.as_str();
                    entry.2 = Some(decl);
                }
            }
        }
    }

    let mut vars: Vec<TypeVarMeta> = collected
        .into_iter()
        .filter_map(|(name, (val, declared_on, decl))| {
            if decl.is_some_and(|d| is_hidden_var_flags(d.var_type.flags)) {
                return None;
            }
            let val_type = infer_val_type(name, decl, val);
            Some(TypeVarMeta {
                name: name.to_owned(),
                default: format_var_default(val),
                declared_on: declared_on.to_owned(),
                val_type: val_type.to_owned(),
            })
        })
        .collect();

    vars.sort_by(|a, b| a.name.cmp(&b.name));

    TypeVarsResponse {
        path: ty.path.clone(),
        parent,
        kind: kind.to_owned(),
        vars,
    }
}

fn build_snapshot(dme_rel: &str, tree: &ObjectTree) -> ProjectIndexSnapshot {
    let area = tree.find("/area");
    let turf = tree.find("/turf");
    let obj = tree.find("/obj");
    let mob = tree.find("/mob");

    // Memoize inherited `(defaults, hidden_var_names)` per type path by walking parent-first.
    let mut memo: HashMap<String, (HashMap<String, String>, HashSet<String>)> = HashMap::new();
    let mut types = HashMap::new();

    fn compute_defaults(
        ty: TypeRef<'_>,
        memo: &mut HashMap<String, (HashMap<String, String>, HashSet<String>)>,
        visiting: &mut HashSet<String>,
    ) -> (HashMap<String, String>, HashSet<String>) {
        if ty.is_root() {
            return (HashMap::new(), HashSet::new());
        }
        if let Some(cached) = memo.get(&ty.path) {
            return cached.clone();
        }
        if !visiting.insert(ty.path.clone()) {
            return (HashMap::new(), HashSet::new());
        }
        let (mut defaults, mut hidden) = match ty.parent_type_without_root() {
            Some(parent) => compute_defaults(parent, memo, visiting),
            None => (HashMap::new(), HashSet::new()),
        };
        for (name, tvar) in ty.vars.iter() {
            if tvar
                .declaration
                .as_deref()
                .is_some_and(|d| is_hidden_var_flags(d.var_type.flags))
            {
                hidden.insert(name.clone());
                defaults.remove(name);
                continue;
            }
            if hidden.contains(name) {
                continue;
            }
            defaults.insert(name.clone(), format_var_default(&tvar.value));
        }
        visiting.remove(&ty.path);
        memo.insert(ty.path.clone(), (defaults.clone(), hidden.clone()));
        (defaults, hidden)
    }

    let mut visiting = HashSet::new();
    for ty in tree.iter_types() {
        if ty.is_root() {
            continue;
        }
        let Some(kind) = classify_atom_kind(ty, area, turf, obj, mob) else {
            continue;
        };
        let (defaults, _) = compute_defaults(ty, &mut memo, &mut visiting);
        let parent = ty.parent_type_without_root().map(|p| p.path.clone());
        types.insert(
            ty.path.clone(),
            TypeVarSnapshot {
                kind: kind.to_owned(),
                parent,
                defaults,
            },
        );
    }

    ProjectIndexSnapshot {
        dme: dme_rel.to_owned(),
        types,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_http;

    fn write_fixture_project(root: &Path) {
        std::fs::create_dir_all(root.join("icons/turf")).unwrap();
        std::fs::create_dir_all(root.join("icons/obj")).unwrap();
        std::fs::create_dir_all(root.join("code")).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();

        // Placeholder icon files so resource checks and canonicalization succeed.
        std::fs::write(root.join("icons/turf/floors.dmi"), b"placeholder").unwrap();
        std::fs::write(root.join("icons/turf/walls.dmi"), b"placeholder").unwrap();
        std::fs::write(root.join("icons/obj/pipes.dmi"), b"placeholder").unwrap();
        std::fs::write(root.join("icons/obj/jumpsuit.dmi"), b"placeholder").unwrap();

        std::fs::write(
            root.join("dmrun.json"),
            r#"{"defines": ["CUSTOM_DEFINE", "CUSTOM_PLANE=-2"]}"#,
        )
        .unwrap();

        std::fs::write(
            root.join("station.dme"),
            r#"
#include "code/types.dm"
"#,
        )
        .unwrap();

        // Deeper DME to verify discovery ordering (shallowest root .dme wins).
        std::fs::write(root.join("sub/other.dme"), "/turf/sub_only\n").unwrap();

        std::fs::write(
            root.join("code/types.dm"),
            r##"
#define SMOOTH_BITMASK 1
#define SMOOTH_GROUP_WALLS 2
#define SMOOTH_GROUP_CLOSED 3

/datum/greyscale_config/jumpsuit
	var/json_config = 'code/jumpsuit.json'
	var/icon_file = 'icons/obj/jumpsuit.dmi'

/area/station
	name = "\improper Station Area"
	icon = 'icons/turf/floors.dmi'
	icon_state = "area_overlay"

/turf/open
	icon = 'icons/turf/floors.dmi'
	icon_state = "plating"
	layer = 2.0
	plane = CUSTOM_PLANE

/turf/open/floor
	name = "steel floor"
	desc = "A shiny \"steel\" floor."
	icon_state = "floor"
	color = "#aabbcc"
	alpha = 200
	pixel_x = 4
	pixel_y = -2
	pixel_w = 1
	pixel_z = 3

/turf/closed/wall
	name = "wall"
	icon = 'icons/turf/walls.dmi'
	icon_state = "wall-0"
	base_icon_state = "wall"
	density = 1
	opacity = 1
	smoothing_flags = SMOOTH_BITMASK
	smoothing_groups = list(SMOOTH_GROUP_WALLS, SMOOTH_GROUP_CLOSED)
	canSmoothWith = list(/turf/closed/wall, SMOOTH_GROUP_WALLS)

/obj/machinery/pipe
	name = "atmos pipe"
	icon = 'icons/obj/pipes.dmi'
	icon_state = "pipe"
	dir = 4
	layer = 2.5
	invisibility = 10
	var/piping_layer = 3
	var/locked = TRUE
	var/id_tag = "main_loop"
	var/list/req_access = list(1, 2)
	var/obj/linked = null
	var/tmp/runtime_scratch = 99
	var/const/MAX_PRESSURE = 5000

/obj/item/clothing/jumpsuit
	name = "jumpsuit"
	icon = 'icons/obj/jumpsuit.dmi'
	icon_state = "jumpsuit"
	greyscale_config = /datum/greyscale_config/jumpsuit
	greyscale_colors = "#ff0000#00ff00"
	#ifdef CUSTOM_DEFINE
	color = rgb(16, 32, 48)
	#endif

/mob/living/crew
	name = "Crewmember"
	icon = 'icons/obj/jumpsuit.dmi'
	icon_state = "human"
"##,
        )
        .unwrap();
    }

    #[test]
    fn discovers_dmes_preferring_shallowest_then_alphabetical() {
        // When root `.dme` files exist, discovery short-circuits at depth 0.
        let ws_root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(ws_root.path().join("deep/nested")).unwrap();
        std::fs::write(ws_root.path().join("deep/nested/aaa.dme"), "").unwrap();
        std::fs::write(ws_root.path().join("zeta.dme"), "").unwrap();
        std::fs::write(ws_root.path().join("alpha.dme"), "").unwrap();

        let resp = dispatch_http("GET", "/api/v1/atelier/project/dmes", "", b"", ws_root.path()).unwrap();
        assert_eq!(resp.status, 200);
        let parsed: DmeListResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(parsed.dmes, vec!["alpha.dme", "zeta.dme"]);
        assert_eq!(parsed.default.as_deref(), Some("alpha.dme"));

        // Without root `.dme` files, discovery orders shallowest-first then alphabetically.
        let ws_nested = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(ws_nested.path().join("deep/nested")).unwrap();
        std::fs::create_dir_all(ws_nested.path().join("sub")).unwrap();
        std::fs::write(ws_nested.path().join("deep/nested/aaa.dme"), "").unwrap();
        std::fs::write(ws_nested.path().join("sub/zeta.dme"), "").unwrap();
        std::fs::write(ws_nested.path().join("sub/alpha.dme"), "").unwrap();

        let resp2 = dispatch_http("GET", "/api/v1/atelier/project/dmes", "", b"", ws_nested.path()).unwrap();
        assert_eq!(resp2.status, 200);
        let parsed2: DmeListResponse = serde_json::from_slice(&resp2.body).unwrap();
        assert_eq!(
            parsed2.dmes,
            vec!["sub/alpha.dme", "sub/zeta.dme", "deep/nested/aaa.dme"]
        );
        assert_eq!(parsed2.default.as_deref(), Some("sub/alpha.dme"));
    }

    #[test]
    fn discover_dmes_prefers_station_over_hello_bench_and_test() {
        let ws = tempfile::tempdir().unwrap();
        for rel in [
            "examples/bench/bench.dme",
            "examples/sync/test.dme",
            "examples/hello/hello.dme",
            "examples/station-starter/station.dme",
            "tests/native/qa_world.dme",
        ] {
            let full = ws.path().join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, "// dme\n").unwrap();
        }

        let discovered = discover_dmes(ws.path());
        assert_eq!(
            discovered.default.as_deref(),
            Some("examples/station-starter/station.dme")
        );
        assert_eq!(
            discovered.dmes,
            vec![
                "examples/station-starter/station.dme",
                "examples/hello/hello.dme",
                "examples/bench/bench.dme",
                "examples/sync/test.dme",
                "tests/native/qa_world.dme",
            ]
        );
    }

    #[test]
    fn indexes_atom_metadata_inheritance_smoothing_and_gags() {
        let ws = tempfile::tempdir().unwrap();
        write_fixture_project(ws.path());

        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/project/index",
            "",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);

        let idx: ProjectIndexV2 = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(idx.format, "dmrun-atelier-project-v2");
        assert_eq!(idx.dme, "station.dme");
        assert_eq!(idx.type_count, idx.types.len());

        // Root atom types must be present.
        for root_atom in ["/area", "/turf", "/obj", "/mob"] {
            assert!(idx.types.contains_key(root_atom), "missing {root_atom}");
        }
        // Non-atom datum must NOT be in ProjectIndexV2.types.
        assert!(!idx.types.contains_key("/datum/greyscale_config/jumpsuit"));

        // Area unescaping `\improper `.
        let area = &idx.types["/area/station"];
        assert_eq!(area.kind, "area");
        assert_eq!(area.parent.as_deref(), Some("/area"));
        assert_eq!(area.name.as_deref(), Some("Station Area"));
        assert_eq!(area.icon.as_deref(), Some("icons/turf/floors.dmi"));
        assert_eq!(area.icon_state.as_deref(), Some("area_overlay"));

        // Turf inheritance (icon & plane inherited from /turf/open, dmrun.json define applied!).
        let floor = &idx.types["/turf/open/floor"];
        assert_eq!(floor.kind, "turf");
        assert_eq!(floor.parent.as_deref(), Some("/turf/open"));
        assert_eq!(floor.icon.as_deref(), Some("icons/turf/floors.dmi"));
        assert_eq!(floor.icon_state.as_deref(), Some("floor"));
        assert_eq!(floor.desc.as_deref(), Some("A shiny \"steel\" floor."));
        assert_eq!(floor.color.as_deref(), Some("#aabbcc"));
        assert_eq!(floor.alpha, Some(200));
        assert_eq!(floor.layer, Some(2.0));
        assert_eq!(floor.plane, Some(-2));
        assert_eq!(floor.pixel_x, Some(4));
        assert_eq!(floor.pixel_y, Some(-2));
        assert_eq!(floor.pixel_w, Some(1));
        assert_eq!(floor.pixel_z, Some(3));
        assert_eq!(floor.dir, None); // default dir=2 omitted

        // Smoothing & density/opacity on wall.
        let wall = &idx.types["/turf/closed/wall"];
        assert!(wall.density);
        assert!(wall.opacity);
        assert_eq!(wall.base_icon_state.as_deref(), Some("wall"));
        assert_eq!(wall.smoothing_flags, Some(1));
        assert_eq!(wall.smoothing_groups, vec!["2", "3"]);
        assert_eq!(wall.can_smooth_with, vec!["/turf/closed/wall", "2"]);

        // Obj with dir, layer, invisibility, piping_layer.
        let pipe = &idx.types["/obj/machinery/pipe"];
        assert_eq!(pipe.kind, "obj");
        assert_eq!(pipe.dir, Some(4));
        assert_eq!(pipe.layer, Some(2.5));
        assert_eq!(pipe.invisibility, Some(10));
        assert_eq!(pipe.piping_layer, Some(3));
        assert_eq!(pipe.alpha, None); // default 255 omitted

        // GAGS & #ifdef CUSTOM_DEFINE + rgb() folding.
        let suit = &idx.types["/obj/item/clothing/jumpsuit"];
        assert_eq!(
            suit.greyscale_config.as_deref(),
            Some("/datum/greyscale_config/jumpsuit")
        );
        assert_eq!(suit.greyscale_colors.as_deref(), Some("#ff0000#00ff00"));
        assert_eq!(suit.color.as_deref(), Some("#102030"));

        // Verify compact JSON omission of default fields.
        let raw_json: Value = serde_json::from_slice(&resp.body).unwrap();
        let floor_obj = raw_json["types"]["/turf/open/floor"].as_object().unwrap();
        assert!(!floor_obj.contains_key("dir"));
        assert!(!floor_obj.contains_key("density"));
        assert!(!floor_obj.contains_key("opacity"));
        assert!(!floor_obj.contains_key("smoothing_groups"));
        assert!(!floor_obj.contains_key("invisibility"));

        // Verify GAGS typepath helper resolves json_config + icon_file from ObjectTree.
        let resolved =
            resolve_gags_config_typepath(ws.path(), "/datum/greyscale_config/jumpsuit").unwrap();
        assert_eq!(resolved.0, "code/jumpsuit.json");
        assert_eq!(resolved.1.as_deref(), Some("icons/obj/jumpsuit.dmi"));
    }

    #[test]
    fn type_vars_and_batch_endpoint_walk_inheritance_and_infer_types() {
        let ws = tempfile::tempdir().unwrap();
        write_fixture_project(ws.path());

        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/project/type",
            "path=/obj/machinery/pipe",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let tv: TypeVarsResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(tv.path, "/obj/machinery/pipe");
        assert_eq!(tv.kind, "obj");

        let by_name: HashMap<&str, &TypeVarMeta> =
            tv.vars.iter().map(|v| (v.name.as_str(), v)).collect();
        assert_eq!(by_name["dir"].val_type, "dir");
        assert_eq!(by_name["dir"].default, "4");
        assert_eq!(by_name["dir"].declared_on, "/atom");

        assert_eq!(by_name["color"].val_type, "color");
        assert_eq!(by_name["icon"].val_type, "resource");
        assert_eq!(by_name["icon"].default, "'icons/obj/pipes.dmi'");
        assert_eq!(by_name["locked"].val_type, "bool");
        assert_eq!(by_name["locked"].default, "1");
        assert_eq!(by_name["id_tag"].val_type, "text");
        assert_eq!(by_name["id_tag"].default, "\"main_loop\"");
        assert_eq!(by_name["id_tag"].declared_on, "/obj/machinery/pipe");
        assert_eq!(by_name["req_access"].val_type, "list");
        assert_eq!(by_name["req_access"].default, "list(1, 2)");
        assert_eq!(by_name["piping_layer"].val_type, "number");
        assert_eq!(by_name["piping_layer"].default, "3");
        assert_eq!(by_name["linked"].val_type, "null");
        assert_eq!(by_name["linked"].default, "null");

        // tmp and const vars must be excluded.
        assert!(!by_name.contains_key("runtime_scratch"));
        assert!(!by_name.contains_key("MAX_PRESSURE"));
        assert!(!by_name.contains_key("type"));

        // Unknown type returns 404.
        let missing = dispatch_http(
            "GET",
            "/api/v1/atelier/project/type",
            "path=/obj/does/not/exist",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(missing.status, 404);

        // Batch endpoint POST project/types-vars.
        let batch_body = serde_json::to_vec(&serde_json::json!({
            "paths": ["/turf/open/floor", "/obj/machinery/pipe", "/obj/missing"]
        }))
        .unwrap();
        let batch_resp = dispatch_http(
            "POST",
            "/api/v1/atelier/project/types-vars",
            "",
            &batch_body,
            ws.path(),
        )
        .unwrap();
        assert_eq!(batch_resp.status, 200);
        let parsed: TypesVarsBatchResponse = serde_json::from_slice(&batch_resp.body).unwrap();
        assert_eq!(parsed.dme, "station.dme");
        assert!(parsed.types.contains_key("/turf/open/floor"));
        assert!(parsed.types.contains_key("/obj/machinery/pipe"));
        assert!(!parsed.types.contains_key("/obj/missing"));
    }

    #[test]
    fn lookup_type_defaults_and_cache_refresh_work() {
        let ws = tempfile::tempdir().unwrap();
        write_fixture_project(ws.path());

        let snap = lookup_type_defaults(ws.path(), None).unwrap();
        assert_eq!(snap.dme, "station.dme");
        let pipe = snap.types.get("/obj/machinery/pipe").unwrap();
        assert_eq!(pipe.kind, "obj");
        assert_eq!(pipe.defaults.get("dir").map(String::as_str), Some("4"));
        assert_eq!(
            pipe.defaults.get("name").map(String::as_str),
            Some("\"atmos pipe\"")
        );
        assert_eq!(
            pipe.defaults.get("icon_state").map(String::as_str),
            Some("\"pipe\"")
        );
        assert!(!pipe.defaults.contains_key("runtime_scratch"));

        // Modify included DM file & force refresh via ?refresh=1.
        std::fs::write(
            ws.path().join("code/types.dm"),
            "/turf/updated_floor\n\ticon = 'icons/turf/floors.dmi'\n\ticon_state = \"fresh\"\n",
        )
        .unwrap();
        let refreshed = dispatch_http(
            "GET",
            "/api/v1/atelier/project/index",
            "refresh=1",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(refreshed.status, 200);
        let idx: ProjectIndexV2 = serde_json::from_slice(&refreshed.body).unwrap();
        assert!(idx.types.contains_key("/turf/updated_floor"));
        assert!(!idx.types.contains_key("/obj/machinery/pipe"));
    }

    #[test]
    fn lenient_mode_returns_tree_despite_minor_diagnostics_and_rejects_sandbox_escape() {
        let ws = tempfile::tempdir().unwrap();
        std::fs::write(
            ws.path().join("broken.dme"),
            r#"
#include "missing_nonexistent_file.dm"
/turf/still_parsed
	name = "Surviving Turf"
	layer = 2.2
"#,
        )
        .unwrap();

        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/project/index",
            "dme=broken.dme",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let idx: ProjectIndexV2 = serde_json::from_slice(&resp.body).unwrap();
        assert!(idx.types.contains_key("/turf/still_parsed"));
        assert!(!idx.warnings.is_empty(), "expected warning for missing include");

        // Sandbox escape in `dme` query param is rejected with 403.
        let evil = dispatch_http(
            "GET",
            "/api/v1/atelier/project/index",
            "dme=../../etc/passwd.dme",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(evil.status, 403);
    }

    #[test]
    fn real_repo_live_qa_world_dme_indexes_cleanly() {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let resp = dispatch_http(
            "GET",
            "/api/v1/atelier/project/index",
            "dme=tests/native/live_qa_world/qa_world.dme",
            b"",
            &repo_root,
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let idx: ProjectIndexV2 = serde_json::from_slice(&resp.body).unwrap();
        let crate_meta = idx.types.get("/obj/qa_crate").expect("expected /obj/qa_crate");
        assert_eq!(crate_meta.kind, "obj");
        assert_eq!(
            crate_meta.icon.as_deref(),
            Some("tests/native/live_qa_world/sprites.dmi")
        );
        assert_eq!(crate_meta.icon_state.as_deref(), Some("crate"));
        assert_eq!(crate_meta.layer, Some(4.0));
    }

    #[test]
    fn enforces_limits_handles_smooth_fallback_parent_type_and_lru_eviction() {
        let ws = tempfile::tempdir().unwrap();
        std::fs::write(
            ws.path().join("legacy.dme"),
            r#"
/turf/custom_base
	icon_state = "base_state"

/turf/custom_child
	parent_type = /turf/custom_base
	smooth = 2
	can_smooth_with = list(/turf/custom_base, "group_a")
"#,
        )
        .unwrap();

        let resp = dispatch_http("GET", "/api/v1/atelier/project/index", "", b"", ws.path()).unwrap();
        assert_eq!(resp.status, 200);
        let idx: ProjectIndexV2 = serde_json::from_slice(&resp.body).unwrap();
        let child = &idx.types["/turf/custom_child"];
        assert_eq!(child.parent.as_deref(), Some("/turf/custom_base"));
        assert_eq!(child.icon_state.as_deref(), Some("base_state"));
        assert_eq!(child.smoothing_flags, Some(2));
        assert_eq!(child.can_smooth_with, vec!["/turf/custom_base", "group_a"]);

        // POST project/types-vars rejects > 64 paths.
        let paths: Vec<String> = (0..65).map(|i| format!("/obj/t{i}")).collect();
        let body = serde_json::to_vec(&serde_json::json!({ "paths": paths })).unwrap();
        let err_resp = dispatch_http(
            "POST",
            "/api/v1/atelier/project/types-vars",
            "",
            &body,
            ws.path(),
        )
        .unwrap();
        assert_eq!(err_resp.status, 400);

        // Method not allowed on GET project/types-vars.
        let mna = dispatch_http(
            "GET",
            "/api/v1/atelier/project/types-vars",
            "",
            b"",
            ws.path(),
        )
        .unwrap();
        assert_eq!(mna.status, 405);

        // Exercise LRU cache cap (<= 4 cached workspaces across 5 distinct temp workspaces).
        let dirs: Vec<_> = (0..5).map(|_| tempfile::tempdir().unwrap()).collect();
        for (i, d) in dirs.iter().enumerate() {
            std::fs::write(d.path().join(format!("ws{i}.dme")), format!("/turf/t{i}\n")).unwrap();
            let r = dispatch_http("GET", "/api/v1/atelier/project/index", "", b"", d.path()).unwrap();
            assert_eq!(r.status, 200);
        }
        let guard = project_cache().lock().unwrap();
        assert!(guard.len() <= MAX_CACHED_PROJECTS);
    }
}
