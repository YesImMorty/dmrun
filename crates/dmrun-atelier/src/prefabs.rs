//! Persistent reusable room/structure prefab library stored under `.dmrun-cache/atelier-prefabs`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::dmm_edit::syntax::{is_valid_identifier, path_kind, validate_var_value, MAX_STACK};
use crate::{
    error_response, json_error, json_ok, AtelierHttpResponse, DmmPrefabDto, DmmVarDto,
    SandboxViolation,
};

const MAX_PREFAB_SIDE: u32 = 128;
const SAVE_BODY_LIMIT: usize = 8 * 1024 * 1024;
const DELETE_BODY_LIMIT: usize = 64 * 1024;
const MAX_PREFAB_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedPrefab {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub width: u32,
    pub height: u32,
    pub created_at: u64,
    /// Row-major (bottom-to-top, left-to-right) tile stacks.
    pub tiles: Vec<Option<Vec<DmmPrefabDto>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrefabItemInput {
    path: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    vars: Vec<DmmVarDto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SavePrefabRequest {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    category: Option<String>,
    width: u32,
    height: u32,
    tiles: Vec<Option<Vec<PrefabItemInput>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeletePrefabRequest {
    id: String,
}

#[derive(Serialize, Deserialize)]
struct ListPrefabsResponse {
    prefabs: Vec<SavedPrefab>,
}

#[derive(Serialize)]
struct SavePrefabResponse {
    ok: bool,
    prefab: SavedPrefab,
}

#[derive(Serialize)]
struct DeletePrefabResponse {
    ok: bool,
    deleted: bool,
}

/// Dispatch `/api/v1/atelier/prefabs/*` routes.
pub(crate) fn dispatch(
    method: &str,
    sub: &str,
    body: &[u8],
    workspace_root: &Path,
) -> AtelierHttpResponse {
    let m = method.to_ascii_uppercase();
    match (m.as_str(), sub) {
        ("GET", "prefabs/list") => list_prefabs(workspace_root).unwrap_or_else(error_response),
        ("POST", "prefabs/save") => {
            if body.len() > SAVE_BODY_LIMIT {
                return json_error(413, "prefabs/save request exceeds 8 MiB");
            }
            serde_json::from_slice::<SavePrefabRequest>(body)
                .map_err(anyhow::Error::from)
                .and_then(|req| save_prefab(workspace_root, req))
                .unwrap_or_else(error_response)
        }
        ("POST", "prefabs/delete") => {
            if body.len() > DELETE_BODY_LIMIT {
                return json_error(413, "prefabs/delete request exceeds 64 KiB");
            }
            serde_json::from_slice::<DeletePrefabRequest>(body)
                .map_err(anyhow::Error::from)
                .and_then(|req| delete_prefab(workspace_root, req))
                .unwrap_or_else(error_response)
        }
        (_, "prefabs/list" | "prefabs/save" | "prefabs/delete") => {
            json_error(405, &format!("method {method} not allowed for /api/v1/atelier/{sub}"))
        }
        _ => json_error(404, &format!("unknown prefabs route: {sub}")),
    }
}

fn prefabs_dir(workspace_root: &Path, create: bool) -> Result<Option<PathBuf>> {
    let canon_root = std::fs::canonicalize(workspace_root).with_context(|| {
        format!(
            "failed to canonicalize workspace root '{}'",
            workspace_root.display()
        )
    })?;
    let dir = canon_root.join(".dmrun-cache").join("atelier-prefabs");
    if !dir.exists() {
        if !create {
            return Ok(None);
        }
        std::fs::create_dir_all(&dir).with_context(|| {
            format!("failed to create prefab directory '{}'", dir.display())
        })?;
    }
    let canon_dir = std::fs::canonicalize(&dir)?;
    if !canon_dir.starts_with(&canon_root) {
        return Err(SandboxViolation("prefab directory escapes workspace root".into()).into());
    }
    Ok(Some(canon_dir))
}

fn is_safe_prefab_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.contains("..")
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains('\0')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn slugify(raw: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if ch == '_' {
            out.push('_');
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= max_len {
            break;
        }
    }
    out.trim_matches(['-', '_']).to_owned()
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn list_prefabs(workspace_root: &Path) -> Result<AtelierHttpResponse> {
    let Some(dir) = prefabs_dir(workspace_root, false)? else {
        return Ok(json_ok(&ListPrefabsResponse {
            prefabs: Vec::new(),
        }));
    };

    let mut prefabs = Vec::new();
    for entry in std::fs::read_dir(&dir)?.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() > MAX_PREFAB_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Ok(prefab) = serde_json::from_slice::<SavedPrefab>(&bytes) {
            prefabs.push(prefab);
        }
    }

    prefabs.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });

    Ok(json_ok(&ListPrefabsResponse { prefabs }))
}

fn validate_tile_stack(raw: &[PrefabItemInput]) -> Result<Vec<DmmPrefabDto>> {
    ensure!(
        !raw.is_empty() && raw.len() <= MAX_STACK,
        "prefab tile stack must contain 1..={MAX_STACK} entries"
    );
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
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
        ensure!(item.vars.len() <= 128, "too many DMM variables on prefab");
        let mut vars = Vec::with_capacity(item.vars.len());
        for v in &item.vars {
            ensure!(is_valid_identifier(&v.key), "invalid DMM variable name");
            let trimmed = v.value.trim();
            validate_var_value(trimmed)?;
            if let Some(prior) = vars.iter().find(|existing: &&DmmVarDto| existing.key == v.key) {
                ensure!(
                    v.key != "dir"
                        && prior.value == "null"
                        && trimmed.starts_with("list(")
                        && vars.iter().filter(|existing| existing.key == v.key).count() == 1,
                    "duplicate DMM variable"
                );
            }
            vars.push(DmmVarDto {
                key: v.key.clone(),
                value: trimmed.to_owned(),
            });
        }
        out.push(DmmPrefabDto {
            path: item.path.clone(),
            kind: kind.to_owned(),
            vars,
        });
    }
    Ok(out)
}

fn save_prefab(workspace_root: &Path, req: SavePrefabRequest) -> Result<AtelierHttpResponse> {
    let name = req.name.trim().to_owned();
    ensure!(
        !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control),
        "prefab name must be 1..=128 non-control characters"
    );
    let category = match req.category {
        Some(raw) => {
            let trimmed = raw.trim().to_owned();
            if trimmed.is_empty() {
                None
            } else {
                ensure!(
                    trimmed.len() <= 64 && !trimmed.chars().any(char::is_control),
                    "prefab category must be at most 64 non-control characters"
                );
                Some(trimmed)
            }
        }
        None => None,
    };

    ensure!(
        (1..=MAX_PREFAB_SIDE).contains(&req.width) && (1..=MAX_PREFAB_SIDE).contains(&req.height),
        "prefab dimensions must be 1..={MAX_PREFAB_SIDE}"
    );
    let expected_tiles = (req.width as usize) * (req.height as usize);
    ensure!(
        req.tiles.len() == expected_tiles,
        "prefab tiles length {} does not match {}x{} ({expected_tiles})",
        req.tiles.len(),
        req.width,
        req.height
    );

    let mut tiles = Vec::with_capacity(expected_tiles);
    for cell in &req.tiles {
        match cell {
            Some(stack) if !stack.is_empty() => tiles.push(Some(validate_tile_stack(stack)?)),
            _ => tiles.push(None),
        }
    }

    let created_at = now_millis();
    let dir = prefabs_dir(workspace_root, true)?
        .context("failed to initialize prefab storage directory")?;

    let id = match req.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(explicit) => {
            if explicit.contains("..")
                || explicit.contains('/')
                || explicit.contains('\\')
                || explicit.contains('\0')
            {
                return Err(SandboxViolation(format!(
                    "prefab id contains forbidden path characters: '{explicit}'"
                ))
                .into());
            }
            let cleaned = slugify(explicit, 64);
            ensure!(is_safe_prefab_id(&cleaned), "invalid prefab id");
            cleaned
        }
        None => {
            let base = {
                let s = slugify(&name, 40);
                if s.is_empty() {
                    "prefab".to_owned()
                } else {
                    s
                }
            };
            let mut candidate = format!("{base}-{created_at}");
            let mut seq = 1u32;
            while dir.join(format!("{candidate}.json")).exists() && seq < 1000 {
                candidate = format!("{base}-{created_at}-{seq}");
                seq += 1;
            }
            ensure!(is_safe_prefab_id(&candidate), "failed to generate prefab id");
            candidate
        }
    };

    let saved = SavedPrefab {
        id: id.clone(),
        name,
        category,
        width: req.width,
        height: req.height,
        created_at,
        tiles,
    };

    let target = dir.join(format!("{id}.json"));
    let payload = serde_json::to_vec_pretty(&saved)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    tmp.write_all(&payload)?;
    tmp.as_file().sync_all().ok();
    tmp.persist(&target).map_err(|e| {
        anyhow::anyhow!(
            "failed to atomically persist prefab '{}': {}",
            target.display(),
            e.error
        )
    })?;

    Ok(json_ok(&SavePrefabResponse {
        ok: true,
        prefab: saved,
    }))
}

fn delete_prefab(workspace_root: &Path, req: DeletePrefabRequest) -> Result<AtelierHttpResponse> {
    let id = req.id.trim();
    if id.contains("..") || id.contains('/') || id.contains('\\') || id.contains('\0') {
        return Err(SandboxViolation(format!(
            "prefab id contains forbidden path characters: '{}'",
            req.id
        ))
        .into());
    }
    ensure!(is_safe_prefab_id(id), "invalid prefab id");

    let Some(dir) = prefabs_dir(workspace_root, false)? else {
        return Ok(json_ok(&DeletePrefabResponse {
            ok: true,
            deleted: false,
        }));
    };

    let target = dir.join(format!("{id}.json"));
    match std::fs::symlink_metadata(&target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(SandboxViolation("refusing to delete non-regular prefab entry".into()).into());
            }
            std::fs::remove_file(&target)?;
            Ok(json_ok(&DeletePrefabResponse {
                ok: true,
                deleted: true,
            }))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(json_ok(
            &DeletePrefabResponse {
                ok: true,
                deleted: false,
            },
        )),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_http;
    use serde_json::{json, Value};

    #[test]
    fn prefabs_crud_round_trip_and_sorting() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Empty list initially, without creating cache dir
        let resp = dispatch_http("GET", "/api/v1/atelier/prefabs/list", "", b"", root).unwrap();
        assert_eq!(resp.status, 200);
        let listed: Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(listed["prefabs"], json!([]));
        assert!(!root.join(".dmrun-cache").exists());

        // Save first prefab (auto-generated slug id)
        let save1 = json!({
            "name": "Airlock Chamber (2x1)",
            "category": "Engineering",
            "width": 2,
            "height": 1,
            "tiles": [
                [
                    {"path": "/obj/machinery/door/airlock", "vars": [{"key": "dir", "value": "4"}]},
                    {"path": "/turf/open/floor/plasteel"},
                    {"path": "/area/station/hallway"}
                ],
                null
            ]
        });
        let resp1 = dispatch_http(
            "POST",
            "/api/v1/atelier/prefabs/save",
            "",
            &serde_json::to_vec(&save1).unwrap(),
            root,
        )
        .unwrap();
        assert_eq!(resp1.status, 200);
        let p1: Value = serde_json::from_slice(&resp1.body).unwrap();
        assert_eq!(p1["ok"], true);
        let id1 = p1["prefab"]["id"].as_str().unwrap().to_owned();
        assert!(id1.starts_with("airlock-chamber-2x1-"));
        assert_eq!(p1["prefab"]["tiles"][0][0]["kind"], "obj");
        assert!(root
            .join(".dmrun-cache/atelier-prefabs")
            .join(format!("{id1}.json"))
            .is_file());

        // Ensure strictly greater timestamp for second save
        std::thread::sleep(std::time::Duration::from_millis(5));

        // Save second prefab with explicit id
        let save2 = json!({
            "id": "medbay_desk",
            "name": "Medbay Desk",
            "width": 1,
            "height": 1,
            "tiles": [[
                {"path": "/obj/structure/table", "kind": "obj", "vars": [{"key": "name", "value": "\"Desk\""}]}
            ]]
        });
        let resp2 = dispatch_http(
            "POST",
            "/api/v1/atelier/prefabs/save",
            "",
            &serde_json::to_vec(&save2).unwrap(),
            root,
        )
        .unwrap();
        assert_eq!(resp2.status, 200);
        let p2: Value = serde_json::from_slice(&resp2.body).unwrap();
        assert_eq!(p2["prefab"]["id"], "medbay_desk");

        // List returns newest first
        let list_resp =
            dispatch_http("GET", "/api/v1/atelier/prefabs/list", "", b"", root).unwrap();
        assert_eq!(list_resp.status, 200);
        let listed: ListPrefabsResponse = serde_json::from_slice(&list_resp.body).unwrap();
        assert_eq!(listed.prefabs.len(), 2);
        assert_eq!(listed.prefabs[0].id, "medbay_desk");
        assert_eq!(listed.prefabs[1].id, id1);

        // Delete existing prefab
        let del_resp = dispatch_http(
            "POST",
            "/api/v1/atelier/prefabs/delete",
            "",
            &serde_json::to_vec(&json!({"id": "medbay_desk"})).unwrap(),
            root,
        )
        .unwrap();
        assert_eq!(del_resp.status, 200);
        let del_val: Value = serde_json::from_slice(&del_resp.body).unwrap();
        assert_eq!(del_val, json!({"ok": true, "deleted": true}));

        // Deleting again returns deleted: false
        let del_again = dispatch_http(
            "POST",
            "/api/v1/atelier/prefabs/delete",
            "",
            &serde_json::to_vec(&json!({"id": "medbay_desk"})).unwrap(),
            root,
        )
        .unwrap();
        assert_eq!(del_again.status, 200);
        let del_again_val: Value = serde_json::from_slice(&del_again.body).unwrap();
        assert_eq!(del_again_val, json!({"ok": true, "deleted": false}));
    }

    #[test]
    fn prefabs_reject_traversal_and_invalid_payloads() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        for bad_id in ["../evil", "a/b", "a\\b", "..", "foo/../../bar"] {
            let del = dispatch_http(
                "POST",
                "/api/v1/atelier/prefabs/delete",
                "",
                &serde_json::to_vec(&json!({"id": bad_id})).unwrap(),
                root,
            )
            .unwrap();
            assert_eq!(del.status, 403, "expected 403 for delete id {bad_id:?}");

            let save = dispatch_http(
                "POST",
                "/api/v1/atelier/prefabs/save",
                "",
                &serde_json::to_vec(&json!({
                    "id": bad_id,
                    "name": "Bad",
                    "width": 1,
                    "height": 1,
                    "tiles": [null]
                }))
                .unwrap(),
                root,
            )
            .unwrap();
            assert_eq!(save.status, 403, "expected 403 for save id {bad_id:?}");
        }

        // Invalid dimensions, tile length mismatch, and unsafe DM var value
        for bad_body in [
            json!({"name": "", "width": 1, "height": 1, "tiles": [null]}),
            json!({"name": "Big", "width": 129, "height": 1, "tiles": [null]}),
            json!({"name": "Mismatch", "width": 2, "height": 2, "tiles": [null]}),
            json!({
                "name": "BadVar",
                "width": 1,
                "height": 1,
                "tiles": [[{"path": "/obj/chair", "vars": [{"key": "name", "value": "spawn()"}]}]]
            }),
        ] {
            let resp = dispatch_http(
                "POST",
                "/api/v1/atelier/prefabs/save",
                "",
                &serde_json::to_vec(&bad_body).unwrap(),
                root,
            )
            .unwrap();
            assert_eq!(resp.status, 400, "expected 400 for {bad_body}");
        }
    }
}
