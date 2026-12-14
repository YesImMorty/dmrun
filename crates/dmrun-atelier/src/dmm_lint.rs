//! SS13 engineering map linter (`.dme` type/var cross-check, stack integrity,
//! hull/atmos breach heuristic, APC coverage, pipe/cable connectivity).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::dmm_edit::syntax::MAX_COORD;
use crate::dmm_inspector::{parse_dmm_file, ParsedDmm};
use crate::project_index::ProjectIndexSnapshot;
use crate::{
    error_response, json_error, json_ok, resolve_sandboxed_path, AtelierHttpResponse, DmmPrefabDto,
};

const LINT_BODY_LIMIT: usize = 1024 * 1024;
const DEFAULT_MAX_ISSUES: usize = 500;
const HARD_MAX_ISSUES: usize = 2000;
const MAX_DANGLING_PIPE_ISSUES: usize = 200;

/// Built-in DM / BYOND / SS13 atom variables skipped by `unknown_var` when absent
/// from an index snapshot's explicit defaults table.
const BUILTIN_ATOM_VARS: &[&str] = &[
    "name",
    "desc",
    "icon",
    "icon_state",
    "dir",
    "color",
    "alpha",
    "layer",
    "plane",
    "pixel_x",
    "pixel_y",
    "pixel_w",
    "pixel_z",
    "tag",
    "id",
    "req_access",
    "req_one_access",
    "density",
    "opacity",
    "invisibility",
    "luminosity",
    "gender",
    "suffix",
    "maptext",
    "maptext_width",
    "maptext_height",
    "maptext_x",
    "maptext_y",
    "step_x",
    "step_y",
    "bound_x",
    "bound_y",
    "bound_width",
    "bound_height",
    "glide_size",
    "appearance_flags",
    "blend_mode",
    "mouse_opacity",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LintRequest {
    path: String,
    #[serde(default)]
    z: Option<u32>,
    #[serde(default)]
    dme: Option<String>,
    #[serde(default)]
    max_issues: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LintIssue {
    pub code: String,
    pub severity: String,
    pub message: String,
    pub x: u32,
    pub y: u32,
    pub z: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LintSummary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LintResponse {
    pub path: String,
    pub z: u32,
    pub issues: Vec<LintIssue>,
    pub summary: LintSummary,
}

/// Dispatch `POST /api/v1/atelier/dmm/lint`.
pub(crate) fn dispatch(body: &[u8], workspace_root: &Path) -> AtelierHttpResponse {
    if body.len() > LINT_BODY_LIMIT {
        return json_error(413, "dmm/lint request exceeds 1 MiB");
    }
    let result = serde_json::from_slice::<LintRequest>(body)
        .map_err(anyhow::Error::from)
        .and_then(|req| run_lint_request(req, workspace_root));
    result.unwrap_or_else(error_response)
}

fn run_lint_request(req: LintRequest, workspace_root: &Path) -> Result<AtelierHttpResponse> {
    ensure!(
        req.path.len() <= 2048
            && req.path.trim() == req.path
            && !req.path.chars().any(char::is_control),
        "invalid DMM file name"
    );
    let full = resolve_sandboxed_path(workspace_root, &req.path)?;
    let is_dmm = |p: &Path| {
        p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dmm"))
    };
    ensure!(
        is_dmm(Path::new(&req.path)) && is_dmm(&full),
        "expected a .dmm file"
    );

    let z = req.z.unwrap_or(1);
    ensure!((1..=MAX_COORD).contains(&z), "invalid z coordinate");
    let max_issues = req
        .max_issues
        .unwrap_or(DEFAULT_MAX_ISSUES)
        .clamp(1, HARD_MAX_ISSUES);

    let dmm = parse_dmm_file(&full)?;
    let index = crate::project_index::lookup_type_defaults(workspace_root, req.dme.as_deref());
    let response = lint_parsed_dmm(&dmm, &req.path, z, index.as_deref(), max_issues)?;
    Ok(json_ok(&response))
}

#[derive(Debug, Clone)]
struct StaticIssueTemplate {
    code: &'static str,
    severity: &'static str,
    message: String,
    path: Option<String>,
}

struct KeyFacts<'a> {
    area_path: Option<&'a str>,
    is_space_turf: bool,
    is_open_passable_floor: bool,
    is_solid_wall_turf: bool,
    is_indoor_area: bool,
    has_airtight_barrier: bool,
    has_apc: bool,
    has_atmos_connector: bool,
    straight_pipes: Vec<(&'a str, u8)>,
    static_errors: Vec<StaticIssueTemplate>,
    static_warnings: Vec<StaticIssueTemplate>,
    static_infos: Vec<StaticIssueTemplate>,
}

#[derive(Default)]
struct AreaStats {
    floor_count: usize,
    first_floor: Option<(u32, u32)>,
    has_apc: bool,
}

fn path_is_or_under(lower_path: &str, prefix: &str) -> bool {
    lower_path == prefix
        || (lower_path.len() > prefix.len()
            && lower_path.starts_with(prefix)
            && lower_path.as_bytes()[prefix.len()] == b'/')
}

fn is_valid_dir(dir: i32) -> bool {
    matches!(dir, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10)
}

fn is_space_turf(turf: &str) -> bool {
    let t = turf.to_ascii_lowercase();
    path_is_or_under(&t, "/turf/open/space")
        || path_is_or_under(&t, "/turf/space")
        || path_is_or_under(&t, "/turf/baseturf")
}

fn is_solid_wall_turf(turf: &str) -> bool {
    let t = turf.to_ascii_lowercase();
    if is_space_turf(&t) || t.contains("floor") || t.contains("plating") {
        return false;
    }
    path_is_or_under(&t, "/turf/closed/wall")
        || path_is_or_under(&t, "/turf/simulated/wall")
        || (t.contains("wall") && !path_is_or_under(&t, "/turf/open"))
}

fn is_open_passable_floor(turf: &str) -> bool {
    let t = turf.to_ascii_lowercase();
    if t == "/turf"
        || is_space_turf(&t)
        || path_is_or_under(&t, "/turf/closed")
        || path_is_or_under(&t, "/turf/template_noop")
    {
        return false;
    }
    !(t.contains("wall")
        || t.contains("window")
        || t.contains("closed")
        || t.contains("space")
        || t.contains("shuttle")
        || t.contains("grille"))
}

fn is_indoor_area(area: &str) -> bool {
    let a = area.to_ascii_lowercase();
    !(path_is_or_under(&a, "/area/space")
        || path_is_or_under(&a, "/area/shuttle")
        || path_is_or_under(&a, "/area/template_noop")
        || path_is_or_under(&a, "/area/ruin/space"))
}

fn is_powered_indoor_area(area: &str) -> bool {
    if !is_indoor_area(area) {
        return false;
    }
    let a = area.to_ascii_lowercase();
    !(a == "/area"
        || a.contains("maintenance")
        || a.contains("/maint")
        || a.contains("centcom")
        || a.contains("shuttle")
        || a.contains("holodeck")
        || a.contains("space")
        || a.contains("unpowered")
        || a.contains("ruin"))
}

fn is_airtight_barrier_obj(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("airlock")
        || p.contains("window")
        || p.contains("windoor")
        || p.contains("firelock")
        || p.contains("firedoor")
        || p.contains("poddoor")
        || p.contains("blast")
        || p.contains("wall")
        || p.contains("mineral_door")
        || p.contains("forcefield")
}

fn is_apc_obj(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    path_is_or_under(&p, "/obj/machinery/power/apc")
}

fn is_simple_straight_pipe(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    path_is_or_under(&p, "/obj/machinery/atmospherics/pipe/smart/simple")
        || path_is_or_under(&p, "/obj/machinery/atmospherics/pipe/simple")
}

fn is_atmos_connector_obj(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("pipe")
        || p.contains("pump")
        || p.contains("vent")
        || p.contains("scrubber")
        || p.contains("manifold")
        || p.contains("port")
        || p.contains("connector")
        || p.contains("valve")
        || p.contains("filter")
        || p.contains("mixer")
        || p.contains("injector")
        || p.contains("meter")
        || p.contains("heat_exchanger")
        || p.contains("atmospherics")
}

fn pipe_connection_offsets(dir: u8) -> &'static [(i32, i32, &'static str)] {
    match dir {
        1 | 2 => &[(0, 1, "north"), (0, -1, "south")],
        4 | 8 => &[(1, 0, "east"), (-1, 0, "west")],
        5 => &[(0, 1, "north"), (1, 0, "east")],
        6 => &[(0, -1, "south"), (1, 0, "east")],
        9 => &[(0, 1, "north"), (-1, 0, "west")],
        10 => &[(0, -1, "south"), (-1, 0, "west")],
        _ => &[],
    }
}

fn analyze_key<'a>(
    stack: &'a [DmmPrefabDto],
    index: Option<&ProjectIndexSnapshot>,
) -> KeyFacts<'a> {
    let mut turf_count = 0usize;
    let mut area_count = 0usize;
    let mut turf_path: Option<&'a str> = None;
    let mut area_path: Option<&'a str> = None;
    let mut second_turf: Option<&'a str> = None;
    let mut second_area: Option<&'a str> = None;

    let mut has_airtight_barrier = false;
    let mut has_apc = false;
    let mut has_atmos_connector = false;
    let mut straight_pipes = Vec::new();

    let mut static_errors = Vec::new();
    let mut static_warnings = Vec::new();
    let mut static_infos = Vec::new();

    for p in stack {
        match p.kind.as_str() {
            "turf" => {
                turf_count += 1;
                if turf_path.is_none() {
                    turf_path = Some(p.path.as_str());
                } else if second_turf.is_none() {
                    second_turf = Some(p.path.as_str());
                }
            }
            "area" => {
                area_count += 1;
                if area_path.is_none() {
                    area_path = Some(p.path.as_str());
                } else if second_area.is_none() {
                    second_area = Some(p.path.as_str());
                }
            }
            "obj" => {
                if is_airtight_barrier_obj(&p.path) {
                    has_airtight_barrier = true;
                }
                if is_apc_obj(&p.path) {
                    has_apc = true;
                }
                if is_atmos_connector_obj(&p.path) {
                    has_atmos_connector = true;
                }
                if is_simple_straight_pipe(&p.path) {
                    let dir = p
                        .vars
                        .iter()
                        .rev()
                        .find(|v| v.key == "dir")
                        .and_then(|v| v.value.trim().parse::<u8>().ok())
                        .unwrap_or(2);
                    if is_valid_dir(i32::from(dir)) {
                        straight_pipes.push((p.path.as_str(), dir));
                    }
                }
            }
            _ => {}
        }

        // Check #5: invalid_dir
        for v in &p.vars {
            if v.key == "dir" {
                let raw = v.value.trim();
                let valid = raw.parse::<i32>().is_ok_and(is_valid_dir);
                if !valid {
                    static_warnings.push(StaticIssueTemplate {
                        code: "invalid_dir",
                        severity: "warning",
                        message: format!(
                            "Invalid dir '{raw}' on '{}' (expected one of 1, 2, 4, 5, 6, 8, 9, 10)",
                            p.path
                        ),
                        path: Some(p.path.clone()),
                    });
                }
            }
        }

        // Checks #1, #2, #3: .dme ObjectTree cross-checks (when index available)
        if let Some(idx) = index {
            if let Some(type_snap) = idx.types.get(&p.path) {
                let list_reset_keys: HashSet<&str> = p
                    .vars
                    .iter()
                    .filter(|v| v.value.trim().starts_with("list("))
                    .map(|v| v.key.as_str())
                    .collect();

                for v in &p.vars {
                    if let Some(default_val) = type_snap.defaults.get(&v.key) {
                        let trimmed = v.value.trim();
                        if trimmed == default_val.trim()
                            && !(trimmed == "null" && list_reset_keys.contains(v.key.as_str()))
                        {
                            static_infos.push(StaticIssueTemplate {
                                code: "redundant_default_var",
                                severity: "info",
                                message: format!(
                                    "Var '{} = {}' on '{}' matches default value",
                                    v.key, trimmed, p.path
                                ),
                                path: Some(p.path.clone()),
                            });
                        }
                    } else if !BUILTIN_ATOM_VARS.contains(&v.key.as_str()) {
                        static_warnings.push(StaticIssueTemplate {
                            code: "unknown_var",
                            severity: "warning",
                            message: format!(
                                "Unknown var '{}' on '{}' (not found in {})",
                                v.key, p.path, idx.dme
                            ),
                            path: Some(p.path.clone()),
                        });
                    }
                }
            } else {
                static_errors.push(StaticIssueTemplate {
                    code: "unknown_type",
                    severity: "error",
                    message: format!("Unknown type '{}' not found in {}", p.path, idx.dme),
                    path: Some(p.path.clone()),
                });
            }
        }
    }

    // Check #4: stack integrity
    if turf_count == 0 {
        static_errors.push(StaticIssueTemplate {
            code: "missing_turf",
            severity: "error",
            message: "Tile stack is missing a /turf".to_owned(),
            path: None,
        });
    } else if turf_count > 1 {
        static_errors.push(StaticIssueTemplate {
            code: "multi_turf",
            severity: "error",
            message: format!("Tile stack has {turf_count} turfs (expected 1)"),
            path: second_turf.map(str::to_owned),
        });
    }

    if area_count == 0 {
        static_errors.push(StaticIssueTemplate {
            code: "missing_area",
            severity: "error",
            message: "Tile stack is missing an /area".to_owned(),
            path: None,
        });
    } else if area_count > 1 {
        static_errors.push(StaticIssueTemplate {
            code: "multi_area",
            severity: "error",
            message: format!("Tile stack has {area_count} areas (expected 1)"),
            path: second_area.map(str::to_owned),
        });
    }

    KeyFacts {
        area_path,
        is_space_turf: turf_path.is_some_and(is_space_turf),
        is_open_passable_floor: turf_path.is_some_and(is_open_passable_floor),
        is_solid_wall_turf: turf_path.is_some_and(is_solid_wall_turf),
        is_indoor_area: area_path.is_some_and(is_indoor_area),
        has_airtight_barrier,
        has_apc,
        has_atmos_connector,
        straight_pipes,
        static_errors,
        static_warnings,
        static_infos,
    }
}

/// Run all SS13 engineering lint checks on `dmm` for `requested_z`.
pub(crate) fn lint_parsed_dmm(
    dmm: &ParsedDmm,
    rel_path: &str,
    requested_z: u32,
    index: Option<&ProjectIndexSnapshot>,
    max_issues: usize,
) -> Result<LintResponse> {
    let keylen = dmm.keylen.max(1);
    let target_z = requested_z as i32;

    let mut max_x = 0i32;
    let mut max_y = 0i32;
    let mut has_z = false;

    for &((x0, y0, z0), ref rows) in &dmm.blocks {
        if z0 != target_z {
            continue;
        }
        has_z = true;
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

    if !has_z || max_x <= 0 || max_y <= 0 {
        return Ok(LintResponse {
            path: rel_path.to_owned(),
            z: requested_z,
            issues: Vec::new(),
            summary: LintSummary {
                errors: 0,
                warnings: 0,
                infos: 0,
            },
        });
    }

    let width = max_x as u32;
    let height = max_y as u32;
    ensure!(
        width <= MAX_COORD && height <= MAX_COORD,
        "DMM dimensions {width}x{height} exceed lint safety limit"
    );

    // Precompute per-dictionary-key facts once.
    let mut facts: HashMap<&str, KeyFacts<'_>> = HashMap::with_capacity(dmm.dict.len());
    for (k, stack) in &dmm.dict {
        facts.insert(k.as_str(), analyze_key(stack, index));
    }

    // Build flat grid (bottom-to-top, left-to-right) for target_z.
    let mut grid: Vec<Option<&str>> = vec![None; (width as usize) * (height as usize)];
    for &((x0, y0, z0), ref rows) in &dmm.blocks {
        if z0 != target_z {
            continue;
        }
        let n = rows.len() as i32;
        for (r, row) in rows.iter().enumerate() {
            let y = y0 + (n - 1 - r as i32);
            if y < 1 || y > height as i32 {
                continue;
            }
            let cols = row.len() / keylen;
            for c in 0..cols {
                let x = x0 + c as i32;
                if x < 1 || x > width as i32 {
                    continue;
                }
                if let Some(key) = row.get(c * keylen..(c + 1) * keylen) {
                    grid[((y - 1) as usize) * (width as usize) + ((x - 1) as usize)] = Some(key);
                }
            }
        }
    }

    let tile_at = |x: i32, y: i32| -> Option<&KeyFacts<'_>> {
        if x < 1 || y < 1 || x > width as i32 || y > height as i32 {
            return None;
        }
        let key = grid[((y - 1) as usize) * (width as usize) + ((x - 1) as usize)]?;
        facts.get(key)
    };

    // Bucket by severity so errors and warnings are never crowded out by info notices.
    let mut errors: Vec<LintIssue> = Vec::new();
    let mut warnings: Vec<LintIssue> = Vec::new();
    let mut high_infos: Vec<LintIssue> = Vec::new();
    let mut redundant_infos: Vec<LintIssue> = Vec::new();
    let mut dangling_pipe_count = 0usize;

    let mut area_stats: BTreeMap<&str, AreaStats> = BTreeMap::new();

    for y in 1..=height {
        for x in 1..=width {
            let Some(key) = grid[((y - 1) as usize) * (width as usize) + ((x - 1) as usize)] else {
                continue;
            };
            let Some(kf) = facts.get(key) else {
                continue;
            };

            // Track area stats for Check #7 (area_missing_apc)
            if let Some(area_path) = kf.area_path {
                let stats = area_stats.entry(area_path).or_default();
                if kf.has_apc {
                    stats.has_apc = true;
                }
                if kf.is_open_passable_floor {
                    stats.floor_count += 1;
                    if stats.first_floor.is_none() {
                        stats.first_floor = Some((x, y));
                    }
                }
            }

            // Static per-key errors (Checks #1 and #4)
            if errors.len() < max_issues {
                for tmpl in &kf.static_errors {
                    if errors.len() >= max_issues {
                        break;
                    }
                    errors.push(LintIssue {
                        code: tmpl.code.to_owned(),
                        severity: tmpl.severity.to_owned(),
                        message: tmpl.message.clone(),
                        x,
                        y,
                        z: requested_z,
                        path: tmpl.path.clone(),
                    });
                }
            }

            // Static per-key warnings (Checks #2 and #5)
            if warnings.len() < max_issues {
                for tmpl in &kf.static_warnings {
                    if warnings.len() >= max_issues {
                        break;
                    }
                    warnings.push(LintIssue {
                        code: tmpl.code.to_owned(),
                        severity: tmpl.severity.to_owned(),
                        message: tmpl.message.clone(),
                        x,
                        y,
                        z: requested_z,
                        path: tmpl.path.clone(),
                    });
                }
            }

            // Check #6: hull_breach (warning)
            if warnings.len() < max_issues
                && kf.is_indoor_area
                && kf.is_open_passable_floor
                && !kf.has_airtight_barrier
            {
                let mut breached_dirs = Vec::new();
                for &(dx, dy, dir_name) in &[
                    (0, 1, "north"),
                    (0, -1, "south"),
                    (1, 0, "east"),
                    (-1, 0, "west"),
                ] {
                    if let Some(nb) = tile_at(x as i32 + dx, y as i32 + dy) {
                        if nb.is_space_turf && !nb.has_airtight_barrier {
                            breached_dirs.push(dir_name);
                        }
                    }
                }
                if !breached_dirs.is_empty() {
                    let area_label = kf.area_path.unwrap_or("/area");
                    warnings.push(LintIssue {
                        code: "hull_breach".to_owned(),
                        severity: "warning".to_owned(),
                        message: format!(
                            "Indoor floor in '{area_label}' borders space to the {} without an airlock, window, firelock, or wall",
                            breached_dirs.join("/")
                        ),
                        x,
                        y,
                        z: requested_z,
                        path: kf.area_path.map(str::to_owned),
                    });
                }
            }

            // Check #8: dangling_pipe (info, capped cleanly)
            if dangling_pipe_count < MAX_DANGLING_PIPE_ISSUES
                && high_infos.len() < max_issues
                && !kf.straight_pipes.is_empty()
            {
                for &(pipe_path, dir) in &kf.straight_pipes {
                    if dangling_pipe_count >= MAX_DANGLING_PIPE_ISSUES
                        || high_infos.len() >= max_issues
                    {
                        break;
                    }
                    for &(dx, dy, dir_name) in pipe_connection_offsets(dir) {
                        if let Some(nb) = tile_at(x as i32 + dx, y as i32 + dy) {
                            if nb.is_solid_wall_turf && !nb.has_atmos_connector {
                                dangling_pipe_count += 1;
                                high_infos.push(LintIssue {
                                    code: "dangling_pipe".to_owned(),
                                    severity: "info".to_owned(),
                                    message: format!(
                                        "Pipe '{pipe_path}' (dir={dir}) faces solid wall to the {dir_name} with no atmos device"
                                    ),
                                    x,
                                    y,
                                    z: requested_z,
                                    path: Some(pipe_path.to_owned()),
                                });
                                break;
                            }
                        }
                    }
                }
            }

            // Static per-key infos (Check #3: redundant_default_var)
            if redundant_infos.len() < max_issues {
                for tmpl in &kf.static_infos {
                    if redundant_infos.len() >= max_issues {
                        break;
                    }
                    redundant_infos.push(LintIssue {
                        code: tmpl.code.to_owned(),
                        severity: tmpl.severity.to_owned(),
                        message: tmpl.message.clone(),
                        x,
                        y,
                        z: requested_z,
                        path: tmpl.path.clone(),
                    });
                }
            }
        }
    }

    // Check #7: area_missing_apc (info) — prepend ahead of dangling_pipe/redundant_default_var
    let mut apc_infos: Vec<LintIssue> = Vec::new();
    for (area_path, stats) in area_stats {
        if apc_infos.len() >= max_issues {
            break;
        }
        if is_powered_indoor_area(area_path) && stats.floor_count >= 6 && !stats.has_apc {
            if let Some((fx, fy)) = stats.first_floor {
                apc_infos.push(LintIssue {
                    code: "area_missing_apc".to_owned(),
                    severity: "info".to_owned(),
                    message: format!(
                        "Indoor powered area '{area_path}' ({} floor tiles) has no APC on Z={requested_z}",
                        stats.floor_count
                    ),
                    x: fx,
                    y: fy,
                    z: requested_z,
                    path: Some(area_path.to_owned()),
                });
            }
        }
    }

    let mut issues = Vec::with_capacity(max_issues);
    for bucket in [errors, warnings, apc_infos, high_infos, redundant_infos] {
        for item in bucket {
            if issues.len() >= max_issues {
                break;
            }
            issues.push(item);
        }
        if issues.len() >= max_issues {
            break;
        }
    }

    let mut summary = LintSummary {
        errors: 0,
        warnings: 0,
        infos: 0,
    };
    for issue in &issues {
        match issue.severity.as_str() {
            "error" => summary.errors += 1,
            "warning" => summary.warnings += 1,
            _ => summary.infos += 1,
        }
    }

    Ok(LintResponse {
        path: rel_path.to_owned(),
        z: requested_z,
        issues,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dmm_inspector::parse_dmm_str;
    use crate::project_index::TypeVarSnapshot;
    use crate::dispatch_http;
    use serde_json::json;

    #[test]
    fn lint_detects_stack_integrity_and_invalid_dir() {
        let src = r#"
"a" = (/turf/open/floor/plasteel)
"b" = (/area/bridge)
"c" = (/turf/open/floor/plasteel, /turf/closed/wall, /area/bridge)
"d" = (/turf/open/floor/plasteel, /area/bridge, /area/hallway)
"e" = (/obj/structure/chair{dir = 3}, /turf/open/floor/plasteel, /area/bridge)

(1,1,1) = {"
abcde
"}
"#;
        let dmm = parse_dmm_str(src).unwrap();
        let res = lint_parsed_dmm(&dmm, "broken.dmm", 1, None, 500).unwrap();
        let codes: Vec<&str> = res.issues.iter().map(|i| i.code.as_str()).collect();
        assert!(codes.contains(&"missing_area"), "issues: {:?}", res.issues);
        assert!(codes.contains(&"missing_turf"), "issues: {:?}", res.issues);
        assert!(codes.contains(&"multi_turf"), "issues: {:?}", res.issues);
        assert!(codes.contains(&"multi_area"), "issues: {:?}", res.issues);
        assert!(codes.contains(&"invalid_dir"), "issues: {:?}", res.issues);
        assert_eq!(res.summary.errors, 4);
        assert_eq!(res.summary.warnings, 1);
    }

    #[test]
    fn lint_detects_hull_breach_and_respects_airlocks_and_walls() {
        // 3x3 layout (top row y=3, middle y=2, bottom y=1):
        // y=3: S S S  (space)
        // y=2: W F D  (wall, exposed indoor floor -> BREACH, airlock door -> SAFE)
        // y=1: W F W  (wall, sheltered floor -> SAFE, wall)
        let src = r#"
"S" = (/turf/open/space, /area/space)
"W" = (/turf/closed/wall, /area/station/bridge)
"F" = (/turf/open/floor/plasteel, /area/station/bridge)
"D" = (/obj/machinery/door/airlock, /turf/open/floor/plasteel, /area/station/bridge)

(1,1,1) = {"
SSS
WFD
WFW
"}
"#;
        let dmm = parse_dmm_str(src).unwrap();
        let res = lint_parsed_dmm(&dmm, "hull.dmm", 1, None, 500).unwrap();
        let breaches: Vec<&LintIssue> = res
            .issues
            .iter()
            .filter(|i| i.code == "hull_breach")
            .collect();
        assert_eq!(breaches.len(), 1, "expected 1 breach, got {:?}", breaches);
        assert_eq!((breaches[0].x, breaches[0].y, breaches[0].z), (2, 2, 1));
        assert_eq!(breaches[0].severity, "warning");
    }

    #[test]
    fn lint_detects_area_missing_apc_only_for_large_unpowered_indoor_areas() {
        // Area /area/station/medbay has 6 floors and no APC -> flagged once at first floor tile.
        // Area /area/station/bridge has 6 floors and 1 wall-mounted APC -> NOT flagged.
        // Area /area/maintenance/aft has 6 floors and no APC -> NOT flagged (maintenance).
        let src = r#"
"M" = (/turf/open/floor/plasteel, /area/station/medbay)
"B" = (/turf/open/floor/plasteel, /area/station/bridge)
"A" = (/obj/machinery/power/apc/auto_name/directional/north, /turf/closed/wall, /area/station/bridge)
"T" = (/turf/open/floor/plating, /area/maintenance/aft)

(1,1,1) = {"
MMMMMM
BBBBBA
TTTTTT
"}
"#;
        let dmm = parse_dmm_str(src).unwrap();
        let res = lint_parsed_dmm(&dmm, "power.dmm", 1, None, 500).unwrap();
        let apc_issues: Vec<&LintIssue> = res
            .issues
            .iter()
            .filter(|i| i.code == "area_missing_apc")
            .collect();
        assert_eq!(apc_issues.len(), 1, "got {:?}", apc_issues);
        assert_eq!(apc_issues[0].path.as_deref(), Some("/area/station/medbay"));
        assert_eq!((apc_issues[0].x, apc_issues[0].y), (1, 3));
        assert_eq!(apc_issues[0].severity, "info");
    }

    #[test]
    fn lint_detects_dangling_pipe_into_solid_wall() {
        // y=1: [pipe E-W] [solid wall without pipe] [pipe E-W] [solid wall WITH pipe]
        let src = r#"
"P" = (/obj/machinery/atmospherics/pipe/smart/simple{dir = 4}, /turf/open/floor/plasteel, /area/station/atmos)
"W" = (/turf/closed/wall, /area/station/atmos)
"U" = (/obj/machinery/atmospherics/pipe/smart/simple{dir = 4}, /turf/closed/wall, /area/station/atmos)

(1,1,1) = {"
PWP U
"}
"#;
        let clean_src = src.replace("PWP U", "PWWPU");
        let dmm = parse_dmm_str(&clean_src).unwrap();
        let res = lint_parsed_dmm(&dmm, "atmos.dmm", 1, None, 500).unwrap();
        let pipes: Vec<&LintIssue> = res
            .issues
            .iter()
            .filter(|i| i.code == "dangling_pipe")
            .collect();
        // Tile 1 (P) faces East into tile 2 (W, no atmos) -> dangling!
        // Tile 4 (P) faces West into tile 3 (W, no atmos) -> dangling!
        // Tile 5 (U) is a pipe inside wall facing West into tile 4 (P, has atmos) -> NOT dangling!
        assert_eq!(pipes.len(), 2, "got {:?}", pipes);
        assert_eq!((pipes[0].x, pipes[0].y), (1, 1));
        assert_eq!((pipes[1].x, pipes[1].y), (4, 1));
    }

    #[test]
    fn lint_cross_checks_project_index_types_and_vars() {
        let mut types = HashMap::new();
        types.insert(
            "/turf/open/floor/plasteel".to_owned(),
            TypeVarSnapshot {
                kind: "turf".to_owned(),
                parent: Some("/turf/open/floor".to_owned()),
                defaults: HashMap::from([
                    ("dir".to_owned(), "2".to_owned()),
                    ("icon_state".to_owned(), "\"floor\"".to_owned()),
                ]),
            },
        );
        types.insert(
            "/area/station/bridge".to_owned(),
            TypeVarSnapshot {
                kind: "area".to_owned(),
                parent: Some("/area/station".to_owned()),
                defaults: HashMap::new(),
            },
        );
        let idx = ProjectIndexSnapshot {
            dme: "tgstation.dme".to_owned(),
            types,
        };

        let src = r#"
"a" = (
/obj/does/not/exist,
/turf/open/floor/plasteel{dir = 2; bogus_var = 99; name = "Custom"},
/area/station/bridge)

(1,1,1) = {"
a
"}
"#;
        let dmm = parse_dmm_str(src).unwrap();
        let res = lint_parsed_dmm(&dmm, "idx.dmm", 1, Some(&idx), 500).unwrap();
        assert!(res.issues.iter().any(|i| i.code == "unknown_type" && i.severity == "error"));
        assert!(res.issues.iter().any(|i| i.code == "unknown_var" && i.severity == "warning"));
        assert!(res
            .issues
            .iter()
            .any(|i| i.code == "redundant_default_var" && i.severity == "info"));
        // Built-in `name` must NOT trigger `unknown_var`.
        assert!(!res
            .issues
            .iter()
            .any(|i| i.code == "unknown_var" && i.message.contains("'name'")));
    }

    #[test]
    fn lint_http_route_respects_sandbox_and_returns_response_contract() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("station.dmm"),
            "\"S\" = (/turf/open/space,/area/space)\n\"F\" = (/turf/open/floor/plasteel,/area/station/bridge)\n(1,1,1) = {\"\nSF\n\"}\n",
        )
        .unwrap();

        let resp = dispatch_http(
            "POST",
            "/api/v1/atelier/dmm/lint",
            "",
            &serde_json::to_vec(&json!({"path": "station.dmm", "z": 1})).unwrap(),
            root,
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let parsed: LintResponse = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(parsed.path, "station.dmm");
        assert_eq!(parsed.z, 1);
        assert_eq!(parsed.summary.warnings, 1);
        assert_eq!(parsed.issues[0].code, "hull_breach");

        // Reject sandbox traversal
        let escaped = dispatch_http(
            "POST",
            "/api/v1/atelier/dmm/lint",
            "",
            &serde_json::to_vec(&json!({"path": "../secret.dmm"})).unwrap(),
            root,
        )
        .unwrap();
        assert_eq!(escaped.status, 403);
    }

    #[test]
    fn lint_http_route_integrates_with_live_dme_project_index() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(root.join("mini.dme"), "#include \"defs.dm\"\n").unwrap();
        std::fs::write(
            root.join("defs.dm"),
            "/turf/open/floor/plasteel\n\tdir = 2\n/area/station/bridge\n\tname = \"Bridge\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("deck.dmm"),
            "\"a\" = (/obj/ghost_type, /turf/open/floor/plasteel{dir = 2; fake_var = 1}, /area/station/bridge)\n(1,1,1) = {\"\na\n\"}\n",
        )
        .unwrap();

        let resp = dispatch_http(
            "POST",
            "/api/v1/atelier/dmm/lint",
            "",
            &serde_json::to_vec(&json!({"path": "deck.dmm", "z": 1, "dme": "mini.dme"})).unwrap(),
            root,
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        let parsed: LintResponse = serde_json::from_slice(&resp.body).unwrap();
        assert!(parsed.issues.iter().any(|i| i.code == "unknown_type"));
        assert!(parsed.issues.iter().any(|i| i.code == "unknown_var"));
        assert!(parsed.issues.iter().any(|i| i.code == "redundant_default_var"));
    }
}
