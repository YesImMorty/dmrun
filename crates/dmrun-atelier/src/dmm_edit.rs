//! Read-only map editing endpoints. Every request operates on a single snapshot.
//! Export splices validated definitions and tile keys into that snapshot and
//! returns bytes to the caller. No workspace files are ever opened for writing.
mod syntax;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::dmm_inspector::MAX_DMM_BYTES;
use crate::{
    error_response, json_error, json_ok, resolve_sandboxed_path, AtelierHttpResponse, DmmPrefabDto,
    DmmVarDto,
};
use syntax::{path_kind, Map, MAX_COORD, MAX_KEYS, MAX_KEY_BYTES, MAX_STACK};

const SIDE: u32 = 128;
const MAX_EDITS: usize = (SIDE * SIDE) as usize;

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
}

fn source(root: &Path, path: &str) -> Result<(String, String)> {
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

fn dimensions(width: u32, height: u32) -> Result<()> {
    ensure!(
        (1..=SIDE).contains(&width) && (1..=SIDE).contains(&height),
        "dimensions must be 1..128"
    );
    Ok(())
}

fn region(r: Region, root: &Path) -> Result<AtelierHttpResponse> {
    dimensions(r.width, r.height)?;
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
                        cost <= 4 * 1024 * 1024,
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

fn prefab(path: &str, kind: &str) -> Result<DmmPrefabDto> {
    ensure!(path_kind(path)? == kind, "expected a /{kind} type");
    Ok(DmmPrefabDto {
        path: path.into(),
        kind: kind.into(),
        vars: vec![],
    })
}

impl Edit {
    fn apply(&self, base: &[DmmPrefabDto]) -> Result<Vec<DmmPrefabDto>> {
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

// Return None when the fixed-width alphabet was exhausted. In that case all
// original keys are prefixed uniformly and the same plan is validated again.
fn patch(map: &Map<'_>, edits: &[Edit], prefix: &str) -> Result<Option<String>> {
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
    let mut changes = BTreeMap::new();
    let mut additions = String::new();
    let mut cost = 0;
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
        let target = if e.objects.is_none() && e.turf.is_none() && e.area.is_none() {
            ensure!(e.key.is_some(), "empty tile edit");
            key
        } else {
            cost += def.cost;
            ensure!(cost <= 128 * 1024 * 1024, "DMM edit batch too complex");
            let stack = e.apply(&def.stack)?;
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
    let mut result = String::with_capacity(map.src.len() + additions.len());
    result.push_str(&map.src[..map.insertion]);
    if !additions.is_empty() {
        if !result.ends_with('\n') {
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
    Ok(Some(result))
}

fn edit_source(src: &str, edits: &[Edit]) -> Result<String> {
    let map = Map::parse(src)?;
    if let Some(output) = patch(&map, edits, "")? {
        return Ok(output);
    }
    let mut width = map.width + 1;
    while ALPHABET.len().pow(width as u32) < map.dict.len() + edits.len() {
        width += 1;
    }
    ensure!(width <= MAX_KEY_BYTES, "cannot widen DMM keys");
    let prefix = "a".repeat(width - map.width);
    let wider = map.widen(&prefix)?;
    drop(map);
    patch(&Map::parse(&wider)?, edits, &prefix)?.context("no free DMM keys")
}

fn export(r: Export, root: &Path) -> Result<AtelierHttpResponse> {
    let mut count = r.edits.len();
    ensure!(count <= MAX_EDITS, "too many tile edits");
    for edit in &r.edits {
        if let Some(repeat) = &edit.repeat {
            // Without a key an imported tile inherits the definition already at
            // its location. Reusing it elsewhere would silently replace vars.
            ensure!(
                r.path.is_none() || edit.key.is_some(),
                "repeated edits require a source key"
            );
            ensure!(
                !repeat.is_empty() && repeat.len() <= MAX_EDITS - count,
                "invalid repeat count"
            );
            count += repeat.len();
        }
    }
    let src = match (r.path, r.sha256, r.width, r.height) {
        (Some(path), Some(expected), None, None) => {
            ensure!(
                expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid SHA-256"
            );
            let (src, sha) = source(root, &path)?;
            if !sha.eq_ignore_ascii_case(&expected) {
                return Ok(json_error(409, "source DMM changed, reload before editing"));
            }
            src
        }
        (None, None, Some(width), Some(height)) => {
            dimensions(width, height)?;
            let row = "a".repeat(width as usize) + "\n";
            format!(
                "\"a\" = (/turf,/area)\n\n(1,1,1) = {{\"\n{}\"}}\n",
                row.repeat(height as usize)
            )
        }
        _ => bail!("provide path and sha256, or new map width and height"),
    };
    let output = edit_source(&src, &r.edits)?;
    // Apply the exact input limits to generated definitions too.
    Map::parse(&output)?;
    Ok(AtelierHttpResponse {
        status: 200,
        content_type: "application/octet-stream",
        body: output.into_bytes(),
    })
}

pub(super) fn dispatch(route: &str, body: &[u8], root: &Path) -> AtelierHttpResponse {
    if body.len() > 4 * 1024 * 1024 {
        return json_error(413, "DMM edit request exceeds 4 MiB");
    }
    let result = if route == "dmm/region" {
        serde_json::from_slice::<Region>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| region(r, root))
    } else {
        serde_json::from_slice::<Export>(body)
            .map_err(anyhow::Error::from)
            .and_then(|r| export(r, root))
    };
    result.unwrap_or_else(error_response)
}
