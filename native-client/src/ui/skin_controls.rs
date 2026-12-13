use crate::ui::chat_html::parse_chat_html;

use egui::{Color32, CornerRadius, Key, Pos2, Vec2};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

const MAX_OUTPUT_LINES: usize = 300;

/// Actions emitted when the user interacts with a rendered `.dmf` skin window or control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkinControlAction {
    Command(String),
    Verb { verb: String, arg: String },
    Topic(String),
    CloseWindow(String),
    TabChanged { control: String, tab: String },
    GridCellClicked { control: String, col: u32, row: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinActionButton {
    pub id: String,
    pub label: String,
    pub command: String,
    pub is_checked: bool,
    pub tooltip: Option<String>,
}

/// One window, pane, or interactive control in the client-side `.dmf` skin tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSkinControl {
    /// Canonical casing ID (e.g., `"dialog"`, `"dialog.ok_btn"`, `"clone1.grid"`).
    pub id: String,
    /// Uppercase BYOND control type (`MAIN`, `PANE`, `BUTTON`, `INPUT`, `LABEL`, `GRID`, `TAB`, `OUTPUT`, ...).
    pub control_type: String,
    /// Canonical parent control ID (empty string for top-level windows/panes).
    pub parent: String,
    /// Ordered lowercased full IDs of direct child controls.
    pub children: Vec<String>,
    /// Live properties (`lowercased key -> value`).
    pub props: BTreeMap<String, String>,
    /// True for top-level windows and panes.
    pub is_window: bool,
    /// True when `is-pane=true` or cloned from `"pane"`.
    pub is_pane: bool,
    /// True for runtime-cloned / dynamically created controls removed on `reset=true`.
    pub dynamic: bool,
    /// Live text buffer for `INPUT` controls (kept synchronized with `props["text"]`).
    pub input_buffer: String,
    /// Cell text contents for `GRID` controls keyed by 1-based `(col, row)`.
    pub grid_cells: BTreeMap<(u32, u32), String>,
    /// Scrollable rich output lines for `OUTPUT` controls.
    pub output_lines: VecDeque<String>,
    /// Currently selected tab index for `TAB` controls.
    pub active_tab: usize,
}

impl ClientSkinControl {
    fn new(
        id: String,
        control_type: String,
        parent: String,
        is_window: bool,
        is_pane: bool,
        dynamic: bool,
    ) -> Self {
        Self {
            id,
            control_type,
            parent,
            children: Vec::new(),
            props: BTreeMap::new(),
            is_window,
            is_pane,
            dynamic,
            input_buffer: String::new(),
            grid_cells: BTreeMap::new(),
            output_lines: VecDeque::new(),
            active_tab: 0,
        }
    }

    pub fn is_visible(&self) -> bool {
        match self.props.get("is-visible") {
            Some(v) => v.eq_ignore_ascii_case("true") || v == "1",
            None => !(self.is_window && self.dynamic),
        }
    }

    pub fn is_disabled(&self) -> bool {
        self.props
            .get("is-disabled")
            .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
    }

    pub fn is_checked(&self) -> bool {
        self.props
            .get("is-checked")
            .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
    }

    pub fn parsed_size(&self) -> Option<(f32, f32)> {
        parse_dim_pair(self.props.get("size")?.as_str())
    }

    pub fn parsed_pos(&self) -> Option<(f32, f32)> {
        parse_pos_pair(self.props.get("pos")?.as_str())
    }

    pub fn parsed_cells(&self) -> (u32, u32) {
        self.props
            .get("cells")
            .and_then(|s| parse_grid_cells(s))
            .unwrap_or((1, 1))
    }

    pub fn parsed_current_cell(&self) -> (u32, u32) {
        self.props
            .get("current-cell")
            .and_then(|s| parse_grid_cells(s))
            .unwrap_or((1, 1))
    }

    pub fn parsed_tabs(&self) -> Vec<String> {
        self.props
            .get("tabs")
            .map(|raw| {
                raw.split([',', ';'])
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// One key-binding macro inside a `.dmf` macro set (e.g. `default` -> `Any` / `Any+UP`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSkinMacro {
    pub id: String,
    pub name: String,
    pub command: String,
    pub is_disabled: bool,
    pub extra: BTreeMap<String, String>,
}

impl ClientSkinMacro {
    fn prop(&self, prop: &str) -> String {
        match prop {
            "id" => self.id.clone(),
            "name" => self.name.clone(),
            "command" => self.command.clone(),
            "is-disabled" => if self.is_disabled { "true" } else { "false" }.to_string(),
            other => self.extra.get(other).cloned().unwrap_or_default(),
        }
    }
}

/// Named `.dmf` macro set (e.g., `"default"`, `"hotkeymode"`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientSkinMacroSet {
    pub id: String,
    pub elems: Vec<ClientSkinMacro>,
}

/// Complete client-side live `.dmf` skin control tree supporting `winclone`, `winset`,
/// `winshow`, `winget`, runtime `.dmf` macro sets, and native launcher `egui` rendering.
#[derive(Debug, Clone)]
pub struct ClientSkinTree {
    template_controls: BTreeMap<String, ClientSkinControl>,
    template_windows: Vec<String>,
    template_macro_sets: BTreeMap<String, ClientSkinMacroSet>,
    template_active_macro_set: String,
    pub controls: BTreeMap<String, ClientSkinControl>,
    pub windows: Vec<String>,
    pub client_props: BTreeMap<String, String>,
    pub macro_sets: BTreeMap<String, ClientSkinMacroSet>,
    pub main_window: String,
    pub main_control_id: String,
    pub active_macro_set: String,
    /// Explicit runtime `right-click` override for the main MAP control (survives out-of-order
    /// `winset` before `/skin` loads and window-name aliases like `mapwindow.map` vs `map_screen.map`).
    main_map_right_click_override: Option<bool>,
}

impl Default for ClientSkinTree {
    fn default() -> Self {
        Self {
            template_controls: BTreeMap::new(),
            template_windows: Vec::new(),
            template_macro_sets: BTreeMap::new(),
            template_active_macro_set: "default".to_string(),
            controls: BTreeMap::new(),
            windows: Vec::new(),
            client_props: BTreeMap::new(),
            macro_sets: BTreeMap::new(),
            main_window: "mainwindow".to_string(),
            main_control_id: "mainwindow".to_string(),
            active_macro_set: "default".to_string(),
            main_map_right_click_override: None,
        }
    }
}

impl ClientSkinTree {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse a DMRun `ServerPacket::Skin(Value)` JSON payload into a live `ClientSkinTree`.
    pub fn from_skin_json(skin: &Value) -> Self {
        let mut tree = Self::new();
        tree.load_skin_json(skin);
        tree
    }

    /// Replace the template & live control tree from a DMRun `skin` JSON payload.
    pub fn load_skin_json(&mut self, skin: &Value) {
        // Also tolerate a `{ "t": "winclone", "src": ..., "id": ... }` envelope cleanly.
        if skin.get("t").and_then(Value::as_str) == Some("winclone") {
            if let (Some(src), Some(dst)) = (
                skin.get("src").and_then(Value::as_str),
                skin.get("id").and_then(Value::as_str),
            ) {
                self.winclone(src, dst);
            }
            return;
        }

        let mut controls: BTreeMap<String, ClientSkinControl> = BTreeMap::new();
        let mut windows: Vec<String> = Vec::new();

        if let Some(win_map) = skin.get("windows").and_then(Value::as_object) {
            for (win_name, win_val) in win_map {
                let win_lower = win_name.to_ascii_lowercase();
                if !controls.contains_key(&win_lower) {
                    windows.push(win_lower.clone());
                    controls.insert(
                        win_lower.clone(),
                        ClientSkinControl::new(
                            win_name.clone(),
                            "MAIN".into(),
                            String::new(),
                            true,
                            false,
                            false,
                        ),
                    );
                }

                let Some(elems) = win_val.get("elems").and_then(Value::as_array) else {
                    continue;
                };
                let mut child_records: Vec<(String, Option<String>)> = Vec::new();

                for elem in elems {
                    let Some(obj) = elem.as_object() else {
                        continue;
                    };
                    let Some(elem_id) = obj.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let elem_lower = elem_id.to_ascii_lowercase();
                    let ty = obj
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("MAIN")
                        .to_ascii_uppercase();

                    if elem_lower == win_lower {
                        let root = controls.get_mut(&win_lower).unwrap();
                        root.id = elem_id.to_string();
                        root.control_type = ty;
                        for (k, v) in obj {
                            if k.eq_ignore_ascii_case("id") || k.eq_ignore_ascii_case("type") {
                                continue;
                            }
                            if let Some(val_str) = v.as_str() {
                                let kl = k.to_ascii_lowercase();
                                let norm = normalize_prop(&kl, None, val_str, false);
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
                            .and_then(Value::as_str)
                            .map(|s| s.trim().to_string())
                            .filter(|s| !is_detached_parent(s));

                        let is_list = obj
                            .get("is-list")
                            .and_then(Value::as_str)
                            .is_some_and(|s| normalize_flag(s) == "true");

                        let mut ctrl = ClientSkinControl::new(
                            full_id,
                            ty,
                            win_name.clone(),
                            false,
                            false,
                            false,
                        );
                        for (k, v) in obj {
                            if k.eq_ignore_ascii_case("id")
                                || k.eq_ignore_ascii_case("type")
                                || k.eq_ignore_ascii_case("parent")
                            {
                                continue;
                            }
                            if let Some(val_str) = v.as_str() {
                                let kl = k.to_ascii_lowercase();
                                let norm = normalize_prop(&kl, None, val_str, is_list);
                                if kl == "text" {
                                    ctrl.input_buffer = norm.clone();
                                }
                                ctrl.props.insert(kl, norm);
                            }
                        }
                        if let Some(cur_tab) = ctrl.props.get("current-tab").cloned() {
                            let tabs = ctrl.parsed_tabs();
                            if let Some(idx) =
                                tabs.iter().position(|t| t.eq_ignore_ascii_case(&cur_tab))
                            {
                                ctrl.active_tab = idx;
                            }
                        }
                        controls.insert(full_lower.clone(), ctrl);
                        child_records.push((full_lower, explicit_parent));
                    }
                }

                // Second pass: wire parent -> child links.
                for (child_lower, explicit_parent) in child_records {
                    let parent_lower = explicit_parent
                        .as_deref()
                        .and_then(|p| {
                            let pl = p.to_ascii_lowercase();
                            let scoped = format!("{win_lower}.{pl}");
                            if controls.contains_key(&scoped) {
                                Some(scoped)
                            } else if controls.contains_key(&pl) {
                                Some(pl)
                            } else {
                                None
                            }
                        })
                        .unwrap_or_else(|| win_lower.clone());
                    let parent_canon = controls
                        .get(&parent_lower)
                        .map(|c| c.id.clone())
                        .unwrap_or_else(|| win_name.clone());
                    if let Some(child) = controls.get_mut(&child_lower) {
                        child.parent = parent_canon;
                    }
                    if let Some(parent) = controls.get_mut(&parent_lower) {
                        if !parent.children.contains(&child_lower) {
                            parent.children.push(child_lower);
                        }
                    }
                }
            }
        }

        // Parse `.dmf` macro sets (`skin["macros"]`) and identify the primary `MAIN` window's active set.
        let mut macro_sets: BTreeMap<String, ClientSkinMacroSet> = BTreeMap::new();
        if let Some(macros_map) = skin.get("macros").and_then(Value::as_object) {
            for (set_name, set_val) in macros_map {
                let mut elems = Vec::new();
                if let Some(arr) = set_val.get("elems").and_then(Value::as_array) {
                    for elem in arr {
                        let Some(obj) = elem.as_object() else {
                            continue;
                        };
                        let name = obj
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let id = obj
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(name.as_str())
                            .to_string();
                        if id.is_empty() && name.is_empty() {
                            continue;
                        }
                        let command = obj
                            .get("command")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let is_disabled = obj
                            .get("is-disabled")
                            .and_then(Value::as_str)
                            .is_some_and(|v| normalize_flag(v) == "true");
                        let mut extra = BTreeMap::new();
                        for (k, v) in obj {
                            let kl = k.to_ascii_lowercase();
                            if matches!(kl.as_str(), "id" | "name" | "command" | "is-disabled") {
                                continue;
                            }
                            if let Some(s) = v.as_str() {
                                extra.insert(kl, s.to_string());
                            }
                        }
                        elems.push(ClientSkinMacro {
                            id,
                            name,
                            command,
                            is_disabled,
                            extra,
                        });
                    }
                }
                macro_sets.insert(
                    set_name.to_ascii_lowercase(),
                    ClientSkinMacroSet {
                        id: set_name.clone(),
                        elems,
                    },
                );
            }
        }

        // Resolve primary root MAIN window (matching `client/src/skin.ts::loadSkinMacros`).
        let main_candidates: Vec<(&String, &ClientSkinControl)> = windows
            .iter()
            .filter_map(|w| controls.get(w).map(|c| (w, c)))
            .filter(|(_, c)| c.control_type == "MAIN" && !c.is_pane)
            .collect();
        let chosen_root = main_candidates
            .iter()
            .find(|(_, c)| c.props.get("is-default").is_some_and(|v| v == "true"))
            .or_else(|| {
                main_candidates
                    .iter()
                    .find(|(w, _)| w.as_str() == "mainwindow")
            })
            .or_else(|| {
                main_candidates
                    .iter()
                    .find(|(_, c)| c.props.contains_key("macro"))
            })
            .or_else(|| main_candidates.first())
            .copied();

        self.main_window = chosen_root
            .map(|(w, _)| w.clone())
            .unwrap_or_else(|| "mainwindow".to_string());
        self.main_control_id = chosen_root
            .map(|(_, c)| c.id.to_ascii_lowercase())
            .unwrap_or_else(|| self.main_window.clone());
        self.active_macro_set = chosen_root
            .and_then(|(_, c)| c.props.get("macro").cloned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "default".to_string());
        self.template_active_macro_set = self.active_macro_set.clone();
        self.template_macro_sets = macro_sets.clone();
        self.macro_sets = macro_sets;

        self.template_controls = controls.clone();
        self.template_windows = windows.clone();
        self.controls = controls;
        self.windows = windows;
    }

    fn is_macro_main_control(&self, control: &str) -> bool {
        let id = control.trim().to_ascii_lowercase();
        id == self.main_window
            || id == self.main_control_id
            || id == format!("{}.{}", self.main_window, self.main_control_id)
    }

    /// Active key bindings (`UPPERCASE_MACRO_NAME -> command`) from `active_macro_set`.
    /// Matches `client/src/skin.ts::activeSkinMacros`.
    pub fn active_macros(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let Some(set) = self
            .macro_sets
            .get(&self.active_macro_set.to_ascii_lowercase())
        else {
            return out;
        };
        for elem in &set.elems {
            if elem.name.is_empty() || elem.is_disabled {
                continue;
            }
            out.insert(elem.name.to_ascii_uppercase(), elem.command.clone());
        }
        out
    }

    /// True if the active macro set binds `Any` or `Any+UP` (TGstation/SPLURT hotkey mode).
    pub fn has_any_macro(&self) -> bool {
        let Some(set) = self
            .macro_sets
            .get(&self.active_macro_set.to_ascii_lowercase())
        else {
            return false;
        };
        set.elems.iter().any(|e| {
            !e.is_disabled
                && (e.name.eq_ignore_ascii_case("ANY") || e.name.eq_ignore_ascii_case("ANY+UP"))
        })
    }

    /// Look up the most specific active macro for a BYOND key name:
    /// `"Alt+Ctrl+Shift+<Key>"` -> `"<Key>"` -> `"Any"` (with `"+UP"` suffix on release).
    /// Direct port of `client/src/input.ts::macroCommand`.
    pub fn lookup_macro(
        &self,
        byond_key: &str,
        alt: bool,
        ctrl: bool,
        shift: bool,
        up: bool,
        allow_any: bool,
    ) -> Option<String> {
        let macros = self.active_macros();
        if macros.is_empty() {
            return None;
        }
        let mut mods = String::new();
        if alt && !byond_key.eq_ignore_ascii_case("Alt") {
            mods.push_str("Alt+");
        }
        if ctrl && !byond_key.eq_ignore_ascii_case("Ctrl") {
            mods.push_str("Ctrl+");
        }
        if shift && !byond_key.eq_ignore_ascii_case("Shift") {
            mods.push_str("Shift+");
        }
        let suffix = if up { "+UP" } else { "" };
        let mut candidates = Vec::with_capacity(3);
        if !mods.is_empty() {
            candidates.push(format!("{mods}{byond_key}{suffix}").to_ascii_uppercase());
        }
        candidates.push(format!("{byond_key}{suffix}").to_ascii_uppercase());
        if allow_any {
            candidates.push(format!("ANY{suffix}"));
        }
        for name in candidates {
            if let Some(cmd) = macros.get(&name) {
                return Some(cmd.clone());
            }
        }
        None
    }

    fn find_macro_entry(
        &self,
        control: &str,
        parent: Option<&str>,
    ) -> Option<(String, String, Option<usize>)> {
        let trimmed = control.trim();
        let (set_opt, id) = match trimmed.split_once('.') {
            Some((s, i)) => (Some(s.trim()), i.trim()),
            None => (parent.map(str::trim), trimmed),
        };
        if id.is_empty() {
            return None;
        }
        if let Some(set_name) = set_opt {
            let key = set_name.to_ascii_lowercase();
            let idx = self
                .macro_sets
                .get(&key)
                .and_then(|s| s.elems.iter().position(|e| e.id.eq_ignore_ascii_case(id)));
            return Some((key, id.to_string(), idx));
        }
        let mut found: Vec<(String, usize)> = Vec::new();
        for (key, set) in &self.macro_sets {
            if let Some(idx) = set.elems.iter().position(|e| e.id.eq_ignore_ascii_case(id)) {
                found.push((key.clone(), idx));
            }
        }
        if found.len() == 1 {
            let (k, idx) = found.remove(0);
            Some((k, id.to_string(), Some(idx)))
        } else {
            None
        }
    }

    /// Try to apply a `winset` batch as a macro mutation (direct port of `client/src/skin.ts::editSkinMacros`).
    /// Returns `true` if handled exclusively as a macro operation (skipping widget creation).
    fn try_edit_macros(
        &mut self,
        target: &str,
        props: &[(String, String)],
        touched: &mut Vec<String>,
    ) -> bool {
        if let Some((_, macro_set)) = props.iter().rev().find(|(k, _)| k == "macro") {
            if self.is_macro_main_control(target) {
                self.active_macro_set = macro_set.trim().to_string();
                touched.push(format!("{}.macro", self.main_window));
                if props.len() == 1 {
                    return true;
                }
            }
        }

        if let Some((_, ty)) = props.iter().rev().find(|(k, _)| k == "type") {
            if !ty.eq_ignore_ascii_case("MACRO") {
                return false;
            }
        }

        let parent_prop = props
            .iter()
            .rev()
            .find(|(k, _)| k == "parent")
            .map(|(_, v)| v.as_str());
        let detached = parent_prop.is_some_and(is_detached_parent);
        let target_lower = target.trim().to_ascii_lowercase();

        if detached && self.macro_sets.contains_key(&target_lower) {
            if let Some(set) = self.macro_sets.get_mut(&target_lower) {
                set.elems.clear();
            }
            touched.push(target_lower);
            return true;
        }

        let non_detached_parent = parent_prop.filter(|v| !is_detached_parent(v));
        let Some((entry_key, entry_id, entry_idx)) =
            self.find_macro_entry(target, non_detached_parent)
        else {
            return false;
        };

        let explicit_macro_type = props
            .iter()
            .rev()
            .find(|(k, _)| k == "type")
            .is_some_and(|(_, v)| v.eq_ignore_ascii_case("MACRO"));
        let source_is_macro_set = self.macro_sets.contains_key(&entry_key);
        let dest_name: Option<String> = non_detached_parent
            .map(|s| s.trim().to_string())
            .or_else(|| self.macro_sets.get(&entry_key).map(|s| s.id.clone()));
        let dest_lower = dest_name.as_deref().map(str::to_ascii_lowercase);
        let has_macro_fields = props
            .iter()
            .any(|(k, _)| matches!(k.as_str(), "name" | "command" | "is-disabled"));
        let targets_active_or_default_macro = dest_lower.as_deref().is_some_and(|d| {
            (d == self.active_macro_set.to_ascii_lowercase() || d == "default")
                && !self.controls.contains_key(d)
        });

        let is_macro_op = explicit_macro_type
            || entry_idx.is_some()
            || source_is_macro_set
            || (dest_lower
                .as_deref()
                .is_some_and(|d| self.macro_sets.contains_key(d)))
            || (targets_active_or_default_macro && (has_macro_fields || detached));
        if !is_macro_op {
            return false;
        }

        let old = entry_idx.and_then(|idx| {
            self.macro_sets
                .get(&entry_key)
                .and_then(|s| s.elems.get(idx).cloned())
        });
        let has_name = props
            .iter()
            .any(|(k, v)| k == "name" && !v.trim().is_empty());
        if old.is_none() && (detached || dest_name.is_none() || !has_name) {
            return source_is_macro_set && detached;
        }

        let apply_attrs = |elem: &mut ClientSkinMacro| {
            for (k, v) in props {
                match k.as_str() {
                    "parent" | "type" | "id" => {}
                    "name" => elem.name = v.clone(),
                    "command" => elem.command = v.clone(),
                    "is-disabled" => elem.is_disabled = normalize_flag(v) == "true",
                    other => {
                        elem.extra.insert(other.to_string(), v.clone());
                    }
                }
            }
        };

        // In-place update inside same macro set.
        if let (Some(idx), false, Some(dl)) = (entry_idx, detached, dest_lower.as_deref()) {
            if dl == entry_key {
                if let Some(set) = self.macro_sets.get_mut(&entry_key) {
                    if let Some(elem) = set.elems.get_mut(idx) {
                        apply_attrs(elem);
                        touched.push(format!("{entry_key}.{}", elem.id.to_ascii_lowercase()));
                        return true;
                    }
                }
            }
        }

        // Remove from source macro set if moving or detaching.
        if let Some(idx) = entry_idx {
            if let Some(set) = self.macro_sets.get_mut(&entry_key) {
                if idx < set.elems.len() {
                    set.elems.remove(idx);
                }
            }
            if detached {
                touched.push(format!("{entry_key}.{}", entry_id.to_ascii_lowercase()));
                return true;
            }
        }

        if let (false, Some(dest)) = (detached, dest_name) {
            let dk = dest.to_ascii_lowercase();
            let mut elem = old.unwrap_or_else(|| ClientSkinMacro {
                id: entry_id.clone(),
                name: String::new(),
                command: String::new(),
                is_disabled: false,
                extra: BTreeMap::new(),
            });
            apply_attrs(&mut elem);
            let set = self
                .macro_sets
                .entry(dk.clone())
                .or_insert_with(|| ClientSkinMacroSet {
                    id: dest.to_string(),
                    elems: Vec::new(),
                });
            let id_lower = elem.id.to_ascii_lowercase();
            set.elems.push(elem);
            touched.push(format!("{dk}.{id_lower}"));
            return true;
        }

        false
    }

    /// Resolve `"win"`, `"win.ctrl"`, unique bare `"ctrl"`, or `":TYPE"` control selector.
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

    /// Resolve the primary game `MAP` control key in priority order:
    /// 1. `type == "MAP"` with `is-default == "true"` (exact BYOND `:map` semantics; ignores
    ///    secondary maps such as `preferences_window.character_preview_map` or cloned popups).
    /// 2. `"map_screen.map"` (TG/NovaSector) or `"mapwindow.map"` (classic TG/SPLURT) if present.
    /// 3. First `type == "MAP"` control whose leaf ID is `"map"`.
    /// 4. First `type == "MAP"` control.
    /// 5. Exact `"map"` or unique `"*.map"` control.
    pub fn resolve_main_map_key(&self) -> Option<String> {
        if let Some((k, _)) = self.controls.iter().find(|(_, c)| {
            c.control_type == "MAP"
                && c.props
                    .get("is-default")
                    .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
        }) {
            return Some(k.clone());
        }
        for well_known in ["map_screen.map", "mapwindow.map"] {
            if self.controls.contains_key(well_known) {
                return Some(well_known.to_string());
            }
        }
        if let Some((k, _)) = self.controls.iter().find(|(k, c)| {
            c.control_type == "MAP" && (k.as_str() == "map" || k.ends_with(".map"))
        }) {
            return Some(k.clone());
        }
        if let Some((k, _)) = self
            .controls
            .iter()
            .find(|(_, c)| c.control_type == "MAP")
        {
            return Some(k.clone());
        }
        self.resolve_key("map")
    }

    /// Returns `true` when `control` addresses the primary game MAP control (matching `"map"`,
    /// `":map"`, `"mapwindow.map"`, `"map_screen.map"`, or the resolved default MAP control/leaf).
    pub fn is_main_map_selector(&self, control: &str) -> bool {
        let id = control.trim().to_ascii_lowercase();
        if id.is_empty() {
            return false;
        }
        if matches!(id.as_str(), "map" | ":map" | "mapwindow.map" | "map_screen.map") {
            return true;
        }
        if let Some(main_key) = self.resolve_main_map_key() {
            if id == main_key {
                return true;
            }
            let main_leaf = main_key.rsplit('.').next().unwrap_or(main_key.as_str());
            if id == main_leaf || id.ends_with(&format!(".{main_leaf}")) {
                return true;
            }
        }
        false
    }

    /// Returns whether the primary MAP control has BYOND `right-click = true` enabled
    /// (sending plain right-click directly to the server and requiring `Shift + Right-click`
    /// for the context menu, as used by TG/NovaSector/SPLURT combat & secondary interactions).
    pub fn map_right_click_enabled(&self) -> bool {
        if let Some(override_val) = self.main_map_right_click_override {
            return override_val;
        }
        let check_key = |key: &str| -> Option<bool> {
            let ctrl = self.controls.get(key)?;
            let raw = ctrl.props.get("right-click")?.trim();
            if raw.is_empty() {
                return None;
            }
            Some(raw.eq_ignore_ascii_case("true") || raw == "1")
        };
        if let Some(main_key) = self.resolve_main_map_key() {
            if let Some(v) = check_key(&main_key) {
                return v;
            }
        }
        for fallback in ["map_screen.map", "mapwindow.map", "map"] {
            if let Some(v) = check_key(fallback) {
                return v;
            }
        }
        false
    }

    /// Return the uppercase control type if `query` exists, else `""` (matching BYOND `winexists`).
    pub fn winexists(&self, query: &str) -> String {
        self.resolve_key(query)
            .and_then(|k| self.controls.get(&k))
            .map(|c| c.control_type.clone())
            .unwrap_or_default()
    }

    pub fn get(&self, query: &str) -> Option<&ClientSkinControl> {
        let key = self.resolve_key(query)?;
        self.controls.get(&key)
    }

    pub fn get_mut(&mut self, query: &str) -> Option<&mut ClientSkinControl> {
        let key = self.resolve_key(query)?;
        self.controls.get_mut(&key)
    }

    /// Deep-clone `src` window/pane and ALL descendant controls under new root ID `dst`.
    /// Remaps all descendant IDs (`<src>.<child> -> <dst>.<child>`), parent links, and
    /// children arrays. Cloned windows start hidden (`is-visible = false`).
    pub fn winclone(&mut self, src: &str, dst: &str) -> Vec<(String, String)> {
        let src = src.trim();
        let dst = dst.trim();
        if dst.is_empty() {
            return Vec::new();
        }
        let src_lower = src.to_ascii_lowercase();
        let dst_lower = dst.to_ascii_lowercase();

        let source_map = if self.template_controls.contains_key(&src_lower) {
            &self.template_controls
        } else if self.controls.contains_key(&src_lower) {
            &self.controls
        } else {
            // Scratch `"window"` or `"pane"` template per BYOND reference.
            self.remove_subtree(&dst_lower);
            let is_pane = src_lower == "pane";
            let mut root = ClientSkinControl::new(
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
        };

        let subtree_keys = collect_subtree_keys(source_map, &src_lower);
        let src_prefix = format!("{src_lower}.");

        let remap_id = |orig: &str| -> String {
            let ol = orig.to_ascii_lowercase();
            if ol == src_lower {
                dst.to_string()
            } else if ol.starts_with(&src_prefix) {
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

        let mut cloned_nodes = Vec::with_capacity(subtree_keys.len());
        for key in &subtree_keys {
            let Some(orig) = source_map.get(key) else {
                continue;
            };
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
                ClientSkinControl {
                    id: new_id,
                    control_type: orig.control_type.clone(),
                    parent: new_parent,
                    children: new_children,
                    props,
                    is_window: is_root,
                    is_pane: is_root && orig.is_pane,
                    dynamic: true,
                    input_buffer: orig.input_buffer.clone(),
                    grid_cells: orig.grid_cells.clone(),
                    output_lines: VecDeque::new(),
                    active_tab: orig.active_tab,
                },
            ));
        }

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

    /// Show or hide a window/control (`winshow(win, show)`).
    pub fn winshow(&mut self, win: &str, show: bool) -> bool {
        let Some(key) = self.resolve_key(win) else {
            return false;
        };
        if let Some(ctrl) = self.controls.get_mut(&key) {
            ctrl.props.insert(
                "is-visible".into(),
                if show { "true" } else { "false" }.to_string(),
            );
            return true;
        }
        false
    }

    /// A station button can target a browse window before its qualified DMF control exists.
    pub(super) fn sync_browse_visibility(&mut self, id: &str, value: &str) {
        let leaf = id.rsplit('.').next().unwrap_or(id);
        let target = if self.get(id).is_some() { id } else { leaf };
        if self.get(target).is_none() {
            self.winset(target, "type=BROWSER");
        }
        self.winset(target, &format!("is-visible={value}"));
    }

    /// Apply a BYOND `winset(control, params)` mutation (updating `text`, `is-visible`,
    /// `is-disabled`, `pos`, `size`, `cells`, `current-cell`, `parent`, `tabs`, `current-tab`,
    /// `command`, `reset=true`, dynamic creation, and `parent=none` removal).
    /// Returns lowercased IDs of modified/added/removed controls.
    pub fn winset(&mut self, control: &str, params: &str) -> Vec<String> {
        let pairs = parse_winset_params(params);
        let base_control = control.trim();
        let mut touched = Vec::new();
        let mut batches: Vec<(String, Vec<(String, String)>)> = Vec::new();

        for (key, value) in pairs {
            if base_control.is_empty() {
                match key.as_str() {
                    "reset" => {
                        if normalize_flag(&value) == "true" {
                            self.controls = self.template_controls.clone();
                            self.windows = self.template_windows.clone();
                            self.macro_sets = self.template_macro_sets.clone();
                            self.active_macro_set = self.template_active_macro_set.clone();
                            self.main_map_right_click_override = None;
                            batches.clear();
                            touched.push("reset".into());
                        }
                        continue;
                    }
                    "dpi" | "hwmode" | "sound" | "browser-options" => {
                        self.client_props.insert(key, value);
                        continue;
                    }
                    "command" => continue,
                    _ => {}
                }
                if let Some((target, prop)) = key.rsplit_once('.') {
                    if !target.is_empty() && !prop.is_empty() {
                        if let Some((_, list)) = batches
                            .last_mut()
                            .filter(|(t, _)| t.eq_ignore_ascii_case(target))
                        {
                            list.push((prop.to_string(), value));
                        } else {
                            batches.push((target.to_string(), vec![(prop.to_string(), value)]));
                        }
                    }
                }
            } else if let Some((_, list)) = batches
                .last_mut()
                .filter(|(t, _)| t.eq_ignore_ascii_case(base_control))
            {
                list.push((key, value));
            } else {
                batches.push((base_control.to_string(), vec![(key, value)]));
            }
        }

        for (target, props) in batches {
            self.apply_control_batch(&target, &props, &mut touched);
        }
        touched
    }

    fn apply_control_batch(
        &mut self,
        target: &str,
        props: &[(String, String)],
        touched: &mut Vec<String>,
    ) {
        if self.try_edit_macros(target, props, touched) {
            return;
        }

        let target_lower = target.to_ascii_lowercase();
        let detached_parent = props
            .iter()
            .rev()
            .find(|(k, _)| k == "parent")
            .is_some_and(|(_, v)| is_detached_parent(v));

        if detached_parent {
            let resolved = self.resolve_key(target).unwrap_or(target_lower);
            let removed = self.remove_subtree(&resolved);
            touched.extend(removed);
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

        let is_main_map = self.is_main_map_selector(target);
        if is_main_map {
            if let Some((_, val)) = props.iter().rev().find(|(k, _)| k == "right-click") {
                self.main_map_right_click_override = Some(normalize_flag(val) == "true");
            }
        }

        let key = if let Some(existing) = self.resolve_key(target) {
            existing
        } else if is_main_map {
            if let Some(main_key) = self.resolve_main_map_key() {
                main_key
            } else {
                if props.iter().any(|(k, _)| k == "right-click") {
                    touched.push(target_lower);
                }
                return;
            }
        } else if explicit_type.is_some() || explicit_parent.is_some() {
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
            let is_window =
                parent_canon.is_empty() && matches!(control_type.as_str(), "MAIN" | "PANE");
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
            let ctrl = ClientSkinControl::new(
                canonical_id,
                control_type,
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
            full_lower
        } else {
            return;
        };

        // Reparent existing control when `parent` changed.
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
            let prev = ctrl.props.get(k).map(String::as_str);
            let norm = normalize_prop(k, prev, v, is_list);
            if k == "is-pane" {
                ctrl.is_pane = norm == "true";
            }
            if k == "text" {
                ctrl.input_buffer = norm.clone();
            }
            ctrl.props.insert(k.clone(), norm.clone());
            if k == "current-tab" {
                let tabs = ctrl.parsed_tabs();
                if let Some(idx) = tabs.iter().position(|t| t.eq_ignore_ascii_case(&norm)) {
                    ctrl.active_tab = idx;
                }
            }
        }
        touched.push(key);
    }

    /// Route an `output(text, control)` message into a matching `OUTPUT` or `GRID` control.
    /// Returns `true` if a matching skin control handled the output.
    pub fn push_output(&mut self, control: &str, text: &str) -> bool {
        let Some(key) = self.resolve_key(control) else {
            return false;
        };
        let Some(ctrl) = self.controls.get_mut(&key) else {
            return false;
        };
        match ctrl.control_type.as_str() {
            "OUTPUT" => {
                if ctrl.output_lines.len() >= MAX_OUTPUT_LINES {
                    ctrl.output_lines.pop_front();
                }
                ctrl.output_lines.push_back(text.to_string());
                true
            }
            "GRID" => {
                let cell = ctrl.parsed_current_cell();
                ctrl.grid_cells.insert(cell, text.to_string());
                true
            }
            _ => false,
        }
    }

    /// Query a single property on one control (or global `""` property).
    pub fn winget_single(&self, control: &str, prop: &str) -> Option<String> {
        let ctrl_trimmed = control.trim();
        let prop_lower = prop.trim().to_ascii_lowercase();

        if ctrl_trimmed.is_empty() {
            return Some(match prop_lower.as_str() {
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
                "macros" => self
                    .macro_sets
                    .values()
                    .map(|s| s.id.as_str())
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
                other => self.client_props.get(other).cloned()?,
            });
        }

        // Canonical `right-click` query for the primary game MAP control (matching `client/src/main.ts`).
        if prop_lower == "right-click" && self.is_main_map_selector(ctrl_trimmed) {
            return Some(if self.map_right_click_enabled() {
                "true"
            } else {
                "false"
            }
            .to_string());
        }

        // Macro queries (`mainwindow.macro`, `default.*`, `default.children`, `default.<id>.<prop>`).
        if let Some(macro_val) = self.winget_macro_property(ctrl_trimmed, &prop_lower) {
            return Some(macro_val);
        }

        let key = self.resolve_key(ctrl_trimmed)?;
        let ctrl = self.controls.get(&key)?;
        Some(match prop_lower.as_str() {
            "id" => ctrl.id.clone(),
            "type" => ctrl.control_type.clone(),
            "parent" => ctrl.parent.clone(),
            "children" => ctrl
                .children
                .iter()
                .filter_map(|c| self.controls.get(c).map(|cc| cc.id.as_str()))
                .collect::<Vec<_>>()
                .join(";"),
            "is-visible" => if ctrl.is_visible() { "true" } else { "false" }.into(),
            "is-disabled" => if ctrl.is_disabled() { "true" } else { "false" }.into(),
            "is-checked" => if ctrl.is_checked() { "true" } else { "false" }.into(),
            "is-pane" => if ctrl.is_pane { "true" } else { "false" }.into(),
            "text" => {
                if ctrl.control_type == "INPUT" {
                    ctrl.input_buffer.clone()
                } else {
                    ctrl.props.get("text").cloned().unwrap_or_default()
                }
            }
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
            "pos" => ctrl
                .props
                .get("pos")
                .cloned()
                .unwrap_or_else(|| "0,0".into()),
            "size" => ctrl
                .props
                .get("size")
                .cloned()
                .unwrap_or_else(|| "0x0".into()),
            other => ctrl.props.get(other).cloned().unwrap_or_default(),
        })
    }

    /// Answer a full BYOND `winget(controls, params)` query (`;` or `,` delimited controls & props).
    pub fn winget(&self, controls_expr: &str, params_expr: &str) -> String {
        let props: Vec<String> = params_expr
            .split([';', ','])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if props.is_empty() {
            return String::new();
        }
        let controls: Vec<String> = if controls_expr.trim().is_empty() {
            vec![String::new()]
        } else {
            controls_expr
                .split(';')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };

        if controls.len() == 1 && props.len() == 1 {
            return self
                .winget_single(&controls[0], &props[0])
                .unwrap_or_default();
        }

        let mut parts = Vec::new();
        for ctrl in &controls {
            for prop in &props {
                let val = self.winget_single(ctrl, prop).unwrap_or_default();
                let key = if controls.len() == 1 && ctrl.is_empty() {
                    prop.clone()
                } else if controls.len() == 1 {
                    prop.clone()
                } else {
                    format!("{ctrl}.{prop}")
                };
                parts.push(format!("{key}={}", encode_winget_val(&val)));
            }
        }
        parts.join(";")
    }

    /// Answer macro-specific `winget` queries (`client/src/skin.ts::skinMacroProperty`).
    fn winget_macro_property(&self, control: &str, prop: &str) -> Option<String> {
        let key = control.trim().to_ascii_lowercase();
        if prop == "macro" && self.is_macro_main_control(control) {
            return Some(self.active_macro_set.clone());
        }
        if let Some(set_key) = key.strip_suffix(".*") {
            let set = self.macro_sets.get(set_key)?;
            // Returned as `params2list()`-compatible query string (matching TG's `erase_all_macros`).
            let parts: Vec<String> = set
                .elems
                .iter()
                .filter(|e| !e.id.is_empty())
                .map(|e| {
                    let k = format!("{}.{}.{prop}", set.id, e.id);
                    let v = e.prop(prop);
                    format!("{}={}", form_encode(&k), form_encode(&v))
                })
                .collect();
            return Some(parts.join("&"));
        }
        if let Some(set) = self.macro_sets.get(&key) {
            if prop == "children" {
                return Some(
                    set.elems
                        .iter()
                        .map(|e| e.id.as_str())
                        .filter(|id| !id.is_empty())
                        .collect::<Vec<_>>()
                        .join(";"),
                );
            }
        }
        let (set_key, _id, idx) = self.find_macro_entry(control, None)?;
        let elem = self.macro_sets.get(&set_key)?.elems.get(idx?)?;
        Some(elem.prop(prop))
    }

    /// Return lowercased IDs of visible top-level floating/docked skin windows that
    /// should be rendered natively (excluding primary `mainwindow`/`mapwindow` host shells
    /// and internal layout panes mounted inside their `CHILD` splitters).
    pub fn visible_renderable_windows(&self) -> Vec<String> {
        let host_embedded = self.host_embedded_windows();
        self.windows
            .iter()
            .filter(|w| !host_embedded.contains(w.as_str()))
            .filter(|w| {
                self.controls
                    .get(*w)
                    .is_some_and(|root| root.is_visible() && !self.window_has_only_host_controls(w))
            })
            .cloned()
            .collect()
    }

    /// Project the live controls mounted in the host shell into the command strip.
    pub fn top_action_buttons(&self) -> Vec<SkinActionButton> {
        let embedded = self.host_embedded_windows();
        let mut panes: Vec<_> = self
            .windows
            .iter()
            .filter(|w| embedded.contains(*w))
            .collect();
        panes.sort_by_key(|w| {
            !matches!(
                w.as_str(),
                "infobuttons" | "toolbar" | "topbuttons" | "buttons"
            )
        });
        let mut visited = HashSet::new();
        let mut unique = HashSet::new();
        let mut buttons = Vec::new();
        for pane in panes {
            let mut pending = vec![pane];
            while let Some(key) = pending.pop() {
                if !visited.insert(key) {
                    continue;
                }
                let Some(c) = self.controls.get(key) else {
                    continue;
                };
                if !c.is_visible()
                    || c.is_disabled()
                    || key.rsplit('.').next() == Some("inputbuttons")
                {
                    continue;
                }
                pending.extend(c.children.iter().rev());
                if c.control_type != "BUTTON" {
                    continue;
                }
                let (Some(label), Some(cmd)) = (c.props.get("text"), c.props.get("command")) else {
                    continue;
                };
                let (label, cmd) = (label.trim(), cmd.trim());
                if label.is_empty() || cmd.is_empty() {
                    continue;
                }
                let command_key = cmd.to_lowercase();
                if c.props
                    .get("button-type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("pushbox"))
                    && command_key.contains("input.command")
                {
                    continue;
                }
                if unique.insert((label.to_lowercase(), command_key)) {
                    buttons.push(SkinActionButton {
                        id: c.id.clone(),
                        label: label.to_string(),
                        command: cmd.to_string(),
                        is_checked: c.is_checked(),
                        tooltip: c.props.get("tooltip").cloned(),
                    });
                }
            }
        }
        buttons
    }

    /// Collect host shell windows (`mainwindow`, `mapwindow`, `default`, `self.main_window`)
    /// plus every pane transitively mounted inside their `CHILD` splitters (so TG/SPLURT's
    /// internal split layout panes like `info_and_buttons`, `infowindow`, `statwindow`,
    /// `outputwindow`, `inputwindow`, `map_screen`, `lobby_screen` do not pop up as extra panels).
    fn host_embedded_windows(&self) -> HashSet<String> {
        let mut embedded: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        for seed in [
            "mainwindow",
            "mapwindow",
            "default",
            self.main_window.as_str(),
        ] {
            let s = seed.to_ascii_lowercase();
            if embedded.insert(s.clone()) {
                queue.push_back(s);
            }
        }
        while let Some(win_key) = queue.pop_front() {
            let Some(root) = self.controls.get(&win_key) else {
                continue;
            };
            for child_key in &root.children {
                let Some(child) = self.controls.get(child_key) else {
                    continue;
                };
                if child.control_type == "CHILD" {
                    for side in ["left", "right"] {
                        if let Some(target) = child.props.get(side) {
                            let t = target.trim().to_ascii_lowercase();
                            if !t.is_empty() && embedded.insert(t.clone()) {
                                queue.push_back(t);
                            }
                        }
                    }
                }
            }
        }
        embedded
    }

    fn window_has_only_host_controls(&self, win_lower: &str) -> bool {
        let Some(root) = self.controls.get(win_lower) else {
            return true;
        };
        if root.children.is_empty() {
            return !root.dynamic;
        }
        let has_interactive = root.children.iter().any(|c| {
            self.controls.get(c).is_some_and(|ctrl| {
                matches!(
                    ctrl.control_type.as_str(),
                    "BUTTON" | "INPUT" | "LABEL" | "GRID" | "TAB" | "OUTPUT"
                )
            })
        });
        let has_host_only = root.children.iter().any(|c| {
            self.controls.get(c).is_some_and(|ctrl| {
                matches!(ctrl.control_type.as_str(), "MAP" | "BROWSER" | "CHILD")
            })
        });
        has_host_only && !has_interactive
    }

    /// Render all visible floating & docked `.dmf` skin windows natively in `egui`
    /// with DMRun launcher styling.
    pub fn render_egui(&mut self, ctx: &egui::Context) -> Vec<SkinControlAction> {
        let colors = crate::ui::theme::ThemeColors::launcher(ctx.style().visuals.dark_mode);
        let mut actions = Vec::new();
        let visible_wins = self.visible_renderable_windows();

        for win_key in visible_wins {
            let Some(root_snapshot) = self.controls.get(&win_key).cloned() else {
                continue;
            };
            let title = root_snapshot
                .props
                .get("title")
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| root_snapshot.id.clone());
            let (w, h) = root_snapshot.parsed_size().unwrap_or((360.0, 260.0));
            let pos = root_snapshot.parsed_pos();
            let can_close = root_snapshot
                .props
                .get("can-close")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true);
            let can_resize = root_snapshot
                .props
                .get("can-resize")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true);
            let titlebar = root_snapshot
                .props
                .get("titlebar")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true);

            if root_snapshot.is_pane {
                // Docked `.dmf` pane rendered as an launcher side card panel.
                egui::SidePanel::left(egui::Id::new(("dmf_pane", &win_key)))
                    .default_width(w.clamp(200.0, 460.0))
                    .resizable(can_resize)
                    .frame(
                        egui::Frame::NONE
                            .fill(colors.bg_elevated)
                            .stroke(colors.border_accent_stroke(70))
                            .inner_margin(egui::Margin::same(10)),
                    )
                    .show(ctx, |ui| {
                        super::theme::apply_launcher_visuals(ui);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&title)
                                    .strong()
                                    .size(13.0)
                                    .color(colors.accent_lavender),
                            );
                            if can_close {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if super::workspace::icon_chip(
                                            ui,
                                            super::VectorIcon::Close,
                                            "",
                                            false,
                                        )
                                        .on_hover_text("Close")
                                        .clicked()
                                        {
                                            self.close_skin_window(&win_key, &mut actions);
                                        }
                                    },
                                );
                            }
                        });
                        ui.separator();
                        let children = root_snapshot.children.clone();
                        self.render_children(ui, &children, &mut actions);
                    });
            } else {
                // Floating `.dmf` window with launcher glass framing.
                let mut open = true;
                let mut win = egui::Window::new(&title)
                    .id(egui::Id::new(("dmf_win", &win_key)))
                    .default_size(Vec2::new(w.clamp(180.0, 1024.0), h.clamp(110.0, 768.0)))
                    .resizable(can_resize)
                    .title_bar(titlebar)
                    .frame(
                        egui::Frame::window(&ctx.style())
                            .fill(colors.bg_elevated)
                            .stroke(colors.border_accent_stroke(85))
                            .corner_radius(CornerRadius::same(10)),
                    );
                if let Some((px, py)) = pos {
                    win = win.default_pos(Pos2::new(px.max(8.0), py.max(40.0)));
                }
                if can_close {
                    win = win.open(&mut open);
                }
                win.show(ctx, |ui| {
                    super::theme::apply_launcher_visuals(ui);
                    let children = root_snapshot.children.clone();
                    self.render_children(ui, &children, &mut actions);
                });
                if can_close && !open {
                    self.close_skin_window(&win_key, &mut actions);
                }
            }
        }

        actions
    }

    fn close_skin_window(&mut self, win_key: &str, actions: &mut Vec<SkinControlAction>) {
        let on_close = self
            .controls
            .get(win_key)
            .and_then(|c| c.props.get("on-close").cloned())
            .filter(|s| !s.is_empty());
        let canon_id = self
            .controls
            .get(win_key)
            .map(|c| c.id.clone())
            .unwrap_or_else(|| win_key.to_string());
        if let Some(root) = self.controls.get_mut(win_key) {
            root.props.insert("is-visible".into(), "false".into());
        }
        if let Some(cmd) = on_close {
            emit_command_or_verb(&cmd, "", actions);
        }
        actions.push(SkinControlAction::CloseWindow(canon_id));
    }

    fn render_children(
        &mut self,
        ui: &mut egui::Ui,
        child_keys: &[String],
        actions: &mut Vec<SkinControlAction>,
    ) {
        let colors = crate::ui::theme::ThemeColors::launcher(ui.visuals().dark_mode);
        for child_key in child_keys {
            let Some(ctrl_snap) = self.controls.get(child_key).cloned() else {
                continue;
            };
            if !ctrl_snap.is_visible() {
                continue;
            }
            let disabled = ctrl_snap.is_disabled();

            ui.add_enabled_ui(!disabled, |ui| match ctrl_snap.control_type.as_str() {
                "BUTTON" => {
                    let label = ctrl_snap
                        .props
                        .get("text")
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .unwrap_or_else(|| ctrl_snap.id.clone());
                    let checked = ctrl_snap.is_checked();
                    let btn =
                        egui::Button::new(egui::RichText::new(&label).size(12.5).strong().color(
                            if checked {
                                colors.bg_canvas
                            } else {
                                colors.text_primary
                            },
                        ))
                        .fill(if checked {
                            colors.accent_lavender
                        } else {
                            colors.bg_card
                        })
                        .stroke(colors.border_accent_stroke(if checked { 160 } else { 55 }))
                        .corner_radius(CornerRadius::same(7));
                    if ui.add(btn).clicked() {
                        if let Some(cmd) = ctrl_snap.props.get("command").filter(|s| !s.is_empty())
                        {
                            emit_command_or_verb(cmd, "", actions);
                        }
                    }
                }
                "INPUT" => {
                    let is_password = ctrl_snap
                        .props
                        .get("is-password")
                        .is_some_and(|v| v == "true" || v == "1");
                    let is_multiline = ctrl_snap
                        .props
                        .get("is-multiline")
                        .is_some_and(|v| v == "true" || v == "1");
                    let cmd = ctrl_snap.props.get("command").cloned().unwrap_or_default();

                    if let Some(ctrl) = self.controls.get_mut(child_key) {
                        let edit_resp = if is_multiline {
                            ui.add(
                                egui::TextEdit::multiline(&mut ctrl.input_buffer)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(3),
                            )
                        } else {
                            ui.add(
                                egui::TextEdit::singleline(&mut ctrl.input_buffer)
                                    .password(is_password)
                                    .desired_width(f32::INFINITY),
                            )
                        };
                        if edit_resp.changed() {
                            let v = ctrl.input_buffer.clone();
                            ctrl.props.insert("text".into(), v);
                        }
                        let submitted = !is_multiline
                            && edit_resp.lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter));
                        if submitted {
                            let val = ctrl.input_buffer.clone();
                            if !cmd.is_empty() {
                                emit_command_or_verb(&cmd, &val, actions);
                            } else if !val.trim().is_empty() {
                                emit_command_or_verb(&val, "", actions);
                            }
                        }
                    }
                }
                "LABEL" => {
                    let text = ctrl_snap
                        .props
                        .get("text")
                        .map(String::as_str)
                        .unwrap_or("");
                    let font_size = ctrl_snap
                        .props
                        .get("font-size")
                        .and_then(|s| s.parse::<f32>().ok())
                        .unwrap_or(12.5)
                        .clamp(9.0, 28.0);
                    let color = ctrl_snap
                        .props
                        .get("text-color")
                        .and_then(|c| parse_hex_color(c))
                        .unwrap_or(colors.text_primary);
                    ui.label(egui::RichText::new(text).size(font_size).color(color));
                }
                "GRID" => {
                    let (cols, rows) = ctrl_snap.parsed_cells();
                    let cols = cols.clamp(1, 24);
                    let rows = rows.clamp(1, 64);
                    let cur = ctrl_snap.parsed_current_cell();
                    let cmd = ctrl_snap.props.get("command").cloned().unwrap_or_default();

                    egui::Frame::NONE
                        .fill(colors.bg_canvas)
                        .stroke(colors.border_subtle_stroke())
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            egui::ScrollArea::both()
                                .id_salt(("dmf_grid_scroll", child_key))
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    egui::Grid::new(("dmf_grid", child_key))
                                        .striped(true)
                                        .spacing(Vec2::new(6.0, 4.0))
                                        .show(ui, |ui| {
                                            for r in 1..=rows {
                                                for c in 1..=cols {
                                                    let cell_text = ctrl_snap
                                                        .grid_cells
                                                        .get(&(c, r))
                                                        .map(String::as_str)
                                                        .unwrap_or("");
                                                    let selected = cur == (c, r);
                                                    let cell_btn = egui::Button::new(
                                                        egui::RichText::new(
                                                            if cell_text.is_empty() {
                                                                "·"
                                                            } else {
                                                                cell_text
                                                            },
                                                        )
                                                        .size(11.5)
                                                        .color(if selected {
                                                            colors.bg_canvas
                                                        } else {
                                                            colors.text_primary
                                                        }),
                                                    )
                                                    .fill(if selected {
                                                        colors.accent_violet
                                                    } else {
                                                        colors.bg_card
                                                    })
                                                    .corner_radius(CornerRadius::same(5))
                                                    .min_size(Vec2::new(56.0, 22.0));
                                                    if ui.add(cell_btn).clicked() {
                                                        if let Some(ctrl) =
                                                            self.controls.get_mut(child_key)
                                                        {
                                                            ctrl.props.insert(
                                                                "current-cell".into(),
                                                                format!("{c},{r}"),
                                                            );
                                                        }
                                                        actions.push(
                                                            SkinControlAction::GridCellClicked {
                                                                control: ctrl_snap.id.clone(),
                                                                col: c,
                                                                row: r,
                                                            },
                                                        );
                                                        if !cmd.is_empty() {
                                                            emit_command_or_verb(&cmd, "", actions);
                                                        }
                                                    }
                                                }
                                                ui.end_row();
                                            }
                                        });
                                });
                        });
                }
                "TAB" => {
                    let tabs = ctrl_snap.parsed_tabs();
                    let active_idx = ctrl_snap.active_tab.min(tabs.len().saturating_sub(1));
                    let on_tab = ctrl_snap.props.get("on-tab").cloned().unwrap_or_default();
                    let mut selected_tab_name: Option<String> = None;

                    ui.horizontal_wrapped(|ui| {
                        for (idx, tab_name) in tabs.iter().enumerate() {
                            let active = idx == active_idx;
                            let pill = egui::Button::new(
                                egui::RichText::new(tab_name).size(12.0).strong().color(
                                    if active {
                                        colors.bg_canvas
                                    } else {
                                        colors.text_secondary
                                    },
                                ),
                            )
                            .fill(if active {
                                colors.accent_violet
                            } else {
                                colors.bg_card
                            })
                            .corner_radius(CornerRadius::same(6));
                            if ui.add(pill).clicked() {
                                if let Some(ctrl) = self.controls.get_mut(child_key) {
                                    ctrl.active_tab = idx;
                                    ctrl.props.insert("current-tab".into(), tab_name.clone());
                                }
                                actions.push(SkinControlAction::TabChanged {
                                    control: ctrl_snap.id.clone(),
                                    tab: tab_name.clone(),
                                });
                                if !on_tab.is_empty() {
                                    emit_command_or_verb(&on_tab, tab_name, actions);
                                }
                            }
                            if active {
                                selected_tab_name = Some(tab_name.clone());
                            }
                        }
                    });

                    // Render child controls of the currently selected tab pane if it exists in the tree.
                    if let Some(tab_pane) = selected_tab_name {
                        if let Some(pane_key) = self.resolve_key(&tab_pane) {
                            if let Some(pane_children) =
                                self.controls.get(&pane_key).map(|c| c.children.clone())
                            {
                                ui.add_space(4.0);
                                self.render_children(ui, &pane_children, actions);
                            }
                        }
                    }
                }
                "OUTPUT" => {
                    egui::Frame::NONE
                        .fill(colors.bg_canvas)
                        .stroke(colors.border_subtle_stroke())
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("dmf_output", child_key))
                                .max_height(200.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    for line in &ctrl_snap.output_lines {
                                        let runs = parse_chat_html(line);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 0.0;
                                            for run in &runs {
                                                let mut rt =
                                                    egui::RichText::new(&run.text).size(12.2);
                                                rt = rt.color(
                                                    run.resolve_color(ui.visuals().dark_mode),
                                                );
                                                if run.bold {
                                                    rt = rt.strong();
                                                }
                                                if run.italic {
                                                    rt = rt.italics();
                                                }
                                                if let Some(href) = &run.href {
                                                    if ui.link(rt).clicked() {
                                                        let cleaned = href
                                                            .trim_start_matches("byond://")
                                                            .to_string();
                                                        actions.push(SkinControlAction::Topic(
                                                            cleaned,
                                                        ));
                                                    }
                                                } else {
                                                    ui.label(rt);
                                                }
                                            }
                                        });
                                    }
                                });
                        });
                }
                _ => {
                    // Recursively render any nested container children.
                    if !ctrl_snap.children.is_empty() {
                        self.render_children(ui, &ctrl_snap.children, actions);
                    }
                }
            });
            ui.add_space(4.0);
        }
    }

    fn remove_subtree(&mut self, root_lower: &str) -> Vec<String> {
        let keys = collect_subtree_keys(&self.controls, root_lower);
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
                parent
                    .children
                    .retain(|c| !removed_set.contains(c.as_str()));
            }
        }
        for key in &keys {
            self.controls.remove(key);
        }
        self.windows.retain(|w| !removed_set.contains(w.as_str()));
        keys
    }
}

fn collect_subtree_keys(
    controls: &BTreeMap<String, ClientSkinControl>,
    root_lower: &str,
) -> Vec<String> {
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![root_lower.to_string()];
    while let Some(key) = stack.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        if let Some(ctrl) = controls.get(&key) {
            order.push(key.clone());
            for child in ctrl.children.iter().rev() {
                stack.push(child.clone());
            }
        }
    }
    let prefix = format!("{root_lower}.");
    for key in controls.keys() {
        if key.starts_with(&prefix) && seen.insert(key.clone()) {
            order.push(key.clone());
        }
    }
    order
}

fn emit_command_or_verb(cmd: &str, input_arg: &str, actions: &mut Vec<SkinControlAction>) {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some(rest) = trimmed.strip_prefix('.') {
        let full = if input_arg.is_empty() {
            rest.to_string()
        } else {
            format!("{rest} {input_arg}")
        };
        actions.push(SkinControlAction::Command(full));
        return;
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let verb = parts.next().unwrap_or("").to_string();
    let base_arg = parts.next().unwrap_or("").trim();
    let arg = match (base_arg.is_empty(), input_arg.is_empty()) {
        (true, true) => String::new(),
        (false, true) => base_arg.to_string(),
        (true, false) => input_arg.to_string(),
        (false, false) => format!("{base_arg} {input_arg}"),
    };
    actions.push(SkinControlAction::Verb { verb, arg });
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
            | "is-multiline"
            | "can-close"
            | "can-resize"
            | "can-minimize"
            | "titlebar"
            | "statusbar"
            | "right-click"
    )
}

fn normalize_flag(value: &str) -> String {
    let t = value.trim();
    if t.eq_ignore_ascii_case("false") || t == "0" || t.is_empty() {
        "false".to_string()
    } else {
        "true".to_string()
    }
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
    if let Some((a, b)) = trimmed
        .split_once(',')
        .or_else(|| trimmed.split_once(['x', 'X']))
    {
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

fn normalize_prop(key: &str, prev: Option<&str>, value: &str, is_list: bool) -> String {
    if is_flag_prop(key) {
        normalize_flag(value)
    } else if key == "cells" {
        normalize_cells(prev, value, is_list)
    } else if key == "current-cell" {
        normalize_current_cell(value, is_list)
    } else {
        value.to_string()
    }
}

/// Parse BYOND `winset` parameter strings supporting quotes (`"..."`), escapes, `;`/`&`,
/// and `list2params` form-encoding (matching `client/src/skin.ts::parseWinsetParams`).
pub fn parse_winset_params(params: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let is_form_encoded = !params.contains([' ', '\t', '\r', '\n', '"', ';'])
        && (params.contains('&') || has_percent_hex(params));
    if is_form_encoded {
        for pair in params.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
            let key = form_decode(raw_k).trim().to_ascii_lowercase();
            let val = form_decode(raw_v);
            if !key.is_empty() {
                out.push((key, val));
            }
        }
        return out;
    }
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
                params[val_start..i].trim().to_string()
            }
        } else {
            String::new()
        };
        let key = raw_key.to_ascii_lowercase();
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
}

fn has_percent_hex(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i] == b'%' && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            return true;
        }
        i += 1;
    }
    false
}

fn form_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
            out.push(b'%');
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn form_encode(val: &str) -> String {
    let mut out = String::with_capacity(val.len() + 8);
    for &b in val.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "%{other:02X}");
            }
        }
    }
    out
}

fn encode_winget_val(val: &str) -> String {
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

fn parse_dim_pair(s: &str) -> Option<(f32, f32)> {
    let (w, h) = s.split_once('x').or_else(|| s.split_once('X'))?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn parse_pos_pair(s: &str) -> Option<(f32, f32)> {
    let (x, y) = s.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn parse_grid_cells(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(['x', 'X', ','])?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

fn parse_hex_color(hex: &str) -> Option<Color32> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

#[cfg(test)]
mod workspace_skin_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn station_actions_follow_live_embedded_panes_in_declaration_order() {
        let mut tree = ClientSkinTree::from_skin_json(&json!({"windows":{
            "mainwindow":{"elems":[
                {"id":"layout","type":"CHILD","left":"info_and_buttons","right":"inputbuttons"},
                {"id":"wiki","type":"BUTTON","text":"WIKI","command":"wiki"},
                {"id":"changelog","type":"BUTTON","text":"Changelog","command":"Changelog"}]},
            "info_and_buttons":{"elems":[{"id":"split","type":"CHILD","left":"infobuttons","right":"infowindow"}]},
            "infobuttons":{"elems":[
                {"id":"reconnect","type":"BUTTON","text":"Reconnect","command":".reconnect"},
                {"id":"emotes","type":"BUTTON","text":"Emotes","command":"Emote-Panel"},
                {"id":"menu","type":"BUTTON","text":"Menu","command":".winset menu.is-visible=true","is-checked":"true","tooltip":"Station menu"},
                {"id":"hotkeys","type":"BUTTON","text":"Hotkeys","command":"Hotkeys-Help"},
                {"id":"ooc","type":"BUTTON","text":"OOC","command":"OOC"},
                {"id":"wiki","type":"BUTTON","text":"Wiki","command":"Wiki"},
                {"id":"rules","type":"BUTTON","text":"Rules","command":"Rules"},
                {"id":"hidden","type":"BUTTON","text":"Hide","command":"Hide","is-visible":"false"},
                {"id":"disabled","type":"BUTTON","text":"Disable","command":"Disable","is-disabled":"true"},
                {"id":"silent","type":"BUTTON","text":"Silent","command":""},
                {"id":"mode","type":"BUTTON","text":"IC","button-type":"pushbox","command":".winset input.command=say"}]},
            "inputbuttons":{"elems":[{"id":"say","type":"BUTTON","text":"Say","command":"Say"}]},
            "infowindow":{"elems":[{"id":"info","type":"INFO"}]},
            "floating":{"elems":[{"id":"confirm","type":"BUTTON","text":"Confirm","command":"Confirm"}]}
        }}));
        let buttons = tree.top_action_buttons();
        assert_eq!(
            buttons.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(),
            [
                "Reconnect",
                "Emotes",
                "Menu",
                "Hotkeys",
                "OOC",
                "Wiki",
                "Rules",
                "Changelog"
            ]
        );
        assert_eq!(buttons[0].command, ".reconnect");
        assert_eq!(buttons[2].tooltip.as_deref(), Some("Station menu"));
        assert!(buttons[2].is_checked);
        assert_eq!(tree.visible_renderable_windows(), ["floating"]);
        tree.winset("infobuttons.reconnect", "is-disabled=true");
        assert_eq!(tree.top_action_buttons()[0].label, "Emotes");
    }

    #[test]
    fn map_right_click_handles_tg_nova_map_screen_pre_skin_winset_and_secondary_maps() {
        // 1. Pre-skin `winset(src, "map_screen.map", "right-click=true")` must NOT be dropped.
        let mut tree = ClientSkinTree::new();
        assert!(!tree.map_right_click_enabled());
        tree.winset("map_screen.map", "right-click=true");
        assert!(tree.map_right_click_enabled());
        assert_eq!(
            tree.winget_single("map", "right-click").as_deref(),
            Some("true")
        );

        // 2. Loading TG/Nova `skin.dmf` with `map_screen.map` + secondary `character_preview_map`
        //    + an additional cloned `.map` control keeps primary map `right-click` intact.
        let mut nova = ClientSkinTree::from_skin_json(&json!({
            "windows": {
                "map_screen": {
                    "elems": [
                        {"id": "map_screen", "type": "MAIN", "is-pane": "true"},
                        {"id": "map", "type": "MAP", "is-default": "true", "right-click": "true"}
                    ]
                },
                "preferences_window": {
                    "elems": [
                        {"id": "preferences_window", "type": "MAIN", "is-visible": "false"},
                        {"id": "character_preview_map", "type": "MAP", "right-click": "true"}
                    ]
                },
                "camera_popup": {
                    "elems": [
                        {"id": "camera_popup", "type": "MAIN"},
                        {"id": "map", "type": "MAP", "right-click": "false"}
                    ]
                }
            }
        }));
        assert!(nova.map_right_click_enabled());
        // Observer mode (`set_right_click_menu_mode(FALSE)`):
        nova.winset("map_screen.map", "right-click=false");
        assert!(!nova.map_right_click_enabled());
        // Living / combat mode (`set_right_click_menu_mode(TRUE)`):
        nova.winset("map_screen.map", "right-click=true");
        assert!(nova.map_right_click_enabled());
        // Cross-alias `winset` (`mapwindow.map`, `:map`, `control=""` with `map.right-click=...`):
        nova.winset("mapwindow.map", "right-click=false");
        assert!(!nova.map_right_click_enabled());
        nova.winset("", ":map.right-click=true");
        assert!(nova.map_right_click_enabled());
        // Secondary map winset must NOT clobber primary map right-click:
        nova.winset("preferences_window.character_preview_map", "right-click=false");
        assert!(nova.map_right_click_enabled());
    }
}
