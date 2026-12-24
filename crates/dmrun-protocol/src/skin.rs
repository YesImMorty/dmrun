//! BYOND interface files (.dmf): windows, controls, macro sets and menus.
//!
//! The client lays out its own shell, but needs the game's controls to place
//! what the game draws into them: browser controls that cover the map (tg's
//! lobby menu, the escape menu), and which controls start hidden.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{Hash, Hasher};
use std::io;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use serde_json::{Map, Value};

pub const MAX_SKIN_BYTES: usize = 1 << 20;

pub fn read(path: &Path) -> io::Result<String> {
    let bytes = dmrun_core::cached_file::CachedFile::from(path.to_owned()).read_vec(MAX_SKIN_BYTES)?;
    if bytes.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "binary NUL byte in DMF"));
    }
    Ok(match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().into_iter().map(char::from).collect(),
    })
}

/// The first included interface has precedence when files name the same
/// section. Keeping the original text also serves the native handshake.
pub fn read_interfaces(paths: &[std::path::PathBuf]) -> anyhow::Result<String> {
    use anyhow::{ensure, Context};
    let mut source = String::new();
    for path in paths.iter().rev() {
        let text = read(path).with_context(|| format!("reading {}", path.display()))?;
        if !source.is_empty() { source.push('\n'); }
        ensure!(source.len() + text.len() <= MAX_SKIN_BYTES, "combined DMF size exceeds limit");
        source.push_str(text.trim_start_matches('\u{feff}'));
    }
    Ok(source)
}

pub fn load_payload(paths: &[std::path::PathBuf], fonts: &Value) -> anyhow::Result<Value> {
    let mut skin = parse(&read_interfaces(paths)?).map_err(anyhow::Error::msg)?;
    skin["fonts"] = fonts.clone();
    Ok(skin)
}

/// Each section map contains named sections with an ordered `elems` array.
/// Parameters are strings, and unnamed macro and menu entries omit `id`.
pub fn parse(text: &str) -> Result<Value, &'static str> {
    if text.len() > MAX_SKIN_BYTES || text.contains('\0') {
        return Err("invalid DMF text size or encoding");
    }
    let mut windows = Map::new();
    let mut macros = Map::new();
    let mut menus = Map::new();
    let mut elems: Option<&mut Vec<Value>> = None;
    let mut decode_escapes = false;
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if index >= 65_536 || line.len() > 64 << 10 {
            return Err("DMF line or line count exceeds limit");
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indented = line.starts_with(|c: char| c.is_whitespace());
        if !indented {
            elems = None;
            let (section, name) = trimmed.split_once(char::is_whitespace).unwrap_or((trimmed, ""));
            let map = match section {
                "window" => &mut windows,
                "macro" => &mut macros,
                "menu" => &mut menus,
                _ => continue,
            };
            decode_escapes = section != "window";
            let name = name.trim();
            if name.is_empty() || (name.starts_with('"') && (name.len() < 2 || !name.ends_with('"'))) {
                return Err("missing or unclosed DMF section name");
            }
            let name = unquote(name);
            map.insert(name.clone(), serde_json::json!({ "elems": [] }));
            elems = map.get_mut(&name).and_then(|s| s["elems"].as_array_mut());
            continue;
        }
        let Some(elems) = elems.as_mut() else { continue };
        if let Some(id) = trimmed.strip_prefix("elem ").or_else(|| (decode_escapes && trimmed == "elem").then_some("")) {
            let mut e = Map::new();
            if !id.is_empty() {
                e.insert("id".into(), Value::String(unquote(id)));
            }
            elems.push(Value::Object(e));
        } else if let (Some(Value::Object(e)), Some((k, v))) = (elems.last_mut(), trimmed.split_once('=')) {
            let value = if decode_escapes { unquote_skin_text(v) } else { unquote(v) };
            e.insert(k.trim().to_string(), Value::String(value));
        }
    }
    Ok(serde_json::json!({ "windows": windows, "macros": macros, "menus": menus }))
}

/// A click on a secondary map cannot be interpreted as a main-world click.
pub fn default_map(skin: &Value) -> Option<String> {
    for (window, value) in skin["windows"].as_object()? {
        for elem in value["elems"].as_array()? {
            if elem["type"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("MAP"))
                && elem["is-default"].as_str().is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"))
            {
                return Some(format!("{window}.{}", elem["id"].as_str()?));
            }
        }
    }
    None
}

pub fn is_font(path: &str) -> bool {
    Path::new(path).extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "woff" | "woff2"))
}

/// Resource literals collected by the compiler include lists and proc bodies.
pub fn fonts(resources: &[String]) -> Vec<&str> {
    let mut out: Vec<&str> = resources.iter().map(String::as_str).filter(|path| is_font(path)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Collects lowercased control ids ("win", "ctrl", "win.ctrl") -> uppercase BYOND control type
/// so server-side `winexists()` knows all controls declared in the game skin.
/// Also caches the full parsed `SkinTree` keyed by the control-map fingerprint so
/// the VM can lazily hydrate per-client live skin trees without extra plumbing.
pub fn collect_controls(skin: &serde_json::Value) -> dmrun_core::fast::HashMap<String, String> {
    let mut out = dmrun_core::fast::HashMap::default();
    let Some(windows) = skin.get("windows").and_then(|v| v.as_object()) else { return out };
    for (win_name, win_val) in windows {
        let win_lower = win_name.to_ascii_lowercase();
        out.entry(win_lower.clone()).or_insert_with(|| "MAIN".to_string());
        let Some(elems) = win_val.get("elems").and_then(|v| v.as_array()) else { continue };
        for elem in elems {
            let Some(id) = elem.get("id").and_then(|v| v.as_str()) else { continue };
            let ty = elem.get("type").and_then(|v| v.as_str()).unwrap_or("MAIN").to_ascii_uppercase();
            let id_lower = id.to_ascii_lowercase();
            out.insert(id_lower.clone(), ty.clone());
            if id_lower != win_lower {
                out.insert(format!("{win_lower}.{id_lower}"), ty);
            }
        }
    }
    let tree = SkinTree::from_json(skin);
    cache_skin_tree(controls_fingerprint(&out), tree);
    out
}

fn controls_fingerprint(controls: &dmrun_core::fast::HashMap<String, String>) -> u64 {
    let mut pairs: Vec<(&str, &str)> = controls.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    pairs.sort_unstable();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    pairs.hash(&mut hasher);
    hasher.finish()
}

static SKIN_TREE_CACHE: LazyLock<Mutex<Vec<(u64, SkinTree)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn cache_skin_tree(fingerprint: u64, tree: SkinTree) {
    let mut cache = SKIN_TREE_CACHE.lock().unwrap();
    if let Some((_, existing)) = cache.iter_mut().find(|(fp, _)| *fp == fingerprint) {
        *existing = tree;
        return;
    }
    if cache.len() >= 16 {
        cache.remove(0);
    }
    cache.push((fingerprint, tree));
}

/// Look up the full parsed `SkinTree` previously cached by `collect_controls()`.
pub fn lookup_cached_tree(controls: &dmrun_core::fast::HashMap<String, String>) -> Option<SkinTree> {
    if controls.is_empty() {
        return None;
    }
    let fp = controls_fingerprint(controls);
    SKIN_TREE_CACHE
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(key, _)| *key == fp)
        .map(|(_, tree)| tree.clone())
}

// ---------------------------------------------------------------------------
// Live per-client `.dmf` Skin Control Tree (`winclone` / `winset` / `winget`)

/// One window, pane, or descendant control in a live `.dmf` control tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinControl {
    /// Canonical casing ID (e.g. `"mainwindow"`, `"dialog.btn"`, `"clone1.grid"`).
    pub id: String,
    /// Uppercase BYOND control type (`"MAIN"`, `"BUTTON"`, `"INPUT"`, `"LABEL"`,
    /// `"GRID"`, `"BROWSER"`, `"MAP"`, `"OUTPUT"`, `"TAB"`, `"CHILD"`, `"BAR"`, `"INFO"`).
    pub control_type: String,
    /// Canonical parent ID, or empty string for top-level windows/panes.
    pub parent: String,
    /// Ordered lowercased full IDs of direct child controls.
    pub children: Vec<String>,
    /// Live properties (`lowercased key -> string value`).
    pub props: BTreeMap<String, String>,
    /// Lowercased property keys explicitly mutated via `winset` / `winshow`.
    pub mutated: BTreeSet<String>,
    /// True for top-level windows and panes.
    pub is_window: bool,
    /// True when `is-pane=true` or cloned from `"pane"`.
    pub is_pane: bool,
    /// True for runtime-created windows/controls removed by `reset=true`.
    pub dynamic: bool,
}

impl SkinControl {
    fn new(id: String, control_type: String, parent: String, is_window: bool, is_pane: bool, dynamic: bool) -> Self {
        Self {
            id,
            control_type,
            parent,
            children: Vec::new(),
            props: BTreeMap::new(),
            mutated: BTreeSet::new(),
            is_window,
            is_pane,
            dynamic,
        }
    }
}

/// Summary of control additions, removals, or reset caused by `winset()`.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct WinsetDelta {
    pub reset: bool,
    pub added: Vec<(String, String)>,
    pub removed: Vec<String>,
}

/// Complete live `.dmf` skin control tree (template or per-client instance).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkinTree {
    /// Lowercased full ID -> control.
    pub controls: BTreeMap<String, SkinControl>,
    /// Ordered lowercased top-level window/pane IDs.
    pub windows: Vec<String>,
    /// Lowercased menu ID -> `(canonical name, entries)`.
    pub menus: BTreeMap<String, (String, Vec<BTreeMap<String, String>>)>,
    /// Lowercased macro set ID -> `(canonical name, entries)`.
    pub macros: BTreeMap<String, (String, Vec<BTreeMap<String, String>>)>,
    /// Global client-level skin properties (`dpi`, `hwmode`, `sound`, `browser-options`).
    pub client_props: BTreeMap<String, String>,
}

fn normalize_flag(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("false") || trimmed == "0" || trimmed.is_empty() {
        "false".to_string()
    } else {
        "true".to_string()
    }
}

fn is_flag_prop(prop: &str) -> bool {
    matches!(
        prop,
        "is-visible"
            | "is-disabled"
            | "is-checked"
            | "is-default"
            | "is-pane"
            | "is-list"
            | "is-minimized"
            | "is-maximized"
            | "is-transparent"
            | "is-password"
            | "can-close"
            | "can-resize"
            | "can-minimize"
            | "titlebar"
            | "statusbar"
            | "show-lines"
            | "show-names"
            | "small-icons"
            | "right-click"
    )
}

fn is_detached_parent(value: &str) -> bool {
    let v = value.trim();
    v.is_empty() || v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("null")
}

fn normalize_cells(prev: Option<&str>, raw: &str, is_list: bool) -> String {
    let trimmed = raw.trim();
    let parse_pair = |s: &str| -> Option<(i32, i32)> {
        let (a, b) = s.split_once(',').or_else(|| s.split_once(['x', 'X']))?;
        Some((a.trim().parse::<i32>().ok()?, b.trim().parse::<i32>().ok()?))
    };
    if let Some((cols, rows)) = parse_pair(trimmed) {
        let (prev_c, prev_r) = prev.and_then(parse_pair).unwrap_or((0, 0));
        let c = if cols < 0 { prev_c } else { cols };
        let r = if rows < 0 { prev_r } else { rows };
        return format!("{c}x{r}");
    }
    if is_list {
        if let Ok(n) = trimmed.parse::<i32>() {
            return n.max(0).to_string();
        }
    }
    trimmed.to_string()
}

fn normalize_current_cell(raw: &str, is_list: bool) -> String {
    let trimmed = raw.trim();
    if let Some((a, b)) = trimmed.split_once(',').or_else(|| trimmed.split_once(['x', 'X'])) {
        if let (Ok(c), Ok(r)) = (a.trim().parse::<i32>(), b.trim().parse::<i32>()) {
            return format!("{c},{r}");
        }
    }
    if is_list {
        if let Ok(n) = trimmed.parse::<i32>() {
            return n.to_string();
        }
    }
    trimmed.to_string()
}

/// Parse BYOND `winset` parameter text respecting quoted strings (`"..."`),
/// backslash escapes (`\"`, `\\`), and `;` / `&` separators.
pub fn parse_winset_params(params: &str, decode_url: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = params.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        while i < len && matches!(bytes[i], b';' | b'&' | b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        }
        if i >= len {
            break;
        }
        let key_start = i;
        while i < len && !matches!(bytes[i], b'=' | b';' | b'&') {
            i += 1;
        }
        let raw_key = params[key_start..i].trim();
        let value = if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && matches!(bytes[i], b' ' | b'\t') {
                i += 1;
            }
            if i < len && bytes[i] == b'"' {
                i += 1;
                let mut val = String::new();
                while i < len {
                    let ch = params[i..].chars().next().unwrap();
                    i += ch.len_utf8();
                    if ch == '"' {
                        break;
                    }
                    if ch == '\\' && i < len {
                        let esc = params[i..].chars().next().unwrap();
                        i += esc.len_utf8();
                        match esc {
                            'n' => val.push('\n'),
                            'r' => val.push('\r'),
                            't' => val.push('\t'),
                            other => val.push(other),
                        }
                    } else {
                        val.push(ch);
                    }
                }
                while i < len && !matches!(bytes[i], b';' | b'&') {
                    i += 1;
                }
                val
            } else {
                let val_start = i;
                while i < len && !matches!(bytes[i], b';' | b'&') {
                    i += 1;
                }
                let raw_val = params[val_start..i].trim();
                if decode_url {
                    percent_decode(raw_val)
                } else {
                    raw_val.to_string()
                }
            }
        } else {
            String::new()
        };
        let key = if decode_url {
            percent_decode(raw_key).to_ascii_lowercase()
        } else {
            raw_key.to_ascii_lowercase()
        };
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode_winget_multi_value(val: &str) -> String {
    if !val.bytes().any(|b| matches!(b, b';' | b'&' | b'=' | b'%')) {
        return val.to_string();
    }
    let mut out = String::with_capacity(val.len() + 8);
    for ch in val.chars() {
        match ch {
            ';' => out.push_str("%3B"),
            '&' => out.push_str("%26"),
            '=' => out.push_str("%3D"),
            '%' => out.push_str("%25"),
            other => out.push(other),
        }
    }
    out
}

impl SkinTree {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn from_dmf(text: &str) -> Result<Self, &'static str> {
        parse(text).map(|json| Self::from_json(&json))
    }

    pub fn from_json(skin: &Value) -> Self {
        let mut tree = Self::default();
        if let Some(windows) = skin.get("windows").and_then(|v| v.as_object()) {
            for (win_name, win_val) in windows {
                let win_lower = win_name.to_ascii_lowercase();
                if !tree.controls.contains_key(&win_lower) {
                    tree.windows.push(win_lower.clone());
                    tree.controls.insert(
                        win_lower.clone(),
                        SkinControl::new(win_name.clone(), "MAIN".into(), String::new(), true, false, false),
                    );
                }
                let Some(elems) = win_val.get("elems").and_then(|v| v.as_array()) else {
                    continue;
                };
                // First pass: register root window and all child controls.
                let mut child_records: Vec<(String, Option<String>)> = Vec::new();
                for elem in elems {
                    let Some(obj) = elem.as_object() else { continue };
                    let Some(elem_id) = obj.get("id").and_then(|v| v.as_str()) else { continue };
                    let elem_lower = elem_id.to_ascii_lowercase();
                    let ty = obj
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("MAIN")
                        .to_ascii_uppercase();
                    if elem_lower == win_lower {
                        let root = tree.controls.get_mut(&win_lower).unwrap();
                        root.id = elem_id.to_string();
                        root.control_type = ty;
                        for (k, v) in obj {
                            if k.eq_ignore_ascii_case("id") || k.eq_ignore_ascii_case("type") {
                                continue;
                            }
                            if let Some(val_str) = v.as_str() {
                                let kl = k.to_ascii_lowercase();
                                let norm = if is_flag_prop(&kl) {
                                    normalize_flag(val_str)
                                } else {
                                    val_str.to_string()
                                };
                                if kl == "is-pane" {
                                    root.is_pane = norm == "true";
                                }
                                root.props.insert(kl, norm);
                            }
                        }
                    } else {
                        let win_prefix = format!("{win_lower}.");
                        let full_id = if elem_lower.starts_with(&win_prefix) {
                            elem_id.to_string()
                        } else {
                            format!("{win_name}.{elem_id}")
                        };
                        let full_lower = full_id.to_ascii_lowercase();
                        let explicit_parent = obj
                            .get("parent")
                            .and_then(|v| v.as_str())
                            .map(|s| s.trim().to_string())
                            .filter(|s| !is_detached_parent(s));
                        let mut ctrl = SkinControl::new(
                            full_id,
                            ty.clone(),
                            win_name.clone(),
                            false,
                            false,
                            false,
                        );
                        let is_list = obj
                            .get("is-list")
                            .and_then(|v| v.as_str())
                            .is_some_and(|s| normalize_flag(s) == "true");
                        for (k, v) in obj {
                            if k.eq_ignore_ascii_case("id")
                                || k.eq_ignore_ascii_case("type")
                                || k.eq_ignore_ascii_case("parent")
                            {
                                continue;
                            }
                            if let Some(val_str) = v.as_str() {
                                let kl = k.to_ascii_lowercase();
                                let norm = if is_flag_prop(&kl) {
                                    normalize_flag(val_str)
                                } else if kl == "cells" {
                                    normalize_cells(None, val_str, is_list)
                                } else if kl == "current-cell" {
                                    normalize_current_cell(val_str, is_list)
                                } else {
                                    val_str.to_string()
                                };
                                ctrl.props.insert(kl, norm);
                            }
                        }
                        tree.controls.insert(full_lower.clone(), ctrl);
                        child_records.push((full_lower, explicit_parent));
                    }
                }
                // Second pass: link children under their resolved parent.
                for (child_lower, explicit_parent) in child_records {
                    let parent_lower = explicit_parent
                        .as_deref()
                        .and_then(|p| {
                            let pl = p.to_ascii_lowercase();
                            let scoped = format!("{win_lower}.{pl}");
                            if tree.controls.contains_key(&scoped) {
                                Some(scoped)
                            } else if tree.controls.contains_key(&pl) {
                                Some(pl)
                            } else {
                                None
                            }
                        })
                        .unwrap_or_else(|| win_lower.clone());
                    let parent_canonical = tree
                        .controls
                        .get(&parent_lower)
                        .map(|c| c.id.clone())
                        .unwrap_or_else(|| win_name.clone());
                    if let Some(child) = tree.controls.get_mut(&child_lower) {
                        child.parent = parent_canonical;
                    }
                    if let Some(parent) = tree.controls.get_mut(&parent_lower) {
                        if !parent.children.contains(&child_lower) {
                            parent.children.push(child_lower);
                        }
                    }
                }
            }
        }
        for (section_key, dest) in [("menus", &mut tree.menus), ("macros", &mut tree.macros)] {
            if let Some(section) = skin.get(section_key).and_then(|v| v.as_object()) {
                for (name, val) in section {
                    let mut list = Vec::new();
                    if let Some(elems) = val.get("elems").and_then(|v| v.as_array()) {
                        for elem in elems {
                            if let Some(obj) = elem.as_object() {
                                let mut map = BTreeMap::new();
                                for (k, v) in obj {
                                    if let Some(s) = v.as_str() {
                                        map.insert(k.to_ascii_lowercase(), s.to_string());
                                    }
                                }
                                list.push(map);
                            }
                        }
                    }
                    dest.insert(name.to_ascii_lowercase(), (name.clone(), list));
                }
            }
        }
        tree
    }

    /// Synthesize a minimal `SkinTree` when only flat `skin_controls` (`id -> TYPE`)
    /// are available (e.g., synthetic unit tests that populate `vm.ext.skin_controls`).
    pub fn from_control_types(controls: &dmrun_core::fast::HashMap<String, String>) -> Self {
        let mut tree = Self::default();
        let mut entries: Vec<(&String, &String)> = controls.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        // Insert roots first (no dot).
        for (id, ty) in &entries {
            if !id.contains('.') {
                let lower = id.to_ascii_lowercase();
                if !tree.controls.contains_key(&lower) {
                    let is_window = ty.eq_ignore_ascii_case("MAIN") || ty.eq_ignore_ascii_case("PANE");
                    if is_window {
                        tree.windows.push(lower.clone());
                    }
                    tree.controls.insert(
                        lower,
                        SkinControl::new((*id).clone(), ty.to_ascii_uppercase(), String::new(), is_window, ty.eq_ignore_ascii_case("PANE"), false),
                    );
                }
            }
        }
        // Insert qualified children (`win.child`).
        for (id, ty) in &entries {
            if let Some((parent, _)) = id.rsplit_once('.') {
                let lower = id.to_ascii_lowercase();
                let parent_lower = parent.to_ascii_lowercase();
                if !tree.controls.contains_key(&parent_lower) {
                    tree.windows.push(parent_lower.clone());
                    tree.controls.insert(
                        parent_lower.clone(),
                        SkinControl::new(parent.to_string(), "MAIN".into(), String::new(), true, false, false),
                    );
                }
                let parent_canon = tree.controls[&parent_lower].id.clone();
                tree.controls.insert(
                    lower.clone(),
                    SkinControl::new((*id).clone(), ty.to_ascii_uppercase(), parent_canon, false, false, false),
                );
                if let Some(p) = tree.controls.get_mut(&parent_lower) {
                    if !p.children.contains(&lower) {
                        p.children.push(lower);
                    }
                }
            }
        }
        tree
    }

    /// Resolve an authored/runtime control reference (`"win"`, `"win.ctrl"`, bare `"ctrl"`, or `":type"`).
    pub fn resolve_key(&self, query: &str) -> Option<String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(ty) = trimmed.strip_prefix(':') {
            let want = ty.trim().to_ascii_uppercase();
            if want.is_empty() {
                return None;
            }
            if let Some((k, _)) = self.controls.iter().find(|(_, c)| {
                c.control_type == want
                    && c.props
                        .get("is-default")
                        .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
            }) {
                return Some(k.clone());
            }
            return self
                .controls
                .iter()
                .find(|(_, c)| c.control_type == want)
                .map(|(k, _)| k.clone());
        }
        let lower = trimmed.to_ascii_lowercase();
        if self.controls.contains_key(&lower) {
            return Some(lower);
        }
        if !lower.contains('.') {
            let suffix = format!(".{lower}");
            let mut matches = self.controls.keys().filter(|k| k.ends_with(&suffix));
            if let Some(first) = matches.next() {
                if matches.next().is_none() {
                    return Some(first.clone());
                }
            }
        }
        None
    }

    fn collect_subtree_keys(&self, root_lower: &str) -> Vec<String> {
        let mut order = Vec::new();
        let mut seen = HashSet::new();
        let mut stack = vec![root_lower.to_string()];
        while let Some(key) = stack.pop() {
            if !seen.insert(key.clone()) {
                continue;
            }
            if let Some(ctrl) = self.controls.get(&key) {
                order.push(key.clone());
                for child in ctrl.children.iter().rev() {
                    stack.push(child.clone());
                }
            }
        }
        // Also capture any dot-prefixed descendants not yet reachable through `children`.
        let prefix = format!("{root_lower}.");
        for key in self.controls.keys() {
            if key.starts_with(&prefix) && seen.insert(key.clone()) {
                order.push(key.clone());
            }
        }
        order
    }

    fn remove_subtree(&mut self, root_lower: &str) -> Vec<String> {
        let keys = self.collect_subtree_keys(root_lower);
        if keys.is_empty() {
            return keys;
        }
        let removed_set: HashSet<&str> = keys.iter().map(String::as_str).collect();
        if let Some(parent_lower) = self
            .controls
            .get(root_lower)
            .map(|c| c.parent.to_ascii_lowercase())
            .filter(|p| !p.is_empty())
        {
            if let Some(parent) = self.controls.get_mut(&parent_lower) {
                parent.children.retain(|c| !removed_set.contains(c.as_str()));
            }
        }
        for key in &keys {
            self.controls.remove(key);
        }
        self.windows.retain(|w| !removed_set.contains(w.as_str()));
        keys
    }

    /// Deep-clone `src` (window, pane, menu, macro set, or scratch template `"window"`/`"pane"`/
    /// `"menu"`/`"macro"`) from `template` into `self` under `dst`, remapping all descendant IDs
    /// to `<dst>.<child>` and returning all cloned `(lowercased_id, uppercase_type)` pairs.
    pub fn winclone(&mut self, template: &SkinTree, src: &str, dst: &str) -> Vec<(String, String)> {
        let src = src.trim();
        let dst = dst.trim();
        if dst.is_empty() {
            return Vec::new();
        }
        let src_lower = src.to_ascii_lowercase();
        let dst_lower = dst.to_ascii_lowercase();

        // Scratch templates per BYOND reference when the skin has no section of that name.
        let has_template = template.controls.contains_key(&src_lower)
            || template.menus.contains_key(&src_lower)
            || template.macros.contains_key(&src_lower)
            || self.controls.contains_key(&src_lower);
        if !has_template {
            match src_lower.as_str() {
                "window" | "pane" => {
                    self.remove_subtree(&dst_lower);
                    let is_pane = src_lower == "pane";
                    let mut root = SkinControl::new(
                        dst.to_string(),
                        "MAIN".into(),
                        String::new(),
                        true,
                        is_pane,
                        true,
                    );
                    root.props.insert("is-visible".into(), "false".into());
                    if is_pane {
                        root.props.insert("is-pane".into(), "true".into());
                    }
                    self.controls.insert(dst_lower.clone(), root);
                    if !self.windows.contains(&dst_lower) {
                        self.windows.push(dst_lower.clone());
                    }
                    return vec![(dst_lower, "MAIN".into())];
                }
                "menu" => {
                    self.menus.insert(dst_lower.clone(), (dst.to_string(), Vec::new()));
                    return vec![(dst_lower, "MENU".into())];
                }
                "macro" => {
                    self.macros.insert(dst_lower.clone(), (dst.to_string(), Vec::new()));
                    return vec![(dst_lower, "MACRO".into())];
                }
                _ => {}
            }
        }

        // Menu or macro clone.
        if let Some((_, entries)) = template.menus.get(&src_lower).or_else(|| self.menus.get(&src_lower)).cloned() {
            self.menus.insert(dst_lower.clone(), (dst.to_string(), entries));
            return vec![(dst_lower, "MENU".into())];
        }
        if let Some((_, entries)) = template.macros.get(&src_lower).or_else(|| self.macros.get(&src_lower)).cloned() {
            self.macros.insert(dst_lower.clone(), (dst.to_string(), entries));
            return vec![(dst_lower, "MACRO".into())];
        }

        // Window/pane deep clone (from original template first, else current tree).
        let source_tree: &SkinTree = if template.controls.contains_key(&src_lower) {
            template
        } else {
            &*self
        };
        let subtree_keys = source_tree.collect_subtree_keys(&src_lower);
        if subtree_keys.is_empty() {
            self.remove_subtree(&dst_lower);
            let mut root = SkinControl::new(dst.to_string(), "MAIN".into(), String::new(), true, false, true);
            root.props.insert("is-visible".into(), "false".into());
            self.controls.insert(dst_lower.clone(), root);
            if !self.windows.contains(&dst_lower) {
                self.windows.push(dst_lower.clone());
            }
            return vec![(dst_lower, "MAIN".into())];
        }

        let src_prefix = format!("{src_lower}.");
        let remap_id = |orig: &str| -> String {
            let orig_lower = orig.to_ascii_lowercase();
            if orig_lower == src_lower {
                dst.to_string()
            } else if orig_lower.starts_with(&src_prefix) {
                format!("{dst}.{}", &orig[src_prefix.len()..])
            } else {
                format!("{dst}.{orig}")
            }
        };
        let remap_lower = |orig_lower: &str| -> String {
            if orig_lower == src_lower {
                dst_lower.clone()
            } else if let Some(rest) = orig_lower.strip_prefix(&src_prefix) {
                format!("{dst_lower}.{rest}")
            } else {
                format!("{dst_lower}.{orig_lower}")
            }
        };

        let mut cloned_nodes: Vec<(String, SkinControl)> = Vec::with_capacity(subtree_keys.len());
        for key in &subtree_keys {
            let Some(orig) = source_tree.controls.get(key) else { continue };
            let is_root = key == &src_lower;
            let new_id = remap_id(&orig.id);
            let new_lower = new_id.to_ascii_lowercase();
            let new_parent = if is_root {
                String::new()
            } else if orig.parent.is_empty() {
                dst.to_string()
            } else {
                remap_id(&orig.parent)
            };
            let new_children = orig.children.iter().map(|c| remap_lower(c)).collect();
            let mut props = orig.props.clone();
            if is_root {
                props.insert("is-visible".into(), "false".into());
            }
            cloned_nodes.push((
                new_lower,
                SkinControl {
                    id: new_id,
                    control_type: orig.control_type.clone(),
                    parent: new_parent,
                    children: new_children,
                    props,
                    mutated: BTreeSet::new(),
                    is_window: is_root,
                    is_pane: is_root && orig.is_pane,
                    dynamic: true,
                },
            ));
        }

        // Remove any previous clone under `dst_lower` (unless cloning onto self).
        if src_lower != dst_lower {
            self.remove_subtree(&dst_lower);
        }
        let mut out = Vec::with_capacity(cloned_nodes.len());
        for (lower, ctrl) in cloned_nodes {
            out.push((lower.clone(), ctrl.control_type.clone()));
            self.controls.insert(lower, ctrl);
        }
        if !self.windows.contains(&dst_lower) {
            self.windows.push(dst_lower);
        }
        out
    }

    /// Apply a `winset(client, control, params)` mutation to the live skin tree.
    pub fn apply_winset(
        &mut self,
        template: &SkinTree,
        control: &str,
        params: &str,
        decode_url: bool,
    ) -> WinsetDelta {
        let mut delta = WinsetDelta::default();
        let pairs = parse_winset_params(params, decode_url);
        let base_control = control.trim();

        // Group assignments by target control while preserving order.
        let mut batches: Vec<(String, Vec<(String, String)>)> = Vec::new();
        for (key, value) in pairs {
            if base_control.is_empty() {
                match key.as_str() {
                    "reset" => {
                        if normalize_flag(&value) == "true" {
                            *self = template.clone();
                            delta.reset = true;
                            batches.clear();
                        }
                        continue;
                    }
                    "browser-options" | "dpi" | "hwmode" | "sound" => {
                        self.client_props.insert(key, value);
                        continue;
                    }
                    "command" => continue,
                    _ => {}
                }
                if let Some((target, prop)) = key.rsplit_once('.') {
                    if !target.is_empty() && !prop.is_empty() {
                        if let Some((_, list)) = batches.last_mut().filter(|(t, _)| t.eq_ignore_ascii_case(target)) {
                            list.push((prop.to_string(), value));
                        } else {
                            batches.push((target.to_string(), vec![(prop.to_string(), value)]));
                        }
                    }
                }
            } else if let Some((_, list)) = batches.last_mut().filter(|(t, _)| t.eq_ignore_ascii_case(base_control)) {
                list.push((key, value));
            } else {
                batches.push((base_control.to_string(), vec![(key, value)]));
            }
        }

        for (target, props) in batches {
            self.apply_control_batch(&target, &props, &mut delta);
        }
        delta
    }

    fn apply_control_batch(&mut self, target: &str, props: &[(String, String)], delta: &mut WinsetDelta) {
        let target_lower = target.to_ascii_lowercase();
        let detached_parent = props
            .iter()
            .rev()
            .find(|(k, _)| k == "parent")
            .map(|(_, v)| is_detached_parent(v))
            .unwrap_or(false);

        if detached_parent {
            let resolved = self.resolve_key(target).unwrap_or_else(|| target_lower.clone());
            let removed = self.remove_subtree(&resolved);
            if removed.is_empty() {
                delta.removed.push(target_lower);
            } else {
                delta.removed.extend(removed);
            }
            return;
        }

        let explicit_parent = props
            .iter()
            .rev()
            .find(|(k, _)| k == "parent")
            .map(|(_, v)| v.trim().to_string())
            .filter(|v| !is_detached_parent(v));
        let explicit_type = props
            .iter()
            .rev()
            .find(|(k, _)| k == "type")
            .map(|(_, v)| v.trim().to_ascii_uppercase())
            .filter(|v| !v.is_empty());

        let key = if let Some(existing) = self.resolve_key(target) {
            existing
        } else if explicit_type.is_some() || explicit_parent.is_some() {
            // Check if creating a macro/menu item under an existing macro/menu set.
            if let Some(parent_ref) = &explicit_parent {
                let pl = parent_ref.to_ascii_lowercase();
                if let Some((_, entries)) = self.macros.get_mut(&pl) {
                    let mut entry = BTreeMap::new();
                    entry.insert("id".into(), target.to_string());
                    for (k, v) in props {
                        if k != "parent" {
                            entry.insert(k.clone(), v.clone());
                        }
                    }
                    entries.push(entry);
                    return;
                }
                if let Some((_, entries)) = self.menus.get_mut(&pl) {
                    let mut entry = BTreeMap::new();
                    entry.insert("id".into(), target.to_string());
                    for (k, v) in props {
                        if k != "parent" {
                            entry.insert(k.clone(), v.clone());
                        }
                    }
                    entries.push(entry);
                    return;
                }
            }
            let parent_key = explicit_parent
                .as_deref()
                .and_then(|p| self.resolve_key(p).or_else(|| Some(p.to_ascii_lowercase())));
            let parent_canon = parent_key
                .as_deref()
                .and_then(|pk| self.controls.get(pk).map(|c| c.id.clone()))
                .or_else(|| explicit_parent.clone())
                .unwrap_or_default();
            let control_type = explicit_type.unwrap_or_else(|| {
                if parent_canon.is_empty() {
                    "MAIN".into()
                } else {
                    "LABEL".into()
                }
            });
            let is_window = parent_canon.is_empty() && matches!(control_type.as_str(), "MAIN" | "PANE");
            let is_pane = control_type == "PANE"
                || props
                    .iter()
                    .any(|(k, v)| k == "is-pane" && normalize_flag(v) == "true");
            let canonical_id = if target.contains('.') || parent_canon.is_empty() {
                target.to_string()
            } else {
                format!("{parent_canon}.{target}")
            };
            let full_lower = canonical_id.to_ascii_lowercase();
            let ctrl = SkinControl::new(
                canonical_id,
                control_type.clone(),
                parent_canon,
                is_window,
                is_pane,
                true,
            );
            self.controls.insert(full_lower.clone(), ctrl);
            if is_window && !self.windows.contains(&full_lower) {
                self.windows.push(full_lower.clone());
            }
            if let Some(pk) = parent_key {
                if let Some(parent_ctrl) = self.controls.get_mut(&pk) {
                    if !parent_ctrl.children.contains(&full_lower) {
                        parent_ctrl.children.push(full_lower.clone());
                    }
                }
            }
            delta.added.push((full_lower.clone(), control_type.clone()));
            if target_lower != full_lower {
                delta.added.push((target_lower, control_type));
            }
            full_lower
        } else {
            return;
        };

        // Handle reparenting if parent changed on an existing control.
        if let Some(new_parent_raw) = explicit_parent {
            let new_parent_key = self
                .resolve_key(&new_parent_raw)
                .unwrap_or_else(|| new_parent_raw.to_ascii_lowercase());
            let old_parent_key = self
                .controls
                .get(&key)
                .map(|c| c.parent.to_ascii_lowercase())
                .unwrap_or_default();
            if old_parent_key != new_parent_key && new_parent_key != key {
                if !old_parent_key.is_empty() {
                    if let Some(old_p) = self.controls.get_mut(&old_parent_key) {
                        old_p.children.retain(|c| c != &key);
                    }
                }
                let new_parent_canon = self
                    .controls
                    .get(&new_parent_key)
                    .map(|c| c.id.clone())
                    .unwrap_or(new_parent_raw);
                if let Some(ctrl) = self.controls.get_mut(&key) {
                    ctrl.parent = new_parent_canon;
                    ctrl.mutated.insert("parent".into());
                }
                if let Some(new_p) = self.controls.get_mut(&new_parent_key) {
                    if !new_p.children.contains(&key) {
                        new_p.children.push(key.clone());
                    }
                }
            }
        }

        let Some(ctrl) = self.controls.get_mut(&key) else {
            return;
        };
        let is_list = props
            .iter()
            .rev()
            .find(|(k, _)| k == "is-list")
            .map(|(_, v)| normalize_flag(v) == "true")
            .unwrap_or_else(|| ctrl.props.get("is-list").is_some_and(|v| v == "true"));

        for (k, v) in props {
            if k == "parent" || k == "type" || k == "id" {
                continue;
            }
            let normalized = if is_flag_prop(k) {
                normalize_flag(v)
            } else if k == "cells" {
                normalize_cells(ctrl.props.get("cells").map(String::as_str), v, is_list)
            } else if k == "current-cell" {
                normalize_current_cell(v, is_list)
            } else {
                v.clone()
            };
            if k == "is-pane" {
                ctrl.is_pane = normalized == "true";
            }
            ctrl.props.insert(k.clone(), normalized);
            ctrl.mutated.insert(k.clone());
        }
    }

    fn control_prop(&self, key: &str, prop: &str, allow_static_viewport: bool) -> Option<String> {
        let ctrl = self.controls.get(key)?;
        // Live-only viewport metrics always round-trip unless static fallback is permitted.
        if !allow_static_viewport
            && matches!(
                prop,
                "inner-size"
                    | "outer-size"
                    | "is-minimized"
                    | "is-maximized"
                    | "focus"
                    | "mouse-pos"
                    | "zoom"
                    | "icon-size"
            )
        {
            return None;
        }
        // Static primary viewport controls (`MAP`, `CHILD`, `mainwindow`, `mapwindow`)
        // defer `pos`/`size` to the live client unless explicitly mutated via `winset`.
        if !allow_static_viewport
            && matches!(prop, "pos" | "size")
            && !ctrl.dynamic
            && !ctrl.mutated.contains(prop)
            && (matches!(ctrl.control_type.as_str(), "MAP" | "CHILD")
                || matches!(key, "mainwindow" | "mapwindow"))
        {
            return None;
        }
        Some(match prop {
            "id" => ctrl.id.clone(),
            "type" => ctrl.control_type.clone(),
            "parent" => ctrl.parent.clone(),
            "children" => ctrl
                .children
                .iter()
                .filter_map(|c| self.controls.get(c).map(|cc| cc.id.as_str()))
                .collect::<Vec<_>>()
                .join(";"),
            "is-visible" => ctrl.props.get("is-visible").cloned().unwrap_or_else(|| {
                if ctrl.is_window && ctrl.dynamic {
                    "false".into()
                } else {
                    "true".into()
                }
            }),
            "is-disabled" | "is-checked" | "is-default" | "is-list" | "is-transparent" => ctrl
                .props
                .get(prop)
                .cloned()
                .unwrap_or_else(|| "false".into()),
            "is-pane" => if ctrl.is_pane { "true" } else { "false" }.into(),
            "cells" => ctrl.props.get("cells").cloned().unwrap_or_else(|| {
                if ctrl.control_type == "GRID" {
                    "0x0".into()
                } else {
                    String::new()
                }
            }),
            "current-cell" => ctrl.props.get("current-cell").cloned().unwrap_or_else(|| {
                if ctrl.control_type == "GRID" {
                    "0,0".into()
                } else {
                    String::new()
                }
            }),
            "pos" => ctrl.props.get("pos").cloned().unwrap_or_else(|| "0,0".into()),
            "size" => ctrl.props.get("size").cloned().unwrap_or_else(|| "0x0".into()),
            "saved-params" | "text" => ctrl.props.get(prop).cloned().unwrap_or_default(),
            other => ctrl.props.get(other).cloned().unwrap_or_default(),
        })
    }

    fn global_prop(&self, prop: &str) -> Option<String> {
        Some(match prop {
            "windows" => self
                .windows
                .iter()
                .filter_map(|w| self.controls.get(w))
                .filter(|c| !c.is_pane)
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>()
                .join(";"),
            "panes" => self
                .windows
                .iter()
                .filter_map(|w| self.controls.get(w))
                .filter(|c| c.is_pane)
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>()
                .join(";"),
            "menus" => self
                .menus
                .values()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(";"),
            "macros" => self
                .macros
                .values()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(";"),
            "dpi" => self
                .client_props
                .get("dpi")
                .cloned()
                .unwrap_or_else(|| "1".into()),
            "hwmode" => self
                .client_props
                .get("hwmode")
                .cloned()
                .unwrap_or_else(|| "true".into()),
            "sound" => self
                .client_props
                .get("sound")
                .cloned()
                .unwrap_or_else(|| "true".into()),
            "browser-options" => self
                .client_props
                .get("browser-options")
                .cloned()
                .unwrap_or_default(),
            _ => return None,
        })
    }

    /// Answer a `winget(client, controls, props)` query from the live server-side
    /// skin tree when all requested controls and properties are known. Returns
    /// `None` when the query requires a live client round-trip (viewport metrics
    /// or controls/macro sets not present in this tree).
    pub fn query(
        &self,
        controls: &[String],
        props: &[String],
        allow_static_viewport: bool,
    ) -> Option<String> {
        if props.is_empty() {
            return None;
        }
        let lower_props: Vec<String> = props.iter().map(|p| p.to_ascii_lowercase()).collect();

        // Global special winget (empty control id).
        if controls.len() == 1 && controls[0].is_empty() {
            if lower_props.len() == 1 {
                return self.global_prop(&lower_props[0]);
            }
            let mut parts = Vec::with_capacity(lower_props.len());
            for (orig, prop) in props.iter().zip(&lower_props) {
                let val = self.global_prop(prop)?;
                parts.push(format!("{orig}={}", encode_winget_multi_value(&val)));
            }
            return Some(parts.join(";"));
        }

        let has_wildcard = controls.iter().any(|c| c.ends_with(".*"));
        // Single wildcard macro/menu set query (e.g., `"custom.*"`).
        if controls.len() == 1 && has_wildcard {
            let prefix = controls[0].strip_suffix(".*")?.to_ascii_lowercase();
            if let Some((set_name, entries)) = self.macros.get(&prefix).or_else(|| self.menus.get(&prefix)) {
                let mut parts = Vec::new();
                for entry in entries {
                    let Some(id) = entry.get("id").or_else(|| entry.get("name")).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    for (orig_prop, prop) in props.iter().zip(&lower_props) {
                        let val = match prop.as_str() {
                            "id" => id.clone(),
                            "parent" => set_name.clone(),
                            "is-disabled" => entry.get("is-disabled").cloned().unwrap_or_else(|| "false".into()),
                            other => entry.get(other).cloned().unwrap_or_default(),
                        };
                        parts.push(format!("{set_name}.{id}.{orig_prop}={}", encode_winget_multi_value(&val)));
                    }
                }
                return Some(parts.join(";"));
            }
        }

        // Expand control list (supporting wildcards `win.*`, `:type`, bare IDs, and full IDs).
        let mut expanded: Vec<(String, String)> = Vec::new();
        for raw_ctrl in controls {
            if let Some(prefix) = raw_ctrl.strip_suffix(".*") {
                let root_key = self.resolve_key(prefix)?;
                for key in self.collect_subtree_keys(&root_key) {
                    if let Some(ctrl) = self.controls.get(&key) {
                        expanded.push((ctrl.id.clone(), key));
                    }
                }
            } else {
                let key = self.resolve_key(raw_ctrl)?;
                expanded.push((raw_ctrl.clone(), key));
            }
        }
        if expanded.is_empty() {
            return None;
        }

        let multi_controls = controls.len() > 1 || has_wildcard;
        if !multi_controls && lower_props.len() == 1 {
            return self.control_prop(&expanded[0].1, &lower_props[0], allow_static_viewport);
        }
        if !multi_controls {
            let mut parts = Vec::with_capacity(lower_props.len());
            for (orig_prop, prop) in props.iter().zip(&lower_props) {
                let val = self.control_prop(&expanded[0].1, prop, allow_static_viewport)?;
                parts.push(format!("{orig_prop}={}", encode_winget_multi_value(&val)));
            }
            return Some(parts.join(";"));
        }
        let mut parts = Vec::with_capacity(expanded.len() * lower_props.len());
        for (label, key) in &expanded {
            for (orig_prop, prop) in props.iter().zip(&lower_props) {
                let val = self.control_prop(key, prop, allow_static_viewport)?;
                parts.push(format!("{label}.{orig_prop}={}", encode_winget_multi_value(&val)));
            }
        }
        Some(parts.join(";"))
    }
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).map(|s| s.replace("\\\"", "\"")).unwrap_or_else(|| s.to_string())
}

fn unquote_skin_text(s: &str) -> String {
    let s = s.trim();
    let Some(quoted) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return s.to_owned();
    };
    let mut text = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some('t') => text.push('\t'),
            Some(c @ ('"' | '\\')) => text.push(c),
            Some(c) => { text.push('\\'); text.push(c); }
            None => text.push('\\'),
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;


    #[test]
    fn map_payload_keeps_authored_font_defaults_and_lists_all_font_resources() {
        let resources = ["font.ttf", "font2.OtF", "web.woff", "web.woff2", "web.woff2", "other.png"].map(String::from);
        let fonts = json!(fonts(&resources));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("skin.dmf");
        std::fs::write(&path, r#"
window "map"
    elem "view"
        type = MAP
        is-default = true
        font-family = "Fusion Pixel 12px Mono zh_hans"
        font-size = 9
        style = ".maptext {font-family: 'Spess Font'}"
"#).unwrap();
        let skin = load_payload(&[path], &fonts).unwrap();
        assert_eq!(skin["fonts"], json!(["font.ttf", "font2.OtF", "web.woff", "web.woff2"]));
        let map = &skin["windows"]["map"]["elems"][0];
        assert_eq!(map["font-family"], "Fusion Pixel 12px Mono zh_hans");
        assert_eq!(map["font-size"], "9");
        assert_eq!(map["style"], ".maptext {font-family: 'Spess Font'}");
    }

    #[test]
    fn rejects_binary_and_oversized_dmf_without_rejecting_empty_text() {
        assert_eq!(parse("").unwrap(), json!({ "windows": {}, "macros": {}, "menus": {} }));
        assert!(parse("window \"map\"\0\x01").is_err());
        assert!(parse(&"x".repeat(MAX_SKIN_BYTES + 1)).is_err());
        assert!(parse(&"x".repeat((64 << 10) + 1)).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("skin.dmf");
        std::fs::write(&path, b"window \"\x00\x01\"").unwrap();
        assert!(read(&path).is_err());
        let latin1 = dir.path().join("latin1.dmf");
        std::fs::write(&latin1, b"window \"\xff\"").unwrap();
        assert_eq!(read(&latin1).unwrap(), "window \"\u{00ff}\"");
    }

    #[test]
    fn parses_windows_and_elements() {
        let skin = parse(
            "macro \"default\"\n\telem \"x\"\n\t\tname = \"SHIFT\"\n\nwindow \"mapwindow\"\n\telem \"mapwindow\"\n\t\ttype = MAIN\n\t\tsize = 640x480\n    elem \"title\"\n\t\ttype = BROWSER\n\t\tanchor1 = 0,0\n\t\ton-status = \".winset \\\"a=b\\\" \"\n\t\tis-visible = false\nwindow \"map_screen\"\n\telem \"map\"\n\t\ttype = MAP\n",
        ).unwrap();
        let w = &skin["windows"];
        assert!(w.get("default").is_none());
        let elems = w["mapwindow"]["elems"].as_array().unwrap();
        assert_eq!(elems.len(), 2);
        assert_eq!(elems[1]["id"], "title");
        assert_eq!(elems[1]["type"], "BROWSER");
        assert_eq!(elems[1]["anchor1"], "0,0");
        assert_eq!(elems[1]["is-visible"], "false");
        assert_eq!(elems[1]["on-status"], ".winset \"a=b\" ");
        assert_eq!(w["map_screen"]["elems"][0]["type"], "MAP");
    }

    #[test]
    fn parses_macros_and_menus_in_source_order() {
        let skin = parse(r#"
macro "empty"
macro "custom"
    elem "pause"
        name = "CTRL+P"
        command = ".winset \"hud.is-visible=false\"\nsay ready"
        is-disabled = true
    elem
        name = "Any+UP"
        command = ".keyup [[*]]"
menu "file"
    elem
        name = "&File"
        command = ""
    elem "reconnect"
        name = "Reconnect\tF2"
        command = ".reconnect"
        category = "&File"
window "main"
    elem "main"
        type = MAIN
        macro = "custom"
        menu = "file"
"#).unwrap();
        assert_eq!(skin["macros"], json!({
            "empty": {"elems": []},
            "custom": {"elems": [
                {"id": "pause", "name": "CTRL+P", "command": ".winset \"hud.is-visible=false\"\nsay ready", "is-disabled": "true"},
                {"name": "Any+UP", "command": ".keyup [[*]]"}
            ]}
        }));
        assert_eq!(skin["menus"]["file"]["elems"], json!([
            {"name": "&File", "command": ""},
            {"id": "reconnect", "name": "Reconnect\tF2", "command": ".reconnect", "category": "&File"}
        ]));
        assert_eq!(skin["windows"]["main"]["elems"][0]["macro"], "custom");
        assert_eq!(skin["windows"]["main"]["elems"][0]["menu"], "file");
    }

    fn game_skin(game: &str) -> Option<Value> {
        let sibling = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let home_checkout = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("code/ss13"));
        for root in std::iter::once(sibling).chain(home_checkout) {
            let path = root.join(game).join("interface/skin.dmf");
            match read(&path) {
                Ok(text) => return Some(parse(&text).unwrap()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("read {}: {error}", path.display()),
            }
        }
        eprintln!("skipping optional {game} skin fixture");
        None
    }

    #[test]
    fn parses_goonstation_skin() {
        let Some(skin) = game_skin("games/goonstation") else { return };
        let macros = skin["macros"]["base_macro"]["elems"].as_array().unwrap();
        assert_eq!(skin["macros"]["input_box_macro"]["elems"], json!([]));
        assert!(macros.iter().any(|m| m["id"] == "asaymacro" && m["name"] == "CTRL+T" && m["command"] == "asay"));
        assert!(macros.iter().any(|m| m.get("id").is_none() && m["name"] == "Any" && m["command"] == ".keydown [[*]]"));
        assert!(macros.iter().any(|m| m.get("id").is_none() && m["name"] == "Any+UP" && m["command"] == ".keyup [[*]]"));
        assert_eq!(skin["windows"]["mainwindow"]["elems"][0]["macro"], "base_macro");
        assert!(skin["menus"]["menu"]["elems"].as_array().unwrap()
            .iter().any(|m| m["id"] == "auth_logout" && m["is-disabled"] == "true"));
    }

    #[test]
    fn parses_splurt_skin() {
        let Some(skin) = game_skin("SPLURT-zh") else { return };
        let macros = skin["macros"]["default"]["elems"].as_array().unwrap();
        assert!(macros.iter().any(|m| m["id"] == "Shift" && m["name"] == "SHIFT"
            && m["command"].as_str().unwrap().contains("\nKeyDown Shift")));
        assert!(macros.iter().any(|m| m["id"] == "ShiftUp" && m["name"] == "SHIFT+UP"
            && m["command"].as_str().unwrap().contains("\nKeyUp Shift")));
        assert_eq!(skin["windows"]["mainwindow"]["elems"][0]["macro"], "default");
    }

    #[test]
    fn skin_tree_deep_clones_mutates_and_answers_full_winget_queries() {
        let dmf = r#"
macro "keys"
    elem "say_key"
        name = "T"
        command = "say"
menu "mainmenu"
    elem "quit"
        name = "Quit"
        command = ".quit"
window "mainwindow"
    elem "mainwindow"
        type = MAIN
        pos = 0,0
        size = 800x600
        saved-params = "pos;size"
    elem "map"
        type = MAP
        is-default = true
window "dialog"
    elem "dialog"
        type = MAIN
        pos = 10,20
        size = 300x200
        is-visible = false
        saved-params = "pos;size"
    elem "title_lbl"
        type = LABEL
        pos = 8,8
        size = 200x20
        text = "Header"
    elem "name_in"
        type = INPUT
        pos = 8,32
        size = 200x24
        text = "default"
    elem "items_grid"
        type = GRID
        pos = 8,64
        size = 280x100
        cells = 2x3
        current-cell = 1,1
    elem "ok_btn"
        type = BUTTON
        pos = 8,170
        size = 80x24
        text = "OK"
    elem "tabs"
        type = TAB
        tabs = "a,b"
    elem "view_browser"
        type = BROWSER
    elem "log_out"
        type = OUTPUT
"#;
        let template = SkinTree::from_dmf(dmf).unwrap();
        let mut live = template.clone();

        // Deep-clone dialog -> dlg_copy with all 7 descendant controls remapped.
        let cloned = live.winclone(&template, "dialog", "dlg_copy");
        assert_eq!(cloned.len(), 8);
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy" && ty == "MAIN"));
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy.title_lbl" && ty == "LABEL"));
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy.name_in" && ty == "INPUT"));
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy.items_grid" && ty == "GRID"));
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy.ok_btn" && ty == "BUTTON"));
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy.tabs" && ty == "TAB"));
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy.view_browser" && ty == "BROWSER"));
        assert!(cloned.iter().any(|(id, ty)| id == "dlg_copy.log_out" && ty == "OUTPUT"));

        // Cloned window starts hidden and preserves cloned properties.
        assert_eq!(live.query(&["dlg_copy".into()], &["is-visible".into()], false).as_deref(), Some("false"));
        assert_eq!(live.query(&["dlg_copy.title_lbl".into()], &["text".into()], false).as_deref(), Some("Header"));
        assert_eq!(live.query(&["dlg_copy.items_grid".into()], &["cells".into()], false).as_deref(), Some("2x3"));
        assert_eq!(live.query(&["dlg_copy.items_grid".into()], &["parent".into()], false).as_deref(), Some("dlg_copy"));

        // Mutate cloned window, grid cells (-1 preserves dimension), input text, label text, visibility, disabled.
        live.apply_winset(&template, "dlg_copy", "is-visible=true;pos=50,60;size=400x300", false);
        live.apply_winset(&template, "dlg_copy.items_grid", "cells=-1,5;current-cell=2,4", false);
        live.apply_winset(&template, "dlg_copy.name_in", "text=\"Alice; Bob\";is-disabled=true", false);
        live.apply_winset(&template, "dlg_copy.title_lbl", "text=\"Updated Title\"", false);

        // Template `dialog` stays untouched; `dlg_copy` reflects every mutation.
        assert_eq!(live.query(&["dialog.title_lbl".into()], &["text".into()], false).as_deref(), Some("Header"));
        assert_eq!(live.query(&["dlg_copy.title_lbl".into()], &["text".into()], false).as_deref(), Some("Updated Title"));
        assert_eq!(live.query(&["dlg_copy.name_in".into()], &["text".into()], false).as_deref(), Some("Alice; Bob"));
        assert_eq!(live.query(&["dlg_copy.name_in".into()], &["is-disabled".into()], false).as_deref(), Some("true"));
        assert_eq!(live.query(&["dlg_copy.items_grid".into()], &["cells".into()], false).as_deref(), Some("2x5"));
        assert_eq!(live.query(&["dlg_copy.items_grid".into()], &["current-cell".into()], false).as_deref(), Some("2,4"));

        // Multi-property & multi-control queries + global queries (`windows`, `dpi`, `hwmode`, `children`, `saved-params`).
        let multi = live
            .query(
                &["dlg_copy".into()],
                &["id".into(), "type".into(), "pos".into(), "size".into(), "is-visible".into(), "saved-params".into()],
                false,
            )
            .unwrap();
        assert_eq!(multi, "id=dlg_copy;type=MAIN;pos=50,60;size=400x300;is-visible=true;saved-params=pos%3Bsize");
        let children = live.query(&["dlg_copy".into()], &["children".into()], false).unwrap();
        assert!(children.contains("dlg_copy.items_grid") && children.contains("dlg_copy.ok_btn"));
        assert_eq!(live.query(&["".into()], &["windows".into()], false).as_deref(), Some("mainwindow;dialog;dlg_copy"));
        assert_eq!(live.query(&["".into()], &["dpi".into(), "hwmode".into()], false).as_deref(), Some("dpi=1;hwmode=true"));
        assert_eq!(live.query(&[":map".into()], &["type".into()], false).as_deref(), Some("MAP"));
        // Static primary map `size` defers to live client round-trip (`None`).
        assert_eq!(live.query(&["mainwindow.map".into()], &["size".into()], false), None);

        // Scratch pane clone + dynamic child + parent=none recursive deletion.
        let pane = live.winclone(&template, "pane", "dyn_pane");
        assert_eq!(pane, vec![("dyn_pane".into(), "MAIN".into())]);
        assert_eq!(live.query(&["".into()], &["panes".into()], false).as_deref(), Some("dyn_pane"));
        let add_delta = live.apply_winset(&template, "dyn_lbl", "type=label;parent=dyn_pane;text=Hi", false);
        assert!(add_delta.added.iter().any(|(id, ty)| id == "dyn_pane.dyn_lbl" && ty == "LABEL"));
        assert_eq!(live.query(&["dyn_pane.dyn_lbl".into()], &["text".into()], false).as_deref(), Some("Hi"));

        let del_delta = live.apply_winset(&template, "dlg_copy", "parent=none", false);
        assert_eq!(del_delta.removed.len(), 8);
        assert_eq!(live.query(&["dlg_copy.items_grid".into()], &["cells".into()], false), None);

        // Global reset=true restores original template.
        let reset_delta = live.apply_winset(&template, "", "reset=true", false);
        assert!(reset_delta.reset);
        assert_eq!(live.query(&["".into()], &["panes".into()], false).as_deref(), Some(""));
    }

    #[test]
    fn read_decodes_latin1_dmf_bytes_with_utf8_fast_path() {
        let dir = std::env::temp_dir().join(format!("dmrun_skin_latin1_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.dmf");
        let mut raw = b"window \"mainwindow\"\n\telem \"mainwindow\"\n\t\ttype = MAIN\n\t\ttitle = \"Caf".to_vec();
        raw.push(0xe9); // Latin-1 'é'
        raw.extend_from_slice(b" ");
        raw.push(0x92); // Windows-1252 right single quote byte
        raw.extend_from_slice(b"\"\n");
        std::fs::write(&path, &raw).unwrap();
        let text = read(&path).expect("Latin-1 DMF must decode without UTF-8 error");
        let skin = parse(&text).expect("decoded Latin-1 DMF must parse cleanly");
        let title = skin["windows"]["mainwindow"]["elems"][0]["title"].as_str().unwrap();
        assert_eq!(title, "Caf\u{00e9} \u{0092}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
