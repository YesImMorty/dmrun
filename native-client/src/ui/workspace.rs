use crate::protocol::{ClientPacket, DecodedView, PromptMsg, StatPanel};
use crate::render::{GpuBackendInfo, RenderTelemetry};
use crate::scene::{
    AssetManager, CameraFollow, LogicalVec2,
    camera::{build_hit_test_ops, format_click_screen_loc},
    hit_test_with_sheet,
};
use crate::ui::chat_html::{
    ChatEntry, ChatSegment, parse_chat_html, parse_chat_segments, parse_css_color,
    sanitize_ballot_glyphs,
};
use crate::ui::motion::{AnimatedTabPill, SmoothCollapse};
use crate::ui::skin_controls::{ActiveMacro, ClientSkinTree, SkinControlAction};
use crate::ui::theme::{ThemeColors, apply_launcher_visuals, semibold_font_id};
use crate::ui::{UiLocale, VectorIcon, paint_icon};
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::webview::{BrowseWindow, WebViewAction, WebViewHost};
use dmrun_client_core::macro_rules::direction_command;
use egui::{Color32, CornerRadius, Key, Pos2, Rect, Stroke, Vec2};
use std::collections::{HashMap, VecDeque};

const MAX_CHAT_LINES: usize = 600;
const MAX_CHAT_DEDUP: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideTab {
    Chat,
    Status,
    Verbs,
}

#[derive(Debug, Clone)]
pub enum WorkspaceAction {
    SendPacket(ClientPacket),
    Disconnect,
    ToggleSettingsDrawer,
}

struct MacroRepeat {
    command: String,
    key: String,
    due_ms: f64,
}

/// In-game workspace state: station controls, full-bleed GPU map canvas,
/// spring-collapsible Chat/Status/Verbs split-pane, floating `browse()` windows,
/// prompt dialogs, and F3 performance HUD overlay.
pub struct WorkspaceState {
    pub server_title: String,
    pub connection_status: String,
    pub connected: bool,
    pub compressed: bool,
    pub rtt_ms: Option<f32>,
    pub total_wire_bytes: u64,
    pub total_inflated_bytes: u64,

    // Right dock & animated tabs
    pub dock_collapse: SmoothCollapse,
    pub active_tab: SideTab,
    pub tab_pill: AnimatedTabPill,
    pub show_perf_hud: bool,
    pub developer_mode: bool,

    // Chat + command bar + history
    pub chat: VecDeque<ChatEntry>,
    /// Monotonic count of chat entries ever pushed in this session (survives `MAX_CHAT_LINES` eviction).
    pub chat_total_count: usize,
    pub command_input: String,
    pub active_chat_channel: String,
    pub unread_chat_count: usize,
    pub command_history: Vec<String>,
    pub history_cursor: Option<usize>,
    history_draft: String,

    // Status & Verbs
    pub stat_panels: Vec<StatPanel>,
    pub active_stat_panel: usize,
    pub verbs: Vec<String>,
    pub verb_filter: String,
    /// Display name of the atom/HUD currently hovered beneath the map pointer (updated on move and stationary-cursor re-pick).
    pub hovered_name: Option<String>,

    // Active server prompt modal
    pub pending_prompt: Option<PromptMsg>,
    pub prompt_text_input: String,

    // Movement tracking & skin macros
    pub server_tl: f64,
    move_seq: u32,
    held_macros: HashMap<String, Option<(String, String)>>,
    held_move_keys: HashMap<String, u8>,
    macro_repeats: HashMap<String, MacroRepeat>,
    direct_walk_alt: bool,
    next_move_repeat_ms: Option<f64>,
    last_modifiers: (bool, bool, bool),
    last_map_mouse_px: [i32; 2],
    last_map_size_px: [i32; 2],
    last_map_rect: Option<Rect>,
    last_stage_rect: Option<Rect>,
    pending_webview_winsets: Vec<(String, String)>,
    pending_webview_outputs: Vec<(String, String)>,
    pub tgui_chat_ready: bool,
    recent_chat_dedup: VecDeque<(bool, String)>,
    pub last_viewport_logical: Vec2,
    pub skin_tree: ClientSkinTree,
    pub user_dock_width: Option<f32>,
    active_drag: Option<ActiveDrag>,
    has_custom_map_cursor: bool,
    drag_ghost_enabled: bool,
    images: WorkspaceImages,
    browse_documents: LruCache<String, (String, Vec<ChatSegment>)>,
    http_origin: Option<String>,
    cache_scope: Option<String>,
    verb_categories: HashMap<String, String>,
    pub locale: crate::ui::UiLocale,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceState {
    pub fn new() -> Self {
        Self {
            server_title: "Station".to_string(),
            connection_status: "Connecting...".to_string(),
            connected: false,
            compressed: false,
            rtt_ms: None,
            total_wire_bytes: 0,
            total_inflated_bytes: 0,
            dock_collapse: SmoothCollapse::new(true),
            active_tab: SideTab::Chat,
            tab_pill: AnimatedTabPill::new(),
            show_perf_hud: false,
            developer_mode: false,
            chat: VecDeque::with_capacity(MAX_CHAT_LINES),
            chat_total_count: 0,
            command_input: String::new(),
            active_chat_channel: "say".into(),
            unread_chat_count: 0,
            command_history: Vec::new(),
            history_cursor: None,
            history_draft: String::new(),
            stat_panels: Vec::new(),
            active_stat_panel: 0,
            verbs: Vec::new(),
            verb_filter: String::new(),
            hovered_name: None,
            pending_prompt: None,
            prompt_text_input: String::new(),
            server_tl: 1.0,
            move_seq: 0,
            held_macros: HashMap::new(),
            held_move_keys: HashMap::new(),
            macro_repeats: HashMap::new(),
            direct_walk_alt: false,
            next_move_repeat_ms: None,
            last_modifiers: (false, false, false),
            last_map_mouse_px: [0, 0],
            last_map_size_px: [480, 480],
            last_map_rect: None,
            last_stage_rect: None,
            pending_webview_winsets: Vec::new(),
            pending_webview_outputs: Vec::new(),
            tgui_chat_ready: false,
            recent_chat_dedup: VecDeque::with_capacity(MAX_CHAT_DEDUP),
            last_viewport_logical: Vec2::new(800.0, 600.0),
            skin_tree: ClientSkinTree::new(),
            active_drag: None,
            has_custom_map_cursor: false,
            drag_ghost_enabled: true,
            user_dock_width: None,
            http_origin: None,
            cache_scope: None,
            images: WorkspaceImages::default(),
            browse_documents: LruCache::new(NonZeroUsize::new(12).unwrap()),
            verb_categories: HashMap::new(),
            locale: crate::ui::UiLocale::ZhHans,
        }
    }

    pub fn reset_for_connection(&mut self, title: String) {
        self.server_title = title;
        self.connection_status = "Connecting...".to_string();
        self.connected = false;
        self.rtt_ms = None;
        self.total_wire_bytes = 0;
        self.total_inflated_bytes = 0;
        self.active_drag = None;
        self.has_custom_map_cursor = false;
        self.last_map_rect = None;
        self.last_stage_rect = None;
        self.images = WorkspaceImages::default();
        self.browse_documents.clear();
        self.http_origin = None;
        self.cache_scope = None;
        self.verb_categories.clear();
        self.chat.clear();
        self.chat_total_count = 0;
        self.command_input.clear();
        self.active_chat_channel = "say".into();
        self.unread_chat_count = 0;
        self.command_history.clear();
        self.history_cursor = None;
        self.history_draft.clear();
        self.active_stat_panel = 0;
        self.stat_panels.clear();
        self.verbs.clear();
        self.hovered_name = None;
        self.pending_prompt = None;
        self.server_tl = 1.0;
        self.held_macros.clear();
        self.held_move_keys.clear();
        self.macro_repeats.clear();
        self.direct_walk_alt = false;
        self.next_move_repeat_ms = None;
        self.last_modifiers = (false, false, false);
        self.pending_webview_winsets.clear();
        self.pending_webview_outputs.clear();
        self.tgui_chat_ready = false;
        self.recent_chat_dedup.clear();
        self.move_seq = 0;
        self.skin_tree = ClientSkinTree::new();
    }

    fn next_move_seq(&mut self) -> u32 {
        self.move_seq = self.move_seq.wrapping_add(1).max(1);
        self.move_seq
    }

    /// Update the server tick lag (`world.tick_lag`) without running full walkability reconciliation.
    pub fn set_server_tl(&mut self, tl: f64) {
        if tl.is_finite() && tl > 0.0 {
            self.server_tl = tl;
        }
    }

    /// True if the active `.dmf` macro set explicitly binds `byond_key` (excluding wildcard `Any`).
    pub fn has_explicit_macro(
        &self,
        byond_key: &str,
        alt: bool,
        ctrl: bool,
        shift: bool,
    ) -> bool {
        self.skin_tree
            .lookup_macro(byond_key, alt, ctrl, shift, false, false)
            .is_some()
            || self
                .skin_tree
                .lookup_macro(byond_key, alt, ctrl, shift, true, false)
                .is_some()
    }

    /// True if the active `.dmf` macro set handles `byond_key` (either explicitly or via `Any`).
    pub fn has_macro_or_any(&self, byond_key: &str) -> bool {
        self.skin_tree
            .lookup_macro(byond_key, false, false, false, false, true)
            .is_some()
            || self
                .skin_tree
                .lookup_macro(byond_key, false, false, false, true, true)
                .is_some()
    }

    /// Current repeat cadence (ms) for direct `HeldMovement` when not using skin macros.
    pub fn move_repeat_period_ms(&self) -> f64 {
        let normal = self.tick_period_ms();
        if self.direct_walk_alt {
            normal * 2.0
        } else {
            normal
        }
    }

    fn tick_period_ms(&self) -> f64 {
        (self.server_tl * 100.0).clamp(25.0, 200.0)
    }

    fn held_move_dir(&self) -> u8 {
        let mut dir = self
            .held_move_keys
            .values()
            .fold(0u8, |acc, &bit| acc | bit);
        // Opposite keys cancel out, the server rejects a direction holding both.
        for axis in [3, 12] {
            if dir & axis == axis {
                dir &= !axis;
            }
        }
        dir
    }

    /// Handle a physical key press on the map canvas (matches `client/src/input.ts::GameInput`).
    ///
    /// Dispatches active `.dmf` skin macros (`Ctrl+W` -> `W` -> `Any`, saving the matching `+UP`
    /// release macro for keyup) when present; otherwise drives continuous `HeldMovement` repeats
    /// for WASD / Arrow keys so holding a movement key walks continuously without tapping.
    pub fn handle_key_down(
        &mut self,
        byond_key: &str,
        alt: bool,
        ctrl: bool,
        shift: bool,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) -> bool {
        let token = byond_key.to_ascii_uppercase();
        if self.held_macros.contains_key(&token) || self.held_move_keys.contains_key(&token) {
            return true;
        }
        let down = self
            .skin_tree
            .lookup_macro(byond_key, alt, ctrl, shift, false, true);
        let up = self
            .skin_tree
            .lookup_macro(byond_key, alt, ctrl, shift, true, true);
        if down.is_some() || up.is_some() {
            self.held_macros.insert(
                token.clone(),
                up.map(|up| (up.command, byond_key.to_string())),
            );
            if let Some(down) = down {
                self.press_macro(token, down, byond_key, now_ms, actions);
            }
            return true;
        }
        // Keep skin macros authoritative. Only the direct WASD fallback
        // supports Alt walking, leaving Alt+arrows and Ctrl+Alt untouched.
        if token == "ALT" && !ctrl {
            self.direct_walk_alt = true;
        }
        if !ctrl && (!alt || matches!(token.as_str(), "W" | "A" | "S" | "D")) {
            if let Some(bit) = byond_key_to_move_dir(byond_key) {
                // The map may have gained focus while Alt was already down.
                self.direct_walk_alt = alt;
                self.press_direction(token, bit, now_ms, actions);
                return true;
            }
        }
        false
    }

    fn press_macro(
        &mut self,
        token: String,
        down: ActiveMacro,
        byond_key: &str,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        if down.repeat {
            if let Some(dir) = direction_command(&down.command) {
                self.press_direction(token, dir, now_ms, actions);
                return;
            }
            self.macro_repeats.insert(
                token,
                MacroRepeat {
                    command: down.command.clone(),
                    key: byond_key.to_string(),
                    due_ms: now_ms + self.tick_period_ms(),
                },
            );
        }
        self.run_macro_command(&down.command, byond_key, actions);
    }

    fn press_direction(
        &mut self,
        token: String,
        bits: u8,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        self.held_move_keys.insert(token, bits);
        let dir = self.held_move_dir();
        if dir != 0 {
            let seq = self.next_move_seq();
            actions.push(WorkspaceAction::SendPacket(ClientPacket::Move { dir, seq }));
            self.next_move_repeat_ms = Some(now_ms + self.move_repeat_period_ms());
        }
    }

    /// Handle a physical key release, firing the `+UP` macro chosen at keydown if any.
    pub fn handle_key_up(&mut self, byond_key: &str, actions: &mut Vec<WorkspaceAction>) {
        let token = byond_key.to_ascii_uppercase();
        if token == "ALT" {
            self.direct_walk_alt = false;
        }
        if self.held_move_keys.remove(&token).is_some() && self.held_move_keys.is_empty() {
            self.next_move_repeat_ms = None;
        }
        self.macro_repeats.remove(&token);
        if let Some(Some((cmd, orig_key))) = self.held_macros.remove(&token) {
            self.run_macro_command(&cmd, &orig_key, actions);
        }
    }

    /// Advance the repeat timers of held `+REP` macros and of continuous `HeldMovement`.
    pub fn tick_held_movement(&mut self, now_ms: f64, actions: &mut Vec<WorkspaceAction>) {
        self.tick_macro_repeats(now_ms, actions);
        if self.held_move_keys.is_empty() {
            self.next_move_repeat_ms = None;
            return;
        }
        let period = self.move_repeat_period_ms();
        let due = self.next_move_repeat_ms.unwrap_or(now_ms);
        if now_ms >= due {
            let dir = self.held_move_dir();
            if dir != 0 {
                let seq = self.next_move_seq();
                actions.push(WorkspaceAction::SendPacket(ClientPacket::Move { dir, seq }));
            }
            let late = (now_ms - due).max(0.0);
            let delay = if late < period * 0.5 {
                period - late
            } else {
                period
            };
            self.next_move_repeat_ms = Some(now_ms + delay.max(1.0));
        }
    }

    fn tick_macro_repeats(&mut self, now_ms: f64, actions: &mut Vec<WorkspaceAction>) {
        if self.macro_repeats.is_empty() {
            return;
        }
        let period = self.tick_period_ms();
        let mut due = Vec::new();
        for repeat in self.macro_repeats.values_mut() {
            if now_ms >= repeat.due_ms {
                // A long stall runs the macro once instead of catching up.
                repeat.due_ms = (repeat.due_ms + period).max(now_ms + period * 0.5);
                due.push((repeat.command.clone(), repeat.key.clone()));
            }
        }
        for (command, key) in due {
            self.run_macro_command(&command, &key, actions);
        }
    }

    /// Release all currently held keys & fire pending `+UP` macros (on focus loss or text input focus).
    pub fn release_all_keys(&mut self, actions: &mut Vec<WorkspaceAction>) {
        self.held_move_keys.clear();
        self.macro_repeats.clear();
        self.direct_walk_alt = false;
        self.next_move_repeat_ms = None;
        if !self.held_macros.is_empty() {
            let held: Vec<_> = self.held_macros.drain().collect();
            for (_, up) in held {
                if let Some((cmd, orig_key)) = up {
                    self.run_macro_command(&cmd, &orig_key, actions);
                }
            }
        }
    }

    /// Execute one BYOND macro command string (direct port of `client/src/main.ts::runCommand`).
    fn run_macro_command(&mut self, command: &str, key: &str, actions: &mut Vec<WorkspaceAction>) {
        let mouse_pos = format!(
            "{} {}",
            self.last_map_mouse_px[0], self.last_map_mouse_px[1]
        );
        let map_size = format!("{} {}", self.last_map_size_px[0], self.last_map_size_px[1]);
        for raw_line in split_skin_command_lines(command) {
            let line = raw_line
                .replace("[[*]]", key)
                .replace("[[map.mouse-pos]]", &mouse_pos)
                .replace("[[map.size]]", &map_size);
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if let Some(rest) = trimmed.get(7..).filter(|r| {
                lower.starts_with(".output") && (r.is_empty() || r.starts_with(char::is_whitespace))
            }) {
                if let Some((target, msg)) = parse_macro_output_args(rest) {
                    self.handle_chat_output(Some(target), msg);
                    self.pending_webview_outputs
                        .push((target.to_string(), msg.to_string()));
                }
            } else if let Some(rest) = trimmed.get(7..).filter(|r| {
                lower.starts_with(".winset") && (r.is_empty() || r.starts_with(char::is_whitespace))
            }) {
                let raw_ws = rest.trim();
                if !raw_ws.is_empty() {
                    let unquoted = strip_outer_quotes(raw_ws).replace("\\\"", "\"");
                    self.eval_client_winset(&unquoted);
                }
            } else if lower == ".configure"
                || lower == ".quit"
                || lower.starts_with(".add-particles")
            {
                // Client-only BYOND commands not sent to server.
            } else {
                actions.push(WorkspaceAction::SendPacket(ClientPacket::Command {
                    text: trimmed.to_string(),
                }));
            }
        }
    }

    /// Evaluate a BYOND client `.winset` command string including conditional `? ... : ...`
    /// expressions (`ctrl.prop=expected ? true_branch : false_branch` and bare
    /// `ctrl.prop ? true_branch : false_branch`, safely handling `:map.` type selectors) and queue
    /// resolved mutations for forwarding to the Unified Native UI Shell.
    pub fn eval_client_winset(&mut self, spec: &str) {
        let trimmed_spec = spec.trim();
        if trimmed_spec.is_empty() {
            return;
        }
        // If the command contains a top-level ternary `?`, evaluate its condition with full
        // `lhs = expected` (and bare truthiness) support and BYOND `:map.`-aware branch splitting.
        if let Some(q_idx) = find_unquoted_char(trimmed_spec, '?') {
            let cond_trimmed = trimmed_spec[..q_idx].trim();
            let branches = trimmed_spec[q_idx + 1..].trim();
            let matched = self.eval_winset_condition(cond_trimmed);
            let (t_branch, f_branch) = split_winset_ternary_branches(branches);
            let chosen = if matched {
                t_branch.trim()
            } else {
                f_branch.unwrap_or("").trim()
            };
            for sub in split_unquoted_semicolons(chosen) {
                self.apply_client_winset_statement(sub);
            }
            return;
        }

        for raw_stmt in split_unquoted_semicolons(trimmed_spec) {
            self.apply_client_winset_statement(raw_stmt);
        }
    }

    fn apply_client_winset_statement(&mut self, stmt: &str) {
        let trimmed = stmt.trim();
        if trimmed.is_empty() {
            return;
        }
        self.skin_tree.winset("", trimmed);
        let webview_stmt = normalize_webview_map_selector(trimmed);
        self.pending_webview_winsets
            .push((String::new(), webview_stmt));
    }

    fn eval_winset_condition(&self, cond: &str) -> bool {
        let is_bool_lit = |s: &str| {
            matches!(
                s.trim().to_ascii_lowercase().as_str(),
                "true" | "false" | "1" | "0"
            )
        };
        let as_bool = |s: &str| {
            let t = s.trim();
            !t.is_empty() && !t.eq_ignore_ascii_case("false") && t != "0"
        };

        if let Some(eq_idx) = find_unquoted_char(cond, '=') {
            let lhs = cond[..eq_idx].trim();
            let raw_expected = cond[eq_idx + 1..].trim();
            let expected = strip_outer_quotes(raw_expected).trim();
            let Some((ctrl, prop)) = lhs.rsplit_once('.') else {
                return false;
            };
            let current = self
                .skin_tree
                .winget_single(ctrl.trim(), prop.trim())
                .unwrap_or_default();
            if is_bool_lit(expected) && (current.trim().is_empty() || is_bool_lit(&current)) {
                as_bool(&current) == as_bool(expected)
            } else {
                current.trim().eq_ignore_ascii_case(expected)
            }
        } else if let Some((ctrl, prop)) = cond.rsplit_once('.') {
            self.skin_tree
                .winget_single(ctrl.trim(), prop.trim())
                .is_some_and(|v| as_bool(&v))
        } else {
            false
        }
    }

    /// Query a single `.dmf` skin property from `skin_tree`.
    pub fn skin_prop(&self, control: &str, prop: &str) -> Option<String> {
        self.skin_tree.winget_single(control, prop)
    }

    /// Drain `.winset` mutations emitted by local `.dmf` key macros so `app.rs` can sync them
    /// to `UiBridgeHandle`.
    pub fn drain_macro_winsets(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.pending_webview_winsets)
    }

    /// Drain `.output` payloads emitted by local `.dmf` key macros (such as TianGuan13's `F3`
    /// Admin Say `.output tgui_say.browser:update ...`) so `app.rs` can forward them to
    /// `UiBridgeHandle` or `WebViewHost`.
    pub fn drain_macro_outputs(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.pending_webview_outputs)
    }

    /// Update live map mouse position and viewport dimensions for `[[map.mouse-pos]]` and
    /// `[[map.size]]` macro substitutions when `#stage` is driven by the transparent WebView.
    pub fn set_last_map_geometry(&mut self, mouse_px: [i32; 2], size_px: [i32; 2]) {
        self.last_map_mouse_px = mouse_px;
        self.last_map_size_px = size_px;
    }

    /// Returns whether `.dmf` `map.right-click` is enabled (e.g. TG/NovaSector combat right-click).
    pub fn map_right_click_enabled(&self) -> bool {
        self.skin_tree.map_right_click_enabled()
    }

    /// Read `.dmf` MAP control `style` (falling back to `text-style`) and prepend `#maptext`
    /// defaults from `font-family` / `font-size` for `WgpuCompositor::set_skin_maptext_style`.
    pub fn map_text_style(&self) -> Option<String> {
        let query_map_prop = |prop: &str| -> Option<String> {
            for ctrl in ["mapwindow.map", "map_screen.map", "map"] {
                if let Some(val) = self
                    .skin_tree
                    .winget_single(ctrl, prop)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                {
                    return Some(val);
                }
            }
            None
        };

        let style_css = query_map_prop("style").or_else(|| query_map_prop("text-style"));
        let font_family = query_map_prop("font-family");
        let font_size = query_map_prop("font-size");

        let mut defaults = String::new();
        if let Some(fam) = font_family.as_deref() {
            if fam.contains(',') || fam.starts_with('"') || fam.starts_with('\'') {
                defaults.push_str(&format!("font-family:{fam};"));
            } else {
                defaults.push_str(&format!("font-family:\"{fam}\";"));
            }
        }
        if let Some(sz) = font_size.as_deref() {
            let has_unit = sz.bytes().any(|b| b.is_ascii_alphabetic() || b == b'%');
            if has_unit {
                if !sz
                    .trim_start_matches('0')
                    .starts_with(|c: char| c.is_ascii_alphabetic() || c == '%')
                {
                    defaults.push_str(&format!("font-size:{sz};"));
                }
            } else if sz.parse::<f32>().is_ok_and(|v| v.is_finite() && v > 0.0) {
                defaults.push_str(&format!("font-size:{sz}pt;"));
            }
        }

        if defaults.is_empty() && style_css.is_none() {
            return None;
        }
        let mut combined = String::new();
        if !defaults.is_empty() {
            combined.push_str(&format!("#maptext{{{defaults}}}\n"));
        }
        if let Some(css) = style_css {
            combined.push_str(&css);
        }
        Some(combined)
    }

    /// Build `ViewportConfig` from live `.dmf` `map` properties (`icon-size`, `zoom`,
    /// `zoom-mode`, `letterbox`).
    pub fn map_viewport_config(&self) -> crate::scene::ViewportConfig {
        let main_key = self.skin_tree.resolve_main_map_key();
        let prop = |name: &str| {
            let candidates = [
                main_key.as_deref(),
                Some("map_screen.map"),
                Some("mapwindow.map"),
                Some(":map"),
                Some("map"),
            ];
            for ctrl in candidates.into_iter().flatten() {
                if let Some(val) = self
                    .skin_tree
                    .winget_single(ctrl, name)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                {
                    return Some(val);
                }
            }
            None
        };
        let mut cfg = crate::scene::ViewportConfig::default();
        if let Some(raw) = prop("icon-size") {
            if let Ok(v) = raw.trim().parse::<u32>() {
                cfg.icon_size = v;
            }
        }
        if let Some(raw) = prop("zoom") {
            if let Ok(v) = raw.trim().parse::<f32>() {
                if v.is_finite() && v >= 0.0 {
                    cfg.zoom = v;
                }
            }
        }
        if let Some(raw) = prop("zoom-mode") {
            cfg.zoom_mode = crate::scene::ZoomMode::from_dmf(&raw);
        }
        if let Some(raw) = prop("letterbox") {
            let t = raw.trim();
            cfg.letterbox = !(t.eq_ignore_ascii_case("false") || t == "0");
        }
        cfg
    }

    /// Apply an incoming `SessionEvent::Skin(Value)` (either full `.dmf` skin tree or `winclone`).
    pub fn handle_skin_packet(&mut self, skin: &serde_json::Value) {
        self.skin_tree.load_skin_json(skin);
    }

    /// Apply a `winclone(src, dst)` deep-clone to the live `.dmf` skin control tree.
    pub fn handle_winclone(&mut self, src: &str, dst: &str) {
        self.skin_tree.winclone(src, dst);
    }

    /// Apply a `winset(control, params)` mutation to the live `.dmf` skin control tree.
    pub fn handle_winset(&mut self, control: &str, params: &str) {
        self.skin_tree.winset(control, params);
    }

    /// Route `ChatOutput` cleanly:
    /// - Decodes `browseroutput:*` TGUI chat JSON (`chat/message`) into Chat while dropping
    ///   control/telemetry/asset/ping noise.
    /// - Decodes `statbrowser:*` JSON (`update_stat` -> `stat_panels`, `init_verbs` -> `verbs`).
    /// - Suppresses other `control:func` utility messages (`asset_cache_browser:*`, `tooltip:*`,
    ///   `tgui_say*:*`, `escape_menu:*`, `tgui-window-*:*`) and raw asset filenames like
    ///   `html/typing_indicator.html`.
    /// - Deduplicates across TG's dual `browseroutput:update` + legacy `SEND_TEXT` emission.
    pub fn handle_chat_output(&mut self, control: Option<&str>, text: &str) {
        if let Some(ctrl) = control.map(str::trim).filter(|s| !s.is_empty()) {
            // 1. JS-callback target (`<control>:<jsFunc>`, e.g. `browseroutput:update`, `statbrowser:update`).
            if let Some((target, _func)) = ctrl.split_once(':') {
                let target_lower = target.trim().to_ascii_lowercase();
                let leaf = target_lower.rsplit('.').next().unwrap_or(&target_lower);
                if dmrun_client_core::browse_rules::is_docked_chat_browser_leaf(leaf) {
                    self.tgui_chat_ready = true;
                    for html in decode_tgui_chat_messages(text) {
                        self.push_chat_dedup(true, &html);
                    }
                    return;
                }
                if leaf == "statbrowser" {
                    self.handle_statbrowser_output(text);
                    return;
                }
                // Any other browser JS callback (tooltip, tgui_say, asset_cache_browser,
                // escape_menu, tgui-window-*) must NEVER be dumped as raw text into Chat.
                return;
            }

            let ctrl_lower = ctrl.to_ascii_lowercase();
            let leaf = ctrl_lower.rsplit('.').next().unwrap_or(&ctrl_lower);
            if dmrun_client_core::browse_rules::is_docked_chat_browser_leaf(leaf)
                || matches!(
                    leaf,
                    "statbrowser"
                        | "asset_cache_browser"
                        | "tooltip"
                        | "tgui_say"
                        | "commandbar_spy"
                        | "escape_menu"
                        | "nova_title_browser"
                )
                || leaf.starts_with("tgui-window-")
            {
                return;
            }

            // Route targeted non-main `.dmf` OUTPUT / GRID controls, letting main `output`
            // controls continue to the main chat stream.
            if !matches!(
                ctrl_lower.as_str(),
                "output" | "outputwindow.output" | "output_legacy.output"
            ) && self.skin_tree.push_output(ctrl, text)
            {
                return;
            }
        }

        // Plain chat output (`control == None` or main legacy `output` control).
        let trimmed = text.trim();
        if trimmed.is_empty() || is_raw_asset_probe_text(trimmed) {
            return;
        }
        // When TG's `browseroutput` TGUI chat is active, suppress the dummy 5-second fallback
        // banner sent to the hidden legacy `output` control (`tgui_panel.dm:67`).
        if self.tgui_chat_ready
            && (trimmed.contains("reload_tguipanel")
                || trimmed.contains("Failed to load fancy chat"))
        {
            return;
        }
        self.push_chat_dedup(false, text);
    }

    fn push_chat_dedup(&mut self, from_tgui: bool, html: &str) {
        let trimmed = html.trim();
        if trimmed.is_empty() || is_raw_asset_probe_text(trimmed) {
            return;
        }
        let norm_key = normalize_chat_dedup_key(trimmed);
        if !norm_key.is_empty() {
            // Only deduplicate against the OPPOSITE channel (`browseroutput` vs `SEND_TEXT`)
            // so intentional repeated messages from the same source are preserved!
            if let Some(pos) = self
                .recent_chat_dedup
                .iter()
                .position(|(src_tgui, k)| *src_tgui != from_tgui && k == &norm_key)
            {
                self.recent_chat_dedup.remove(pos);
                return;
            }
            if self.recent_chat_dedup.len() >= MAX_CHAT_DEDUP {
                self.recent_chat_dedup.pop_front();
            }
            self.recent_chat_dedup.push_back((from_tgui, norm_key));
        }
        self.push_chat_html(html);
    }

    fn handle_statbrowser_output(&mut self, raw: &str) {
        let decoded = decode_callback_json(raw);
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&decoded) else {
            return;
        };
        let Some(msg_type) = val.get("type").and_then(serde_json::Value::as_str) else {
            return;
        };
        let Some(payload) = val.get("payload") else {
            return;
        };
        match msg_type {
            "update_stat" => {
                let mut lines: Vec<(String, String, Option<u64>)> = Vec::new();
                for field in ["global_data", "other_str"] {
                    if let Some(arr) = payload.get(field).and_then(serde_json::Value::as_array) {
                        append_statbrowser_entries(arr, &mut lines);
                    }
                }
                if !lines.is_empty() {
                    if let Some(existing) = self
                        .stat_panels
                        .iter_mut()
                        .find(|p| p.name.eq_ignore_ascii_case("Status"))
                    {
                        existing.lines = lines;
                    } else {
                        self.stat_panels.insert(
                            0,
                            StatPanel {
                                name: "Status".to_string(),
                                lines,
                            },
                        );
                    }
                }
            }
            "init_verbs" | "add_verb_list" => {
                let list_val = payload
                    .get("verblist")
                    .or_else(|| payload.get("verbs"))
                    .unwrap_or(payload);
                if let Some(arr) = list_val.as_array() {
                    for entry in arr {
                        let name_opt = if let Some(s) = entry.as_str() {
                            Some(s)
                        } else if let Some(tuple) = entry.as_array() {
                            // TG sends `[category, verb_name, ...]`
                            tuple
                                .get(1)
                                .or_else(|| tuple.first())
                                .and_then(serde_json::Value::as_str)
                        } else if let Some(obj) = entry.as_object() {
                            obj.get("name").and_then(serde_json::Value::as_str)
                        } else {
                            None
                        };
                        if let Some(vname) = name_opt.map(str::trim).filter(|s| !s.is_empty()) {
                            let category = entry
                                .get(0)
                                .and_then(|v| v.as_str())
                                .or_else(|| entry.get("category").and_then(|v| v.as_str()));
                            if let Some(category) = category {
                                self.verb_categories
                                    .insert(vname.to_string(), category.into());
                            }
                            if !self.verbs.iter().any(|v| v.eq_ignore_ascii_case(vname)) {
                                self.verbs.push(vname.to_string());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn push_chat_html(&mut self, html: &str) {
        self.push_chat_entry(ChatEntry::from_html(html));
    }

    pub fn push_system_note(&mut self, text: &str, color: Color32) {
        self.push_chat_entry(ChatEntry::system(text, color));
    }

    /// Monotonic total chat messages received in this session (never shrinks on ring-buffer eviction).
    pub fn chat_total(&self) -> usize {
        self.chat_total_count.max(self.chat.len())
    }

    /// Sorted list of keys currently held down (via `.dmf` skin macros or direct movement fallback).
    pub fn held_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .held_macros
            .keys()
            .chain(self.held_move_keys.keys())
            .cloned()
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// True when any movement or skin macro key is currently held down.
    pub fn has_held_keys(&self) -> bool {
        !self.held_move_keys.is_empty() || !self.held_macros.is_empty()
    }

    fn push_chat_entry(&mut self, entry: ChatEntry) {
        if self.active_tab != SideTab::Chat || !self.dock_collapse.open {
            self.unread_chat_count = self.unread_chat_count.saturating_add(1);
        }
        if self.chat.len() >= MAX_CHAT_LINES {
            self.chat.pop_front();
        }
        self.chat.push_back(entry);
        self.chat_total_count = self.chat_total_count.saturating_add(1);
    }

    /// Render the complete in-game workspace and collect outbound gameplay/UI actions.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        dt: f32,
        fps: f32,
        gpu_info: &GpuBackendInfo,
        telemetry: &RenderTelemetry,
        map_texture: Option<egui::TextureId>,
        current_view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        webview: &mut WebViewHost,
        side_width: f32,
        now_ms: f64,
        time_ds: f64,
    ) -> (Vec<WorkspaceAction>, bool) {
        let colors = ThemeColors::for_ctx(ctx);
        let mut actions = Vec::new();
        let mut animating = false;

        if webview.is_any_docked_chat_ready() {
            self.tgui_chat_ready = true;
        }
        // Apply any `.winset` and `.output` mutations emitted by local macros to the WebView host too.
        for (ctrl, params) in self.pending_webview_winsets.drain(..) {
            webview.apply_winset(&ctrl, &params);
        }
        for (ctrl, text) in self.pending_webview_outputs.drain(..) {
            webview.dispatch_window_js_single(&ctrl, &text);
        }

        // Drain any asynchronous IPC events from native `wry` WebView windows.
        for wv_act in webview.drain_actions() {
            match wv_act {
                WebViewAction::Topic(href) => {
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::Topic { href }));
                }
                WebViewAction::Command(text) => {
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::Command { text }));
                }
                WebViewAction::Winset { control, params } => {
                    self.skin_tree.winset(&control, &params);
                    webview.apply_winset(&control, &params);
                }
                WebViewAction::Winget { .. } | WebViewAction::Closed(_) => {}
            }
        }

        // F3 toggles the live performance telemetry overlay only in developer mode and when
        // the active game skin does not claim F3 (either explicitly or via an `Any` macro).
        if self.developer_mode
            && !self.has_macro_or_any("F3")
            && ctx.input(|i| i.key_pressed(Key::F3))
        {
            self.show_perf_hud = !self.show_perf_hud;
        }

        self.images.set_base(image_base(
            self.http_origin.as_deref(),
            self.cache_scope.as_deref(),
            webview,
        ));
        self.images.poll(ctx);
        egui::TopBottomPanel::top("workspace_topbar")
            .exact_height(42.0)
            .frame(
                egui::Frame::NONE
                    .fill(colors.bg_elevated)
                    .stroke(colors.border_subtle_stroke())
                    .inner_margin(egui::Margin::symmetric(8, 0)),
            )
            .show(ctx, |ui| {
                apply_launcher_visuals(ui);
                ui.spacing_mut().item_spacing.x = 5.;
                ui.horizontal_centered(|ui| {
                    let wide = ui.available_width() >= 720.;
                    let station_width = (ui.available_width() * 0.15).clamp(52., 190.);
                    if icon_chip(
                        ui,
                        VectorIcon::Logout,
                        if wide {
                            self.locale.tr("启动器", "Launcher")
                        } else {
                            ""
                        },
                        false,
                    )
                    .on_hover_text(
                        self.locale
                            .tr("断开连接并返回启动器", "Disconnect and return to Launcher"),
                    )
                    .clicked()
                    {
                        actions.push(WorkspaceAction::Disconnect);
                    }
                    let status = if self.connected {
                        colors.status_online
                    } else {
                        colors.status_amber
                    };
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.), egui::Sense::hover());
                    let phase = (now_ms * 0.003).sin() as f32 * 0.5 + 0.5;
                    ui.painter().circle_filled(
                        dot.center(),
                        4. + phase,
                        status.gamma_multiply(0.22),
                    );
                    ui.painter().circle_filled(dot.center(), 3., status);
                    ui.add_sized(
                        [station_width, 26.],
                        egui::Label::new(
                            egui::RichText::new(&self.server_title).font(heading_font(ui, 13.)),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&self.server_title);
                    if wide && !self.connected {
                        telemetry_pill(ui, self.locale.tr("重连中", "Reconnecting"), status);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dock = if self.dock_collapse.open {
                            VectorIcon::SidebarCollapse
                        } else {
                            VectorIcon::SidebarExpand
                        };
                        if icon_chip(ui, dock, "", false)
                            .on_hover_text(
                                self.locale
                                    .tr("聊天 / 状态 / 动作", "Chat / Status / Verbs"),
                            )
                            .clicked()
                        {
                            self.dock_collapse.toggle();
                            if self.dock_collapse.open {
                                self.switch_tab(self.active_tab);
                            }
                        }
                        if icon_chip(ui, VectorIcon::Settings, "", false)
                            .on_hover_text(self.locale.tr("画面与音频设置", "Graphics & audio"))
                            .clicked()
                        {
                            actions.push(WorkspaceAction::ToggleSettingsDrawer);
                        }
                        let metrics = format!(
                            "{fps:.0} FPS · {} · {}",
                            gpu_info.backend,
                            format_rtt_ms(self.rtt_ms)
                        );
                        if ui
                            .selectable_label(self.show_perf_hud, "F3")
                            .on_hover_text(format!(
                                "{} · {metrics}",
                                self.locale.tr("帧率遥测", "Frame performance")
                            ))
                            .clicked()
                        {
                            self.show_perf_hud = !self.show_perf_hud;
                        }
                        if wide {
                            telemetry_pill(
                                ui,
                                &metrics,
                                match self.rtt_ms {
                                    Some(ms) if ms >= 160. => colors.status_coral,
                                    Some(ms) if ms >= 80. => colors.status_amber,
                                    Some(_) => colors.status_online,
                                    None => colors.text_secondary,
                                },
                            );
                        }
                        let windows: Vec<_> = webview
                            .visible_window_ids()
                            .into_iter()
                            .filter(|id| webview.is_window_hosted_natively(id))
                            .collect();
                        for (i, id) in windows.iter().enumerate() {
                            let label = window_chip_label(webview, id);
                            let reserve = if i + 1 < windows.len() { 148. } else { 76. };
                            if wide && chip_size(ui, &label).x + reserve < ui.available_width() {
                                window_chip(ui, webview, id, self.locale);
                            } else {
                                ui.menu_button(self.locale.tr("窗口", "Windows"), |ui| {
                                    for id in &windows[i..] {
                                        window_chip(ui, webview, id, self.locale);
                                    }
                                });
                                break;
                            }
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let buttons = self.skin_tree.top_action_buttons();
                            for (idx, button) in buttons.iter().enumerate() {
                                let width = chip_size(ui, &button.label).x;
                                if ui.available_width()
                                    < width + if idx + 1 < buttons.len() { 64. } else { 0. }
                                {
                                    ui.menu_button(self.locale.tr("更多", "More"), |ui| {
                                        for button in &buttons[idx..] {
                                            if action_chip(ui, button) {
                                                self.run_station_button(
                                                    &button.command,
                                                    webview,
                                                    &mut actions,
                                                );
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                    break;
                                }
                                if action_chip(ui, button) {
                                    self.run_station_button(&button.command, webview, &mut actions);
                                }
                            }
                        });
                    });
                });
            });
        // ── Spring-Collapsible Right Split-Pane (Chat / Status / Verbs) ──
        let (dock_t, dock_anim) = self.dock_collapse.step(dt);
        animating |= dock_anim;
        let dock_width = self.user_dock_width.unwrap_or(side_width).clamp(280., 560.);
        let current_dock_w = dock_width * dock_t;

        if current_dock_w > 4.0 {
            let panel = egui::SidePanel::right("workspace_right_dock")
                .exact_width(current_dock_w)
                .resizable(false)
                .frame(
                    egui::Frame::NONE
                        .fill(colors.bg_elevated)
                        .stroke(colors.border_subtle_stroke())
                        .inner_margin(egui::Margin::same(10)),
                )
                .show(ctx, |ui| {
                    apply_launcher_visuals(ui);
                    if dock_t > 0.35 {
                        animating |= self.show_side_pane(ui, dt, assets, webview, &mut actions);
                    }
                });
            if self.dock_collapse.open && dock_t > 0.98 {
                let edge = Rect::from_min_max(
                    panel.response.rect.left_top(),
                    panel.response.rect.left_bottom() + egui::vec2(6., 0.),
                );
                egui::Area::new("command-dock-resize".into())
                    .fixed_pos(edge.min)
                    .movable(false)
                    .order(egui::Order::Middle)
                    .show(ctx, |ui| {
                        let (rect, drag) = ui.allocate_exact_size(edge.size(), egui::Sense::drag());
                        let drag = drag.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                        if drag.hovered() || drag.dragged() {
                            ui.painter().vline(
                                rect.left() + 1.,
                                rect.y_range(),
                                Stroke::new(2.0_f32, colors.accent_lavender),
                            );
                        }
                        if drag.dragged() {
                            self.user_dock_width =
                                Some((dock_width - drag.drag_delta().x).clamp(280., 560.));
                        }
                    });
            }
        }

        if !ctx.input(|i| i.focused)
            || ctx.input(|i| i.key_pressed(Key::Escape))
            || self.pending_prompt.is_some()
            || map_texture.is_none()
        {
            self.cancel_drag(&mut actions);
        }
        // ── Full-Bleed Interactive GPU Map Canvas ──
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(colors.bg_canvas))
            .show(ctx, |ui| {
                let avail = ui.available_rect_before_wrap();
                self.last_viewport_logical = avail.size();
                self.last_stage_rect = Some(avail);
                let resp = ui.allocate_rect(avail, egui::Sense::click_and_drag());

                if let Some(tex_id) = map_texture {
                    // Aspect-preserving crisp presentation centered inside the viewport.
                    let log = camera.logical_view_size();
                    let aspect = (log.x.get() / log.y.get().max(1.0)).max(0.1);
                    let mut draw_w = avail.width();
                    let mut draw_h = draw_w / aspect;
                    if draw_h > avail.height() {
                        draw_h = avail.height();
                        draw_w = draw_h * aspect;
                    }
                    let img_rect =
                        Rect::from_center_size(avail.center(), Vec2::new(draw_w, draw_h));
                    self.last_map_rect = Some(img_rect);
                    self.last_map_size_px = [
                        img_rect.width().round().max(1.0) as i32,
                        img_rect.height().round().max(1.0) as i32,
                    ];
                    if let Some(hover) = ctx.input(|i| i.pointer.hover_pos()) {
                        if img_rect.contains(hover) {
                            self.last_map_mouse_px = [
                                (hover.x - img_rect.left()).round().max(0.0) as i32,
                                (hover.y - img_rect.top()).round().max(0.0) as i32,
                            ];
                        }
                    }
                    ui.painter().image(
                        tex_id,
                        img_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );

                    self.map_pointer(
                        ui,
                        &resp,
                        img_rect,
                        camera,
                        current_view,
                        assets,
                        now_ms,
                        time_ds,
                        &mut actions,
                    );
                } else {
                    self.last_map_rect = None;
                    // Clean GPU-ready standby backdrop when running headless or waiting for first view
                    ui.painter().rect_filled(avail, 0.0, colors.bg_canvas);
                    ui.painter().text(
                        avail.center(),
                        egui::Align2::CENTER_CENTER,
                        if self.connected {
                            self.locale
                                .tr("等待首次世界视野...", "Waiting for first world view...")
                        } else {
                            &self.connection_status
                        },
                        egui::FontId::proportional(15.0),
                        colors.text_secondary,
                    );
                }

                // Keyboard input: full `.dmf` skin macro dispatch (`KeyDown`/`KeyUp`, `Any`/`Any+UP`,
                // `[[*]]`, hotkeys) + continuous `HeldMovement` repeat fallback + focus-loss release.
                let window_focused = ctx.input(|i| i.focused);
                if !self.connected || !window_focused || ctx.wants_keyboard_input() {
                    self.release_all_keys(&mut actions);
                    self.last_modifiers = (false, false, false);
                } else {
                    let (key_events, cur_mods) = ctx.input(|i| {
                        let evs: Vec<(Key, bool, bool, egui::Modifiers)> = i
                            .events
                            .iter()
                            .filter_map(|ev| match ev {
                                egui::Event::Key {
                                    key,
                                    pressed,
                                    repeat,
                                    modifiers,
                                    ..
                                } => Some((*key, *pressed, *repeat, *modifiers)),
                                _ => None,
                            })
                            .collect();
                        (evs, (i.modifiers.alt, i.modifiers.ctrl, i.modifiers.shift))
                    });

                    // Synthesize standalone Shift/Ctrl/Alt transitions (needed for SS13 Shift-examine & Ctrl-pull).
                    let prev_mods = self.last_modifiers;
                    for (name, was, now) in [
                        ("Alt", prev_mods.0, cur_mods.0),
                        ("Ctrl", prev_mods.1, cur_mods.1),
                        ("Shift", prev_mods.2, cur_mods.2),
                    ] {
                        if now && !was {
                            self.handle_key_down(
                                name,
                                cur_mods.0,
                                cur_mods.1,
                                cur_mods.2,
                                now_ms,
                                &mut actions,
                            );
                        } else if !now && was {
                            self.handle_key_up(name, &mut actions);
                        }
                    }
                    self.last_modifiers = cur_mods;

                    for (key, pressed, repeat, mods) in key_events {
                        if key == Key::F3
                            && self.developer_mode
                            && !self.has_macro_or_any("F3")
                        {
                            continue;
                        }
                        if let Some(byond_name) = egui_key_to_byond_name(key) {
                            if pressed {
                                if !repeat {
                                    self.handle_key_down(
                                        byond_name,
                                        mods.alt,
                                        mods.ctrl,
                                        mods.shift,
                                        now_ms,
                                        &mut actions,
                                    );
                                }
                            } else {
                                self.handle_key_up(byond_name, &mut actions);
                            }
                        }
                    }

                    self.tick_held_movement(now_ms, &mut actions);
                    if !self.held_move_keys.is_empty() || !self.macro_repeats.is_empty() {
                        animating = true;
                    }
                }

                // Optional F3 Performance Overlay HUD
                if self.show_perf_hud {
                    self.draw_perf_hud(ui, avail, fps, gpu_info, telemetry);
                }
            });

        // Apply any `.winset` and `.output` mutations emitted by keyboard macros on this frame
        // immediately so Escape / F3 / hotkeys open or toggle floating browse/TGUI windows with
        // zero frame lag.
        for (ctrl, params) in self.pending_webview_winsets.drain(..) {
            webview.apply_winset(&ctrl, &params);
        }
        for (ctrl, text) in self.pending_webview_outputs.drain(..) {
            webview.dispatch_window_js_single(&ctrl, &text);
        }

        // ── Floating `browse()` / TGUI Windows ──
        self.show_browse_windows(ctx, webview, assets, &mut actions);

        // ── Native Floating & Docked `.dmf` Skin Control Windows ──
        for skin_act in self.skin_tree.render_egui(ctx) {
            match skin_act {
                SkinControlAction::Command(text) => {
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::Command { text }));
                }
                SkinControlAction::Verb { verb, arg } => {
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::Cmd { verb, arg }));
                }
                SkinControlAction::Topic(href) => {
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::Topic { href }));
                }
                SkinControlAction::CloseWindow(_)
                | SkinControlAction::TabChanged { .. }
                | SkinControlAction::GridCellClicked { .. } => {}
            }
        }

        // ── Server `prompt` Modal ──
        self.show_prompt_modal(ctx, &mut actions);

        (actions, animating)
    }

    fn show_side_pane(
        &mut self,
        ui: &mut egui::Ui,
        dt: f32,
        assets: &AssetManager,
        webview: &WebViewHost,
        actions: &mut Vec<WorkspaceAction>,
    ) -> bool {
        let colors = ThemeColors::from_visuals(ui.visuals());
        let mut animating = false;

        // Spring-animated segmented tab pill header
        let tab_bar_h = 36.0;
        let (bar_rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), tab_bar_h),
            egui::Sense::hover(),
        );
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(8), colors.bg_card);

        let tabs = [
            (
                SideTab::Chat,
                self.locale.tr("聊天", "Chat"),
                (self.unread_chat_count > 0).then_some(self.unread_chat_count),
            ),
            (
                SideTab::Status,
                self.locale.tr("状态", "Status"),
                Some(self.stat_panels.len()),
            ),
            (
                SideTab::Verbs,
                self.locale.tr("动作", "Verbs"),
                Some(self.verbs.len()),
            ),
        ];
        let seg_w = bar_rect.width() / (tabs.len() as f32);
        let active_idx = tabs
            .iter()
            .position(|(t, _, _)| *t == self.active_tab)
            .unwrap_or(0);
        let target_x = bar_rect.left() + (active_idx as f32) * seg_w + 3.0;
        let target_w = (seg_w - 6.0).max(16.0);
        let (pill_x, pill_w, pill_anim) = self.tab_pill.move_to(target_x, target_w, dt);
        animating |= pill_anim;

        let pill_rect = Rect::from_min_size(
            Pos2::new(pill_x, bar_rect.top() + 3.0),
            Vec2::new(pill_w, bar_rect.height() - 6.0),
        );
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(6), colors.accent_violet);

        for (idx, (tab, label, count)) in tabs.iter().enumerate() {
            let cell = Rect::from_min_size(
                Pos2::new(bar_rect.left() + (idx as f32) * seg_w, bar_rect.top()),
                Vec2::new(seg_w, bar_rect.height()),
            );
            let resp = ui.interact(cell, ui.id().with(("tab", idx)), egui::Sense::click());
            let active = self.active_tab == *tab;
            let fg = if active {
                Color32::WHITE
            } else {
                colors.text_secondary
            };
            let label = ui
                .painter()
                .layout_no_wrap((*label).into(), heading_font(ui, 12.5), fg);
            let counter = count.map(|n| {
                ui.painter().layout_no_wrap(
                    n.to_string(),
                    egui::FontId::proportional(10.5),
                    if *tab == SideTab::Chat {
                        colors.bg_canvas
                    } else {
                        fg
                    },
                )
            });
            let total = label.size().x + counter.as_ref().map_or(0., |g| g.size().x + 14.);
            let x = cell.center().x - total / 2.;
            let label_width = label.size().x;
            ui.painter().galley(
                egui::pos2(x, cell.center().y - label.size().y / 2.),
                label,
                fg,
            );
            if let Some(counter) = counter {
                let badge = Rect::from_center_size(
                    egui::pos2(
                        x + label_width + 10. + counter.size().x / 2.,
                        cell.center().y,
                    ),
                    egui::vec2(counter.size().x + 8., 17.),
                );
                ui.painter().rect_filled(
                    badge,
                    7.,
                    if *tab == SideTab::Chat {
                        colors.status_amber
                    } else if active {
                        Color32::from_white_alpha(32)
                    } else {
                        colors.bg_hover
                    },
                );
                ui.painter()
                    .galley(badge.center() - counter.size() / 2., counter, fg);
            }
            if resp.clicked() {
                self.switch_tab(*tab);
            }
        }

        ui.add_space(8.0);

        match self.active_tab {
            SideTab::Chat => self.show_chat_tab(ui, assets, webview, actions),
            SideTab::Status => self.show_status_tab(ui, actions),
            SideTab::Verbs => self.show_verbs_tab(ui, actions),
        }

        animating
    }

    fn show_chat_tab(
        &mut self,
        ui: &mut egui::Ui,
        assets: &AssetManager,
        webview: &WebViewHost,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        egui::TopBottomPanel::bottom("station-composer")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show_inside(ui, |ui| self.show_composer(ui, actions));
        egui::ScrollArea::vertical()
            .id_salt("station-chat")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                for entry in &self.chat {
                    draw_segments(
                        ui,
                        &entry.segments,
                        &mut self.images,
                        assets,
                        webview,
                        false,
                        self.locale,
                        actions,
                    );
                }
            });
    }

    fn browse_chat_history(&mut self, older: bool) {
        if self.command_history.is_empty() { return; }
        let index = match (self.history_cursor, older) {
            (None, false) => return,
            (None, true) => {
                self.history_draft = std::mem::take(&mut self.command_input);
                self.command_history.len() - 1
            }
            (Some(index), true) => index.saturating_sub(1),
            (Some(index), false) => index + 1,
        };
        if let Some(line) = self.command_history.get(index) {
            self.history_cursor = Some(index);
            self.command_input.clone_from(line);
        } else {
            self.history_cursor = None;
            self.command_input = std::mem::take(&mut self.history_draft);
        }
    }

    fn show_composer(&mut self, ui: &mut egui::Ui, actions: &mut Vec<WorkspaceAction>) {
        let colors = ThemeColors::from_visuals(ui.visuals());
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (label, prefix) in [
                (self.locale.tr("说话", "Say"), "say"),
                (self.locale.tr("动作", "Me"), "me"),
                ("OOC", "ooc"),
                (self.locale.tr("耳语", "Whisper"), "whisper"),
            ] {
                let channel_draft = self
                    .command_input
                    .trim_start()
                    .split_once(char::is_whitespace)
                    .filter(|(s, _)| {
                        ["say", "me", "ooc", "whisper"]
                            .iter()
                            .any(|ch| s.eq_ignore_ascii_case(ch))
                    });
                let selected = channel_draft
                    .map_or(self.active_chat_channel.as_str(), |(s, _)| s)
                    .eq_ignore_ascii_case(prefix);
                let mut button = egui::Button::new(
                    egui::RichText::new(label)
                        .font(heading_font(ui, 12.0))
                        .color(if selected {
                            Color32::WHITE
                        } else {
                            colors.text_secondary
                        }),
                )
                .corner_radius(8);
                if selected {
                    button = button.fill(colors.accent_violet);
                }
                if ui.add(button).clicked() {
                    let draft = channel_draft.map_or(self.command_input.as_str(), |(_, s)| s);
                    self.active_chat_channel = prefix.into();
                    self.command_input = format!("{prefix} {draft}");
                    self.history_cursor = None;
                    self.history_draft.clear();
                    ui.memory_mut(|m| m.request_focus(egui::Id::new("station-chat-input")));
                }
            }
        });
        // Bottom command / Say / OOC input bar with ↑/↓ history
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.command_input)
                    .id(egui::Id::new("station-chat-input"))
                    .desired_width((ui.available_width() - 76.0).max(48.0))
                    .hint_text(
                        self.locale
                            .tr("说话 / OOC / 输入命令...", "Say / OOC / command..."),
                    ),
            );
            if edit.changed() {
                self.history_cursor = None;
                self.history_draft.clear();
            } else if edit.has_focus() && ui.input(|i| i.modifiers.is_none()) {
                if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
                    self.browse_chat_history(true);
                } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                    self.browse_chat_history(false);
                }
            }
            let submit = (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                || ui.button(self.locale.tr("发送", "Send")).clicked();
            if submit {
                let line = self.command_input.trim().to_string();
                if !line.is_empty() {
                    self.command_history.push(line.clone());
                    if self.command_history.len() > 64 {
                        self.command_history.remove(0);
                    }
                    self.history_cursor = None;
                    self.history_draft.clear();
                    self.command_input.clear();
                    dispatch_command_line(&line, &self.verbs, &self.active_chat_channel, actions);
                }
                edit.request_focus();
            }
        });
    }

    fn show_status_tab(&mut self, ui: &mut egui::Ui, actions: &mut Vec<WorkspaceAction>) {
        let colors = ThemeColors::from_visuals(ui.visuals());
        if self.stat_panels.is_empty() {
            ui.label(
                egui::RichText::new(self.locale.tr(
                    "服务器暂无活动状态面板。",
                    "No active stat panels from server.",
                ))
                .color(colors.text_muted),
            );
            return;
        }
        self.active_stat_panel = self.active_stat_panel.min(self.stat_panels.len() - 1);
        ui.horizontal_wrapped(|ui| {
            for (idx, panel) in self.stat_panels.iter().enumerate() {
                let active = idx == self.active_stat_panel;
                if ui.selectable_label(active, &panel.name).clicked() {
                    self.active_stat_panel = idx;
                    actions.push(WorkspaceAction::SendPacket(ClientPacket::StatPanel {
                        name: panel.name.clone(),
                    }));
                }
            }
        });
        ui.separator();
        if let Some(panel) = self.stat_panels.get(self.active_stat_panel) {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (n, (k, v, id)) in panel.lines.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(if n % 2 == 0 {
                            colors.bg_card
                        } else {
                            colors.bg_elevated
                        })
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .corner_radius(4)
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                let width = ui.available_width();
                                if !k.is_empty() {
                                    ui.allocate_ui(egui::vec2(width * 0.38, 0.), |ui| {
                                        ui.label(
                                            egui::RichText::new(k)
                                                .font(heading_font(ui, 12.))
                                                .color(colors.text_secondary),
                                        );
                                    });
                                }
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());
                                    if let Some(id) = id {
                                        if ui.link(v).clicked() {
                                            actions.push(WorkspaceAction::SendPacket(
                                                ClientPacket::StatClick { id: *id },
                                            ));
                                        }
                                    } else {
                                        ui.label(v);
                                    }
                                });
                            });
                        });
                }
            });
        }
    }

    fn show_verbs_tab(&mut self, ui: &mut egui::Ui, actions: &mut Vec<WorkspaceAction>) {
        let colors = ThemeColors::from_visuals(ui.visuals());
        ui.horizontal(|ui| {
            super::draw_icon(ui, 16., VectorIcon::Search, colors.text_muted);
            ui.add(
                egui::TextEdit::singleline(&mut self.verb_filter)
                    .desired_width((ui.available_width() - 32.).max(60.))
                    .hint_text(
                        self.locale
                            .tr("搜索动作或分类...", "Search verbs or categories..."),
                    ),
            );
            if icon_chip(ui, VectorIcon::Close, "", false)
                .on_hover_text(self.locale.tr("清除搜索", "Clear search"))
                .clicked()
            {
                self.verb_filter.clear();
            }
        });
        let mut groups: Vec<_> = verb_groups(&self.verbs, &self.verb_categories, &self.verb_filter)
            .into_iter()
            .collect();
        groups.sort_by_cached_key(|(name, _)| (verb_category_rank(name), name.to_lowercase()));
        let collapse_admin = self.verb_filter.is_empty()
            && groups
                .iter()
                .filter(|(category, _)| verb_category_rank(category) == ADMIN_RANK)
                .map(|(_, verbs)| verbs.len())
                .sum::<usize>()
                > 15;
        egui::ScrollArea::vertical()
            .id_salt("station-verbs")
            .show(ui, |ui| {
                if groups.is_empty() {
                    ui.weak(if self.verbs.is_empty() {
                        self.locale.tr("暂无可用动作", "No available verbs")
                    } else {
                        self.locale.tr("无匹配动作", "No matching verbs")
                    });
                }
                for (category, verbs) in groups {
                    let mut state =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            ui.make_persistent_id((
                                category,
                                self.verb_filter.is_empty(),
                                collapse_admin,
                            )),
                            !collapse_admin || verb_category_rank(category) != ADMIN_RANK,
                        );
                    let mut toggle = false;
                    if !self.verb_filter.is_empty() {
                        state.set_open(true);
                    }
                    let mut header = state.show_header(ui, |ui| {
                        toggle = ui
                            .add(
                                egui::Label::new(
                                    egui::RichText::new(category).font(heading_font(ui, 13.)),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .clicked();
                        telemetry_pill(ui, &verbs.len().to_string(), colors.text_secondary);
                    });
                    if toggle {
                        header.toggle();
                    }
                    header.body_unindented(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            for verb in verbs {
                                if ui
                                    .add(
                                        egui::Button::new(verb)
                                            .corner_radius(10)
                                            .fill(colors.bg_card),
                                    )
                                    .clicked()
                                {
                                    actions.push(WorkspaceAction::SendPacket(ClientPacket::Cmd {
                                        verb: verb.to_string(),
                                        arg: String::new(),
                                    }));
                                }
                            }
                        });
                    });
                }
            });
    }

    fn draw_perf_hud(
        &self,
        ui: &mut egui::Ui,
        avail: Rect,
        fps: f32,
        gpu_info: &GpuBackendInfo,
        telemetry: &RenderTelemetry,
    ) {
        let colors = ThemeColors::from_visuals(ui.visuals());
        let ratio = if self.total_wire_bytes > 0 {
            self.total_inflated_bytes as f64 / self.total_wire_bytes as f64
        } else {
            1.0
        };
        let rect = Rect::from_min_size(avail.min + egui::vec2(14., 14.), egui::vec2(234., 138.));
        let p = ui.painter_at(avail);
        p.rect_filled(rect, 12., colors.bg_elevated.gamma_multiply(0.96));
        p.rect_stroke(
            rect,
            12.,
            colors.border_subtle_stroke(),
            egui::StrokeKind::Inside,
        );
        p.text(
            rect.min + egui::vec2(13., 10.),
            egui::Align2::LEFT_TOP,
            self.locale.tr("帧率遥测", "Frame performance"),
            heading_font(ui, 14.),
            colors.text_primary,
        );
        p.text(
            rect.right_top() + egui::vec2(-12., 10.),
            egui::Align2::RIGHT_TOP,
            &gpu_info.backend,
            heading_font(ui, 12.),
            colors.accent_lavender,
        );
        for (i, (key, value)) in [
            (
                self.locale.tr("帧率", "Frame rate"),
                format!("{fps:.0} FPS"),
            ),
            (
                self.locale.tr("延迟", "Round trip"),
                format_rtt_ms(self.rtt_ms),
            ),
            (
                self.locale.tr("绘制 / 精灵", "Draws / sprites"),
                format!("{} / {}", telemetry.draw_calls, telemetry.sprite_instances),
            ),
            (
                self.locale.tr("图层 / 贴图", "Planes / textures"),
                format!(
                    "{} / {}",
                    telemetry.active_planes, telemetry.uploaded_textures
                ),
            ),
            (
                self.locale.tr("压缩率", "Compression"),
                format!("{ratio:.2}× · {} KB", self.total_wire_bytes / 1024),
            ),
        ]
        .iter()
        .enumerate()
        {
            let y = rect.top() + 40. + i as f32 * 19.;
            p.text(
                egui::pos2(rect.left() + 13., y),
                egui::Align2::LEFT_CENTER,
                key,
                egui::FontId::proportional(11.5),
                colors.text_muted,
            );
            p.text(
                egui::pos2(rect.right() - 13., y),
                egui::Align2::RIGHT_CENTER,
                value,
                heading_font(ui, 12.),
                colors.text_primary,
            );
        }
    }

    fn modal_stage_rect(&self, ctx: &egui::Context) -> (Rect, bool) {
        let screen = ctx.screen_rect();
        if let Some(stage) = self
            .last_stage_rect
            .filter(|r| r.width() > 64.0 && r.height() > 64.0)
        {
            (stage, true)
        } else {
            (screen, false)
        }
    }

    pub(crate) fn show_browse_windows(
        &mut self,
        ctx: &egui::Context,
        webview: &mut WebViewHost,
        assets: &AssetManager,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let colors = ThemeColors::for_ctx(ctx);
        let screen_rect = ctx.screen_rect();
        let (stage_rect, has_stage) = self.modal_stage_rect(ctx);
        let outer_cap = if has_stage {
            (stage_rect.size() - egui::vec2(24.0, 24.0))
                .max(egui::vec2(160.0, 100.0))
                .min(stage_rect.size())
        } else {
            screen_rect.size() * 0.88
        };
        for id in webview.visible_window_ids() {
            if webview.is_window_hosted_natively(&id) {
                continue;
            }
            let Some(win) = webview.get(&id) else {
                continue;
            };
            let key = id.to_ascii_lowercase();
            let lobby = ["title_browser", "lobby", "escape_menu"]
                .iter()
                .any(|s| key.contains(s));
            let escape = key.contains("escape_menu")
                || win
                    .tgui_interface
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("EscapeMenu"));
            let tgui = win.is_tgui || escape || win.tgui_interface.is_some();
            let title = win
                .tgui_title
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if escape {
                        self.locale.tr("空间站菜单", "Station menu")
                    } else {
                        &win.title
                    }
                });
            let mut open = true;
            let mut window = egui::Window::new(sanitize_ballot_glyphs(title))
                .id(egui::Id::new(("browse_win", &id)))
                .frame(
                    egui::Frame::window(&ctx.style())
                        .fill(colors.bg_elevated)
                        .stroke(colors.border_subtle_stroke())
                        .inner_margin(16)
                        .corner_radius(12),
                );
            let size = if lobby {
                outer_cap.min(egui::vec2(780., 700.))
            } else {
                outer_cap
                    .min(egui::vec2(win.width, win.height))
                    .max(egui::vec2(160., 100.))
            };
            if lobby {
                let pos = egui::pos2(
                    (stage_rect.center().x - size.x * 0.5).clamp(
                        stage_rect.left(),
                        (stage_rect.right() - size.x).max(stage_rect.left()),
                    ),
                    (stage_rect.center().y - size.y * 0.5).clamp(
                        stage_rect.top(),
                        (stage_rect.bottom() - size.y).max(stage_rect.top()),
                    ),
                );
                window = window
                    .title_bar(false)
                    .constrain_to(stage_rect)
                    .fixed_pos(pos)
                    .fixed_size((size - Vec2::splat(34.)).max(Vec2::splat(1.)))
                    .collapsible(false);
            } else {
                // Account for window frame padding (34px) + title bar + pill/separator chrome
                // so tall non-lobby modals (`[manual]`, `PaperSheet`) never exceed `stage_rect.bottom()`.
                let inner_size = egui::vec2((size.x - 34.).max(120.), (size.y - 96.).max(80.));
                let inner_max =
                    egui::vec2((outer_cap.x - 34.).max(120.), (outer_cap.y - 96.).max(80.));
                let default_pos = egui::pos2(
                    (stage_rect.center().x - size.x * 0.5).clamp(
                        stage_rect.left() + 8.,
                        (stage_rect.right() - size.x).max(stage_rect.left()),
                    ),
                    (stage_rect.center().y - size.y * 0.5).clamp(
                        stage_rect.top() + 8.,
                        (stage_rect.bottom() - size.y).max(stage_rect.top()),
                    ),
                );
                window = window
                    .constrain_to(stage_rect)
                    .default_pos(default_pos)
                    .default_size(inner_size)
                    .max_size(inner_max)
                    .resizable(win.can_resize);
            }
            if win.can_close && !lobby {
                window = window.open(&mut open);
            }
            let mut close_lobby = false;
            window.show(ctx, |ui| {
                apply_launcher_visuals(ui);
                if lobby {
                    ui.set_min_size((size - Vec2::splat(34.)).max(Vec2::splat(1.)));
                    ui.horizontal(|ui| {
                        super::draw_icon(ui, 22., VectorIcon::OrbitMark, colors.accent_lavender);
                        ui.label(
                            egui::RichText::new(sanitize_ballot_glyphs(if tgui {
                                title
                            } else {
                                &self.server_title
                            }))
                            .font(heading_font(ui, 18.)),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if win.can_close {
                                close_lobby = icon_chip(ui, VectorIcon::Close, "", false)
                                    .on_hover_text(self.locale.tr("关闭", "Close"))
                                    .clicked();
                            }
                            telemetry_pill(
                                ui,
                                if tgui {
                                    win.tgui_interface.as_deref().unwrap_or("TGUI")
                                } else {
                                    self.locale.tr("大厅", "Lobby")
                                },
                                colors.accent_lavender,
                            );
                        });
                    });
                } else {
                    telemetry_pill(
                        ui,
                        if tgui {
                            win.tgui_interface.as_deref().unwrap_or("TGUI")
                        } else {
                            self.locale.tr("空间站浏览器", "Station browser")
                        },
                        colors.accent_lavender,
                    );
                }
                ui.separator();
                if tgui {
                    egui::ScrollArea::vertical()
                        .id_salt(("tgui_fallback", &id))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            close_lobby |=
                                draw_tgui_fallback(ui, self.locale, win, escape, actions);
                            ui.add_space(12.0);
                        });
                } else {
                    if self
                        .browse_documents
                        .peek(&id)
                        .is_none_or(|(source, _)| source != &win.html)
                    {
                        self.browse_documents
                            .put(id.clone(), (win.html.clone(), browse_document(win, lobby)));
                    }
                    let (_, segments) = self.browse_documents.get(&id).unwrap();
                    egui::ScrollArea::vertical()
                        .id_salt(("browse_scroll", &id))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            draw_segments(
                                ui,
                                segments,
                                &mut self.images,
                                assets,
                                webview,
                                true,
                                self.locale,
                                actions,
                            );
                            ui.add_space(12.0);
                        });
                }
            });
            if !open || close_lobby {
                self.skin_tree.sync_browse_visibility(&id, "false");
                // The host queues the on-close command or TGUI close Topic for dispatch.
                webview.close_window(&id);
            }
        }
    }

    fn show_prompt_modal(&mut self, ctx: &egui::Context, actions: &mut Vec<WorkspaceAction>) {
        let Some(prompt) = self.pending_prompt.clone() else {
            return;
        };
        let mut finished = false;
        let colors = ThemeColors::for_ctx(ctx);
        let (stage_rect, _) = self.modal_stage_rect(ctx);
        let prompt_w = 400.0_f32.min((stage_rect.width() - 24.0).max(200.0));
        let anchor_offset = stage_rect.center() - ctx.screen_rect().center();
        egui::Window::new(&prompt.title)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(colors.bg_elevated)
                    .stroke(colors.border_subtle_stroke())
                    .inner_margin(18),
            )
            .constrain_to(stage_rect)
            .anchor(egui::Align2::CENTER_CENTER, anchor_offset)
            .collapsible(false)
            .resizable(false)
            .default_width(prompt_w)
            .max_width(prompt_w)
            .show(ctx, |ui| {
                apply_launcher_visuals(ui);
                ui.label(egui::RichText::new(&prompt.message).font(heading_font(ui, 15.)));
                ui.add_space(10.0);
                if !prompt.choices.is_empty() {
                    let compact = (2..=3).contains(&prompt.choices.len())
                        && prompt.choices.iter().enumerate().all(|(i, choice)| {
                            prompt.labels.get(i).unwrap_or(choice).chars().count() <= 16
                        });
                    let default_index = prompt
                        .choices
                        .iter()
                        .position(|choice| Some(choice) == prompt.default.as_ref())
                        .unwrap_or(0);
                    let draw_choices = |ui: &mut egui::Ui| {
                        for (i, choice) in prompt.choices.iter().enumerate() {
                            let label = prompt.labels.get(i).unwrap_or(choice);
                            let primary = compact && i == default_index;
                            let label = egui::RichText::new(sanitize_ballot_glyphs(label))
                                .font(heading_font(ui, 13.0))
                                .color(if primary {
                                    Color32::WHITE
                                } else {
                                    colors.text_primary
                                });
                            let button = egui::Button::new(label)
                                .wrap()
                                .fill(if primary {
                                    colors.accent_violet
                                } else {
                                    colors.bg_card
                                })
                                .stroke(colors.border_subtle_stroke());
                            let response = if compact {
                                let width = (ui.max_rect().width()
                                    - ui.spacing().item_spacing.x
                                        * (prompt.choices.len() - 1) as f32)
                                    / prompt.choices.len() as f32;
                                ui.add_sized([width, 32.0], button)
                            } else {
                                ui.add(button)
                            };
                            if response.clicked() {
                                actions.push(WorkspaceAction::SendPacket(
                                    ClientPacket::PromptReply {
                                        id: prompt.id,
                                        value: Some(choice.clone()),
                                    },
                                ));
                                finished = true;
                            }
                        }
                    };
                    if compact {
                        ui.horizontal(draw_choices);
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(240.0)
                            .show(ui, draw_choices);
                    }
                } else if matches!(prompt.kind.as_str(), "file" | "sound" | "icon") {
                    ui.label(
                        egui::RichText::new(self.locale.tr(
                            "当前回退界面暂不支持文件上传，请取消或使用完整 WebView / 网页客户端。",
                            "File uploads are not supported in the fallback UI. Cancel or use the WebView / web client.",
                        ))
                        .color(colors.text_secondary),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let label = if prompt.cancelable {
                            self.locale.tr("取消", "Cancel")
                        } else {
                            self.locale.tr("关闭", "Close")
                        };
                        if ui.button(label).clicked() {
                            if prompt.cancelable {
                                actions.push(WorkspaceAction::SendPacket(
                                    ClientPacket::PromptReply {
                                        id: prompt.id,
                                        value: None,
                                    },
                                ));
                            }
                            finished = true;
                        }
                    });
                } else if prompt.kind == "color" {
                    let parsed_rgb = parse_prompt_hex_color(&self.prompt_text_input);
                    let mut rgb = parsed_rgb.unwrap_or([255, 255, 255]);
                    ui.horizontal(|ui| {
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            self.prompt_text_input =
                                format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut self.prompt_text_input)
                                .hint_text("#rrggbb")
                                .desired_width(f32::INFINITY),
                        );
                    });
                    let normalized = normalize_prompt_hex_color(&self.prompt_text_input);
                    if normalized.is_none() {
                        ui.label(
                            egui::RichText::new(self.locale.tr(
                                "请输入有效的十六进制颜色（例如 #ff8800 或 #f80）。",
                                "Enter a valid hex color (e.g. #ff8800 or #f80).",
                            ))
                            .small()
                            .color(colors.text_secondary),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let submit = ui.add_enabled(
                            normalized.is_some(),
                            egui::Button::new(self.locale.tr("提交", "Submit")),
                        );
                        if submit.clicked() {
                            if let Some(hex) = normalized {
                                actions.push(WorkspaceAction::SendPacket(
                                    ClientPacket::PromptReply {
                                        id: prompt.id,
                                        value: Some(hex),
                                    },
                                ));
                                finished = true;
                            }
                        }
                        if prompt.cancelable
                            && ui.button(self.locale.tr("取消", "Cancel")).clicked()
                        {
                            actions.push(WorkspaceAction::SendPacket(ClientPacket::PromptReply {
                                id: prompt.id,
                                value: None,
                            }));
                            finished = true;
                        }
                    });
                } else {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.prompt_text_input)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(self.locale.tr("提交", "Submit")).clicked() {
                            actions.push(WorkspaceAction::SendPacket(ClientPacket::PromptReply {
                                id: prompt.id,
                                value: Some(self.prompt_text_input.clone()),
                            }));
                            finished = true;
                        }
                        if prompt.cancelable
                            && ui.button(self.locale.tr("取消", "Cancel")).clicked()
                        {
                            actions.push(WorkspaceAction::SendPacket(ClientPacket::PromptReply {
                                id: prompt.id,
                                value: None,
                            }));
                            finished = true;
                        }
                    });
                }
            });
        if finished {
            self.pending_prompt = None;
            self.prompt_text_input.clear();
        }
    }
}

fn parse_prompt_hex_color(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.as_bytes() {
        [r, g, b] if hex.bytes().all(|c| c.is_ascii_hexdigit()) => {
            let dup = |c: u8| -> u8 {
                let n = (c as char).to_digit(16).unwrap_or(0) as u8;
                (n << 4) | n
            };
            Some([dup(*r), dup(*g), dup(*b)])
        }
        bytes if bytes.len() == 6 && bytes.iter().all(|c| c.is_ascii_hexdigit()) => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b])
        }
        _ => None,
    }
}

fn normalize_prompt_hex_color(raw: &str) -> Option<String> {
    let [r, g, b] = parse_prompt_hex_color(raw)?;
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

fn browse_document(win: &BrowseWindow, lobby: bool) -> Vec<ChatSegment> {
    let mut segments = parse_chat_segments(&win.html);
    // Some station lobbies advertise server_swap in their link inventory but omit the visible row.
    let is_server_swap = |href: &str| {
        href.split(['?', '&', ';'])
            .any(|part| part == "server_swap=1")
    };
    if lobby && !segments.iter().filter_map(segment_href).any(is_server_swap) {
        if let Some((label, href)) = win
            .extracted_links
            .iter()
            .find(|(_, href)| is_server_swap(href))
        {
            let mut link = crate::ui::chat_html::ChatRun::default();
            link.text = sanitize_ballot_glyphs(label);
            link.href = Some(href.clone());
            segments.push(ChatSegment::Break);
            segments.push(ChatSegment::Text(link));
        }
    }
    segments
}

fn draw_tgui_fallback(
    ui: &mut egui::Ui,
    locale: UiLocale,
    win: &BrowseWindow,
    escape: bool,
    actions: &mut Vec<WorkspaceAction>,
) -> bool {
    use serde_json::Value;
    let mut resume = false;
    let data = win.tgui_data.as_ref();
    if escape {
        ui.heading(locale.tr("空间站菜单", "Station menu"));
        for (label, command) in [
            (locale.tr("继续游戏", "Resume"), ""),
            (locale.tr("OOC 聊天", "OOC"), "OOC"),
            (locale.tr("服务器规则", "Rules"), "Rules"),
            (locale.tr("重新连接", "Reconnect"), ".reconnect"),
            (locale.tr("断开连接", "Quit"), ".quit"),
        ] {
            if ui
                .add_sized([ui.available_width(), 34.], egui::Button::new(label))
                .clicked()
            {
                match command {
                    "" => resume = true,
                    ".quit" => actions.push(WorkspaceAction::Disconnect),
                    text => actions.push(WorkspaceAction::SendPacket(ClientPacket::Command {
                        text: text.into(),
                    })),
                }
            }
        }
        if let Some(data) = data {
            draw_tgui_summary(ui, locale, data);
        }
    } else {
        let departments = data
            .and_then(|d| d.get("departments"))
            .and_then(Value::as_object);
        let jobs = data.and_then(|d| d.get("jobs"));
        let job_interface = win.tgui_interface.as_deref().is_some_and(|s| {
            let name = s.to_ascii_lowercase();
            name.contains("job") || name.contains("late")
        });
        if departments.is_some_and(|d| d.values().any(|dep| dep.get("jobs").is_some()))
            || jobs.is_some()
            || job_interface
        {
            let mut count = 0;
            if let Some(departments) = departments {
                for (name, dept) in departments {
                    if let Some(jobs) = dept.get("jobs") {
                        ui.heading(sanitize_ballot_glyphs(name));
                        count += draw_job_list(ui, locale, &win.id, "select_job", jobs, actions);
                    }
                }
            }
            if let Some(jobs) = jobs {
                count += draw_job_list(ui, locale, &win.id, "join", jobs, actions);
            }
            if count == 0 {
                ui.weak(locale.tr("暂无可选职位", "No jobs available."));
            }
        } else if let Some(spawners) = data
            .and_then(|d| d.get("spawners"))
            .and_then(Value::as_array)
        {
            let colors = ThemeColors::from_visuals(ui.visuals());
            if spawners.is_empty() {
                ui.label(
                    egui::RichText::new(locale.tr("当前暂无可用幽灵重生点", "No ghost spawners available."))
                        .color(colors.text_secondary),
                );
            } else {
                for sp in spawners {
                    let name = sp
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Spawner");
                    let desc = sp
                        .get("desc")
                        .or_else(|| sp.get("short_desc"))
                        .or_else(|| sp.get("flavor_text"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let amount = sp.get("amount_left").and_then(Value::as_i64);
                    egui::Frame::NONE
                        .fill(colors.bg_card)
                        .stroke(colors.border_subtle_stroke())
                        .corner_radius(8)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(sanitize_ballot_glyphs(name))
                                        .strong()
                                        .color(colors.text_primary),
                                );
                                if let Some(n) = amount {
                                    ui.label(
                                        egui::RichText::new(format!("×{n}"))
                                            .color(colors.accent_lavender),
                                    );
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button(locale.tr("生成", "Spawn")).clicked() {
                                            let payload = serde_json::json!({"name": name});
                                            if let Ok(href) = crate::agent_api::build_tgui_act_topic(
                                                &win.id,
                                                "spawn",
                                                Some(&payload),
                                            ) {
                                                actions.push(WorkspaceAction::SendPacket(
                                                    ClientPacket::Topic { href },
                                                ));
                                            }
                                        }
                                        if ui.button(locale.tr("观察", "Jump")).clicked() {
                                            let payload = serde_json::json!({"name": name});
                                            if let Ok(href) = crate::agent_api::build_tgui_act_topic(
                                                &win.id,
                                                "jump",
                                                Some(&payload),
                                            ) {
                                                actions.push(WorkspaceAction::SendPacket(
                                                    ClientPacket::Topic { href },
                                                ));
                                            }
                                        }
                                    },
                                );
                            });
                            if !desc.is_empty() {
                                ui.label(
                                    egui::RichText::new(sanitize_ballot_glyphs(desc))
                                        .color(colors.text_secondary),
                                );
                            }
                        });
                }
            }
        } else if (win
            .tgui_interface
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("PaperSheet"))
            || data.and_then(|d| d.get("raw_text_input")).is_some())
            && data.is_some()
        {
            draw_paper_sheet_fallback(ui, locale, data.unwrap());
        } else if let Some(data) = data {
            draw_tgui_summary(ui, locale, data);
        }
    }
    for (label, href) in &win.extracted_links {
        let response = ui.button(sanitize_ballot_glyphs(label));
        link_response(ui, response, href, locale, actions);
    }
    ui.separator();
    ui.weak(locale.tr("完整交互式 TGUI 界面在桌面原生 WebView (WebKitGTK/WebView2) 下自动启用", "Full interactive TGUI activates automatically with native desktop WebView (WebKitGTK/WebView2)."));
    resume
}

fn draw_job_list(
    ui: &mut egui::Ui,
    locale: UiLocale,
    id: &str,
    action: &str,
    jobs: &serde_json::Value,
    actions: &mut Vec<WorkspaceAction>,
) -> usize {
    use serde_json::Value;
    let mut count = 0;
    let mut draw = |key: Option<&str>, job: &Value| {
        // Flat maps may associate a title with a slot count, or a job ID with its display title.
        let scalar_slots = key.and_then(|_| job.as_i64().or_else(|| job.as_str()?.parse().ok()));
        let title = job
            .get("title")
            .and_then(Value::as_str)
            .or_else(|| job.get("name").and_then(Value::as_str))
            .or_else(|| job.as_str().filter(|_| scalar_slots.is_none()))
            .or(key);
        let Some(title) = title.filter(|s| !s.is_empty()) else {
            return;
        };
        let reason = job
            .get("unavailable_reason")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let slots_text = job
            .get("open_slots")
            .and_then(|v| {
                v.as_i64().map(|n| n.to_string()).or_else(|| {
                    v.as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
            })
            .or_else(|| scalar_slots.map(|n| n.to_string()));
        let mut label = sanitize_ballot_glyphs(title);
        if let Some(slots) = slots_text {
            label.push_str(&format!(" · {} {slots}", locale.tr("空位", "Slots")));
        }
        if let Some(reason) = reason {
            label.push_str(&format!(" · {}", sanitize_ballot_glyphs(reason)));
        }
        let button = egui::Button::new(label).min_size(egui::vec2(ui.available_width(), 32.));
        if ui.add_enabled(reason.is_none(), button).clicked() {
            let payload = serde_json::json!({"job": title});
            if let Ok(href) = crate::agent_api::build_tgui_act_topic(id, action, Some(&payload)) {
                actions.push(WorkspaceAction::SendPacket(ClientPacket::Topic { href }));
            }
        }
        count += 1;
    };
    match jobs {
        Value::Array(items) => {
            for job in items {
                draw(None, job);
            }
        }
        Value::Object(items) => {
            for (name, job) in items {
                draw(Some(name), job);
            }
        }
        _ => {}
    }
    count
}

const TGUI_SUMMARY_MAX_NODES: usize = 120;
const TGUI_SUMMARY_MAX_DEPTH: usize = 6;
const TGUI_SUMMARY_MAX_STRING_CHARS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TguiSummaryStats {
    rendered_nodes: usize,
    truncated: bool,
    total_nodes: usize,
}

fn count_tgui_summary_nodes(value: &serde_json::Value) -> usize {
    use serde_json::Value;
    match value {
        Value::Object(fields) => fields
            .values()
            .map(|v| {
                1 + match v {
                    Value::Object(_) | Value::Array(_) => count_tgui_summary_nodes(v),
                    _ => 0,
                }
            })
            .sum(),
        Value::Array(items) => items
            .iter()
            .map(|v| {
                1 + match v {
                    Value::Object(_) | Value::Array(_) => count_tgui_summary_nodes(v),
                    _ => 0,
                }
            })
            .sum(),
        _ => 1,
    }
}

fn draw_tgui_summary(ui: &mut egui::Ui, locale: UiLocale, value: &serde_json::Value) {
    let _ = draw_tgui_summary_capped(ui, locale, value, TGUI_SUMMARY_MAX_NODES);
}

fn draw_tgui_summary_capped(
    ui: &mut egui::Ui,
    locale: UiLocale,
    value: &serde_json::Value,
    max_nodes: usize,
) -> TguiSummaryStats {
    let colors = ThemeColors::from_visuals(ui.visuals());
    let mut rendered = 0usize;
    let mut truncated = false;
    draw_tgui_summary_node(
        ui,
        locale,
        &colors,
        value,
        0,
        max_nodes,
        &mut rendered,
        &mut truncated,
    );
    let total_nodes = if truncated {
        let total = count_tgui_summary_nodes(value).max(rendered);
        let footer = match locale {
            UiLocale::ZhHans | UiLocale::ZhHant => {
                format!("… (共 {total} 项，桌面原生 WebView 下完整展示)")
            }
            _ => {
                format!("… ({total} items total; full view in native desktop WebView)")
            }
        };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(footer).color(colors.text_secondary));
        total
    } else {
        rendered
    };
    TguiSummaryStats {
        rendered_nodes: rendered,
        truncated,
        total_nodes,
    }
}

fn draw_tgui_summary_leaf(
    ui: &mut egui::Ui,
    locale: UiLocale,
    colors: &ThemeColors,
    value: &serde_json::Value,
) {
    use serde_json::Value;
    match value {
        Value::String(text) => {
            if text.len() > 200
                && (text.starts_with("data:")
                    || text
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+/=_-\r\n".contains(&b)))
            {
                ui.label(
                    egui::RichText::new(locale.tr("（已省略资源数据）", "(Asset data omitted)"))
                        .color(colors.text_secondary),
                );
            } else {
                let display_cow: std::borrow::Cow<'_, str> =
                    if text.chars().nth(TGUI_SUMMARY_MAX_STRING_CHARS).is_some() {
                        std::borrow::Cow::Owned(crate::agent_api::truncate_utf8(
                            text,
                            TGUI_SUMMARY_MAX_STRING_CHARS,
                        ))
                    } else {
                        std::borrow::Cow::Borrowed(text.as_str())
                    };
                if contains_basic_html_tag(&display_cow) {
                    draw_basic_html_text(ui, &display_cow, false, None);
                } else {
                    ui.label(
                        egui::RichText::new(sanitize_ballot_glyphs(&display_cow))
                            .color(colors.text_primary),
                    );
                }
            }
        }
        Value::Null => {
            ui.label(egui::RichText::new("—").color(colors.text_secondary));
        }
        _ => {
            ui.label(egui::RichText::new(value.to_string()).color(colors.text_primary));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tgui_summary_node(
    ui: &mut egui::Ui,
    locale: UiLocale,
    colors: &ThemeColors,
    value: &serde_json::Value,
    depth: usize,
    max_nodes: usize,
    rendered: &mut usize,
    truncated: &mut bool,
) {
    use serde_json::Value;
    match value {
        Value::Object(fields) => {
            if depth >= TGUI_SUMMARY_MAX_DEPTH {
                if !fields.is_empty() {
                    *truncated = true;
                    ui.label(egui::RichText::new("…").color(colors.text_secondary));
                }
                return;
            }
            for (key, field_val) in fields {
                if *rendered >= max_nodes {
                    *truncated = true;
                    return;
                }
                *rendered += 1;
                egui::Frame::NONE
                    .fill(colors.bg_card)
                    .stroke(colors.border_subtle_stroke())
                    .corner_radius(6)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(sanitize_ballot_glyphs(key))
                                .strong()
                                .color(colors.text_secondary),
                        );
                        match field_val {
                            Value::Object(_) | Value::Array(_) => {
                                draw_tgui_summary_node(
                                    ui,
                                    locale,
                                    colors,
                                    field_val,
                                    depth + 1,
                                    max_nodes,
                                    rendered,
                                    truncated,
                                );
                            }
                            _ => draw_tgui_summary_leaf(ui, locale, colors, field_val),
                        }
                    });
            }
        }
        Value::Array(values) => {
            if depth >= TGUI_SUMMARY_MAX_DEPTH {
                if !values.is_empty() {
                    *truncated = true;
                    ui.label(egui::RichText::new("…").color(colors.text_secondary));
                }
                return;
            }
            for item in values {
                if *rendered >= max_nodes {
                    *truncated = true;
                    return;
                }
                *rendered += 1;
                match item {
                    Value::Object(_) | Value::Array(_) => {
                        draw_tgui_summary_node(
                            ui,
                            locale,
                            colors,
                            item,
                            depth + 1,
                            max_nodes,
                            rendered,
                            truncated,
                        );
                    }
                    _ => draw_tgui_summary_leaf(ui, locale, colors, item),
                }
            }
        }
        _ => {
            if *rendered >= max_nodes {
                *truncated = true;
                return;
            }
            *rendered += 1;
            draw_tgui_summary_leaf(ui, locale, colors, value);
        }
    }
}

fn draw_paper_sheet_fallback(ui: &mut egui::Ui, locale: UiLocale, data: &serde_json::Value) {
    use serde_json::Value;
    let colors = ThemeColors::from_visuals(ui.visuals());
    let mut rendered_any = false;

    if let Some(entries) = data.get("raw_text_input").and_then(Value::as_array) {
        for entry in entries {
            let raw_text = entry
                .get("raw_text")
                .and_then(Value::as_str)
                .or_else(|| entry.as_str())
                .unwrap_or("");
            if raw_text.trim().is_empty() {
                continue;
            }
            let entry_bold = entry.get("bold").and_then(Value::as_bool).unwrap_or(false);
            let entry_color = entry
                .get("color")
                .and_then(Value::as_str)
                .and_then(parse_css_color);
            egui::Frame::NONE
                .fill(colors.bg_card)
                .stroke(colors.border_subtle_stroke())
                .corner_radius(8)
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    draw_basic_html_text(ui, raw_text, entry_bold, entry_color);
                });
            rendered_any = true;
        }
    }

    if let Some(stamps) = data.get("raw_stamp_input").and_then(Value::as_array) {
        let valid_stamps: Vec<&str> = stamps
            .iter()
            .filter_map(|s| {
                s.get("text")
                    .or_else(|| s.get("name"))
                    .or_else(|| s.get("class"))
                    .and_then(Value::as_str)
                    .or_else(|| s.as_str())
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !valid_stamps.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for stamp in valid_stamps {
                    telemetry_pill(ui, &sanitize_ballot_glyphs(stamp), colors.accent_lavender);
                }
            });
            rendered_any = true;
        }
    }

    if !rendered_any {
        ui.label(
            egui::RichText::new(locale.tr("（空白纸张）", "(Blank sheet)"))
                .color(colors.text_secondary),
        );
    }
}

fn contains_basic_html_tag(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            if j < bytes.len() && bytes[j] == b'/' {
                j += 1;
            }
            let name_start = j;
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if j > name_start && j < bytes.len() {
                let next = bytes[j];
                if matches!(next, b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r')
                    && text[j..].contains('>')
                {
                    let name = text[name_start..j].to_ascii_lowercase();
                    if matches!(
                        name.as_str(),
                        "b" | "strong"
                            | "i"
                            | "em"
                            | "u"
                            | "s"
                            | "del"
                            | "strike"
                            | "br"
                            | "hr"
                            | "p"
                            | "div"
                            | "span"
                            | "font"
                            | "center"
                            | "small"
                            | "big"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "li"
                            | "blockquote"
                            | "pre"
                            | "code"
                    ) {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

fn draw_basic_html_text(
    ui: &mut egui::Ui,
    html: &str,
    default_bold: bool,
    default_color: Option<Color32>,
) {
    let dark = ui.visuals().dark_mode;
    let colors = ThemeColors::from_visuals(ui.visuals());
    let segments = parse_chat_segments(html);
    let max_w = ui.available_width().max(80.0);

    let new_job = || {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = max_w;
        job
    };
    let mut job = new_job();
    let default_fmt = egui::TextFormat {
        font_id: if default_bold {
            heading_font(ui, 13.0)
        } else {
            egui::FontId::proportional(13.0)
        },
        color: default_color.unwrap_or(colors.text_primary),
        ..Default::default()
    };

    for seg in segments {
        match seg {
            ChatSegment::Text(run) => {
                let clean = sanitize_ballot_glyphs(&run.text);
                if clean.is_empty() {
                    continue;
                }
                let size = run.size.unwrap_or(13) as f32;
                let bold = run.bold || default_bold;
                let color = if run.color.is_some() || run.semantic.is_some() {
                    run.resolve_color(dark)
                } else {
                    default_color.unwrap_or(colors.text_primary)
                };
                let font_id = if run.monospace {
                    egui::FontId::monospace(size)
                } else if bold {
                    heading_font(ui, size)
                } else {
                    egui::FontId::proportional(size)
                };
                let fmt = egui::TextFormat {
                    font_id,
                    color,
                    background: run.resolve_bg(dark).unwrap_or(Color32::TRANSPARENT),
                    italics: run.italic,
                    underline: if run.underline {
                        Stroke::new(1.0_f32, color)
                    } else {
                        Stroke::NONE
                    },
                    strikethrough: if run.strike {
                        Stroke::new(1.0_f32, color)
                    } else {
                        Stroke::NONE
                    },
                    ..Default::default()
                };
                job.append(&clean, 0.0, fmt);
            }
            ChatSegment::Break => {
                job.append("\n", 0.0, default_fmt.clone());
            }
            ChatSegment::Divider => {
                if !job.is_empty() {
                    ui.label(job);
                    job = new_job();
                }
                ui.separator();
            }
            ChatSegment::Image(img) => {
                if !img.alt.is_empty() {
                    job.append(&sanitize_ballot_glyphs(&img.alt), 0.0, default_fmt.clone());
                }
            }
        }
    }
    if !job.is_empty() {
        ui.label(job);
    }
}

pub fn format_rtt_ms(rtt_ms: Option<f32>) -> String {
    match rtt_ms {
        None => "— ms".into(),
        Some(ms) if ms < 1.0 => "<1 ms".into(),
        Some(ms) => format!("{ms:.0} ms"),
    }
}

fn telemetry_pill(ui: &mut egui::Ui, label: &str, accent: Color32) {
    let colors = ThemeColors::from_visuals(ui.visuals());
    egui::Frame::NONE
        .fill(colors.bg_card)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 70),
        ))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(label)
                    .font(heading_font(ui, 11.5))
                    .size(11.0)
                    .color(accent),
            );
        });
}

fn dispatch_command_line(
    line: &str,
    verbs: &[String],
    channel: &str,
    actions: &mut Vec<WorkspaceAction>,
) {
    if let Some(rest) = line.strip_prefix('.') {
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Command {
            text: rest.to_string(),
        }));
        return;
    }
    let mut parts = line.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();
    if verbs.iter().any(|v| v.eq_ignore_ascii_case(first)) {
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Cmd {
            verb: first.to_string(),
            arg: rest.to_string(),
        }));
    } else if ["ooc", "me", "whisper"].contains(&first.to_ascii_lowercase().as_str()) {
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Cmd {
            verb: first.to_ascii_lowercase(),
            arg: rest.to_string(),
        }));
    } else if first.eq_ignore_ascii_case("say") {
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Cmd {
            verb: "say".to_string(),
            arg: rest.to_string(),
        }));
    } else {
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Cmd {
            verb: channel.to_string(),
            arg: line.to_string(),
        }));
    }
}

/// Map `egui::Key` to canonical BYOND macro key names (port of `client/src/input.ts::byondKeyName`).
pub fn egui_key_to_byond_name(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::ArrowUp => "North",
        Key::ArrowDown => "South",
        Key::ArrowLeft => "West",
        Key::ArrowRight => "East",
        Key::Enter => "Return",
        Key::Backspace => "Back",
        Key::Escape => "Escape",
        Key::Tab => "Tab",
        Key::Space => "Space",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Home => "Northwest",
        Key::End => "Southwest",
        Key::PageUp => "Northeast",
        Key::PageDown => "Southeast",
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::Minus => "-",
        Key::Equals => "=",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Semicolon => ";",
        Key::Quote => "'",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Backtick => "`",
        _ => return None,
    })
}

fn byond_key_to_move_dir(byond_key: &str) -> Option<u8> {
    match byond_key.to_ascii_uppercase().as_str() {
        "W" | "NORTH" => Some(1),
        "S" | "SOUTH" => Some(2),
        "D" | "EAST" => Some(4),
        "A" | "WEST" => Some(8),
        _ => None,
    }
}

fn strip_outer_quotes(s: &str) -> &str {
    let t = s.trim();
    if t.len() >= 2
        && matches!(t.as_bytes()[0], b'"' | b'\'')
        && t.as_bytes().first() == t.as_bytes().last()
    {
        t[1..t.len() - 1].trim()
    } else {
        t
    }
}

fn find_unquoted_char(s: &str, needle: char) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch as u32 == u32::from(q) {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch as u8);
            continue;
        }
        if ch == needle {
            return Some(idx);
        }
    }
    None
}

fn split_unquoted_semicolons(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch as u32 == u32::from(q) {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch as u8);
            continue;
        }
        if ch == ';' {
            out.push(&s[start..idx]);
            start = idx + 1;
        }
    }
    if start <= s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Split the `true_branch : false_branch` body of a BYOND `.winset` ternary without confusing
/// BYOND type selectors such as `:map.right-click=true` for the ternary `:` separator.
fn split_winset_ternary_branches(branches: &str) -> (&str, Option<&str>) {
    let bytes = branches.as_bytes();
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut saw_eq_since_stmt = false;
    for (idx, ch) in branches.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch as u32 == u32::from(q) {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch as u8);
            continue;
        }
        if ch == ';' {
            saw_eq_since_stmt = false;
            continue;
        }
        if ch == '=' {
            saw_eq_since_stmt = true;
            continue;
        }
        if ch == ':' {
            // A `:` at the start of an assignment (before any `=`, immediately at start or after
            // whitespace/`;`) followed by a BYOND control type (`:map.`, `:output.`, etc.) is a
            // BYOND type selector, not the ternary else-delimiter!
            let prev_is_delim = idx == 0 || matches!(bytes[idx - 1], b' ' | b'\t' | b';');
            let rest = &branches[idx + 1..];
            let starts_type_selector = prev_is_delim
                && !saw_eq_since_stmt
                && rest.split_once('.').is_some_and(|(ty, _)| {
                    matches!(
                        ty.to_ascii_lowercase().as_str(),
                        "map"
                            | "output"
                            | "browser"
                            | "input"
                            | "info"
                            | "grid"
                            | "button"
                            | "label"
                            | "tab"
                            | "bar"
                            | "child"
                            | "main"
                            | "pane"
                    )
                });
            if starts_type_selector {
                continue;
            }
            return (&branches[..idx], Some(&branches[idx + 1..]));
        }
    }
    (branches, None)
}

/// Normalize leading `:map.` selector to `map.` when forwarding macro `.winset` mutations to the
/// WebView shell (`native-shell.ts::isMainMap`), preserving all other controls verbatim.
fn normalize_webview_map_selector(stmt: &str) -> String {
    if stmt.len() >= 5 && stmt[..5].eq_ignore_ascii_case(":map.") {
        format!("map.{}", &stmt[5..])
    } else {
        stmt.to_string()
    }
}

/// Split the remainder after `.output` into `(target, msg)` matching
/// `client/src/main.ts::runCommand` (`/^\.output\s+(\S+)(?:\s+(.*))?$/i`).
fn parse_macro_output_args(rest: &str) -> Option<(&str, &str)> {
    let rest = rest.trim_start();
    if rest.is_empty() {
        return None;
    }
    match rest.find(char::is_whitespace) {
        Some(idx) => Some((&rest[..idx], rest[idx..].trim_start())),
        None => Some((rest, "")),
    }
}

/// Split a `.dmf` / `winset` macro command into executable lines (port of `client/src/skin.ts::skinCommandLines`).
fn split_skin_command_lines(command: &str) -> Vec<String> {
    let trimmed = command.trim();
    let unescaped = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        unescape_skin_text(&trimmed[1..trimmed.len() - 1])
    } else {
        trimmed
            .replace("\\r\\n", "\n")
            .replace("\\n", "\n")
            .replace("\\r", "\n")
    };
    unescaped
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

fn unescape_skin_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                match n {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            } else {
                out.push('\\');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Decode `browseroutput:update` TGUI chat JSON payloads (`chat/message`, `chat/messages`, `output`),
/// applying `normalizeTguiChatMessage` (port of `client/src/browse.ts:125-135`).
pub fn decode_tgui_chat_messages(raw: &str) -> Vec<String> {
    let decoded = decode_callback_json(raw);
    let normalized = normalize_tgui_chat_message(&decoded);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&normalized) else {
        return Vec::new();
    };
    let Some(msg_type) = val.get("type").and_then(serde_json::Value::as_str) else {
        return Vec::new();
    };
    let Some(payload) = val.get("payload") else {
        return Vec::new();
    };
    match msg_type {
        "chat/message" | "output" => extract_html_from_chat_payload(payload)
            .into_iter()
            .collect(),
        "chat/messages" => payload
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(extract_html_from_chat_payload)
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Fix unset first chat sequence number (`{"sequence":,"content":...}` -> `{"sequence":0,"content":...}`).
fn normalize_tgui_chat_message(msg: &str) -> String {
    if !msg.contains("\"chat/message\"") || !msg.contains("sequence") {
        return msg.to_string();
    }
    if let Ok(mut pkt) = serde_json::from_str::<serde_json::Value>(msg) {
        if pkt.get("type").and_then(serde_json::Value::as_str) == Some("chat/message") {
            if let Some(p_str) = pkt.get("payload").and_then(serde_json::Value::as_str) {
                if let Some(fixed) = fix_empty_sequence_json(p_str) {
                    pkt["payload"] = serde_json::Value::String(fixed);
                    return pkt.to_string();
                }
            }
        }
    }
    msg.to_string()
}

fn fix_empty_sequence_json(payload: &str) -> Option<String> {
    let t = payload.trim_start();
    let seq_pos = t.find("\"sequence\"")?;
    let after_seq = &t[seq_pos + "\"sequence\"".len()..];
    let colon_pos = after_seq.find(':')?;
    let after_colon = &after_seq[colon_pos + 1..];
    let trimmed_val = after_colon.trim_start();
    if trimmed_val.starts_with(',') {
        let prefix_len = payload.len() - after_colon.len();
        let mut out = String::with_capacity(payload.len() + 1);
        out.push_str(&payload[..prefix_len]);
        out.push('0');
        out.push_str(after_colon);
        return Some(out);
    }
    None
}

fn extract_html_from_chat_payload(payload: &serde_json::Value) -> Option<String> {
    if let Some(s) = payload.as_str() {
        let fixed = fix_empty_sequence_json(s);
        let candidate = fixed.as_deref().unwrap_or(s);
        if let Ok(inner) = serde_json::from_str::<serde_json::Value>(candidate) {
            return extract_html_from_chat_payload(&inner);
        }
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(obj) = payload.as_object() {
        if let Some(content) = obj.get("content") {
            if let Some(found) = extract_html_from_chat_payload(content) {
                return Some(found);
            }
        }
        for key in ["html", "text", "message"] {
            if let Some(s) = obj.get(key).and_then(serde_json::Value::as_str) {
                let t = s.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

pub(crate) fn append_statbrowser_entries(
    arr: &[serde_json::Value],
    lines: &mut Vec<(String, String, Option<u64>)>,
) {
    for entry in arr {
        if let Some(s) = entry.as_str() {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                lines.push((format!("{}:", k.trim()), v.trim().to_string(), None));
            } else {
                lines.push((String::new(), trimmed.to_string(), None));
            }
        } else if let Some(tuple) = entry.as_array() {
            let first = tuple
                .first()
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let second = tuple
                .get(1)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if first == "same_line" {
                if let Some(last) = lines.last_mut() {
                    if !second.is_empty() {
                        last.1.push_str(second);
                    }
                }
            } else {
                let combined = format!("{first}{second}");
                let trimmed = combined.trim();
                if !trimmed.is_empty() {
                    if let Some((k, v)) = trimmed.split_once(':') {
                        lines.push((format!("{}:", k.trim()), v.trim().to_string(), None));
                    } else {
                        lines.push((String::new(), trimmed.to_string(), None));
                    }
                }
            }
        }
    }
}

fn is_raw_asset_probe_text(trimmed: &str) -> bool {
    if trimmed.contains('<') || trimmed.contains(' ') || trimmed.contains('\n') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.ends_with(".html")
        || lower.ends_with(".htm")
        || lower.ends_with(".js")
        || lower.ends_with(".css")
        || lower.ends_with(".map")
}

fn normalize_chat_dedup_key(html: &str) -> String {
    let runs = parse_chat_html(html);
    let mut s = String::new();
    for r in runs {
        s.push_str(&r.text);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn decode_callback_json(raw: &str) -> std::borrow::Cow<'_, str> {
    let raw = raw.trim();
    if raw.starts_with('{') {
        raw.into()
    } else {
        url_form_decode(raw).into()
    }
}

fn url_form_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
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

#[derive(Clone, Default)]
struct MapTarget {
    id: u64,
    ix: i32,
    iy: i32,
    sl: String,
    mods: egui::Modifiers,
}

enum MousePhase {
    Down,
    Drag,
    Drop,
    Up,
    Click(bool),
    Wheel(Vec2),
}

impl MapTarget {
    fn packet(&self, phase: MousePhase, button: &'static str) -> WorkspaceAction {
        let Self {
            id,
            ix,
            iy,
            ref sl,
            mods,
        } = *self;
        let egui::Modifiers {
            shift, ctrl, alt, ..
        } = mods;
        let sl = sl.clone();
        WorkspaceAction::SendPacket(match phase {
            MousePhase::Down => ClientPacket::MouseDown {
                id,
                ix,
                iy,
                button,
                shift,
                ctrl,
                alt,
                sl,
                control: None,
            },
            MousePhase::Drag => ClientPacket::MouseDrag {
                id,
                ix,
                iy,
                button,
                shift,
                ctrl,
                alt,
                sl,
                control: None,
            },
            MousePhase::Drop => ClientPacket::MouseDrop {
                id,
                ix,
                iy,
                button,
                shift,
                ctrl,
                alt,
                sl,
                control: None,
            },
            MousePhase::Up => ClientPacket::MouseUp {
                id,
                ix,
                iy,
                button,
                shift,
                ctrl,
                alt,
                sl,
                control: None,
            },
            MousePhase::Click(double) => ClientPacket::Click {
                id,
                ix,
                iy,
                button,
                shift,
                ctrl,
                alt,
                sl,
                double,
                control: None,
            },
            MousePhase::Wheel(delta) => {
                let ticks = |v: f32| if v == 0. { 0. } else { 120. * v.signum() };
                ClientPacket::MouseWheel {
                    id,
                    ix,
                    iy,
                    shift,
                    ctrl,
                    alt,
                    sl,
                    dx: ticks(-delta.x),
                    dy: ticks(delta.y),
                    control: None,
                }
            }
        })
    }
}

struct ActiveDrag {
    id: u64,
    name: String,
    layers: Vec<crate::scene::DrawOp>,
    preview: Option<egui::TextureHandle>,
    asset_revision: Option<u64>,
    start_pos: Pos2,
    start_ms: f64,
    is_screen: bool,
    can_preview: bool,
    button: &'static str,
    dragging: bool,
    target: MapTarget,
    last_send: f64,
}

impl WorkspaceState {
    pub fn set_http_origin(&mut self, origin: Option<String>) {
        self.http_origin = origin;
    }
    pub fn set_cache_scope(&mut self, scope: Option<String>) {
        self.cache_scope = scope;
    }
    pub fn set_has_custom_map_cursor(&mut self, active: bool) {
        self.has_custom_map_cursor = active;
    }
    pub fn set_drag_ghost_enabled(&mut self, enabled: bool) {
        self.drag_ghost_enabled = enabled;
    }
    pub fn is_dragging(&self) -> bool {
        self.active_drag.as_ref().is_some_and(|d| d.dragging)
    }
    pub fn active_drag_atom_id(&self) -> Option<u64> {
        self.active_drag
            .as_ref()
            .filter(|d| d.dragging)
            .map(|d| d.id)
    }
    pub fn last_map_rect(&self) -> Option<Rect> {
        self.last_map_rect
    }
    pub fn switch_tab(&mut self, tab: SideTab) {
        self.active_tab = tab;
        if tab == SideTab::Chat {
            self.unread_chat_count = 0;
        }
        if !self.dock_collapse.open {
            self.dock_collapse.set_open(true);
        }
    }
    pub fn toggle_f3(&mut self) -> bool {
        self.show_perf_hud = !self.show_perf_hud;
        self.show_perf_hud
    }
    pub fn top_buttons_summary(&self) -> Vec<(String, String, String)> {
        self.skin_tree
            .top_action_buttons()
            .into_iter()
            .map(|b| (b.id, b.label, b.command))
            .collect()
    }
    pub fn click_top_button(
        &mut self,
        label_or_id: &str,
        webview: &mut WebViewHost,
        actions: &mut Vec<WorkspaceAction>,
    ) -> Option<String> {
        let needle = label_or_id.trim();
        let found =
            self.skin_tree.top_action_buttons().into_iter().find(|b| {
                b.id.eq_ignore_ascii_case(needle) || b.label.eq_ignore_ascii_case(needle)
            })?;
        self.run_station_button(&found.command, webview, actions);
        Some(found.label)
    }

    #[cfg(test)]
    fn begin_drag(
        &mut self,
        pos: Pos2,
        target: MapTarget,
        button: &'static str,
        view: Option<&DecodedView>,
        ops: &[crate::scene::DrawOp],
        actions: &mut Vec<WorkspaceAction>,
    ) {
        self.begin_drag_at(pos, 0.0, target, button, view, ops, actions);
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_drag_at(
        &mut self,
        pos: Pos2,
        start_ms: f64,
        target: MapTarget,
        button: &'static str,
        view: Option<&DecodedView>,
        ops: &[crate::scene::DrawOp],
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let id = target.id;
        let name = view
            .and_then(|v| {
                v.atoms
                    .iter()
                    .find(|a| a.id == id)
                    .map(|a| &a.name)
                    .or_else(|| v.screen.iter().find(|a| a.id == id).map(|a| &a.name))
            })
            .cloned()
            .unwrap_or_default();
        let root_op = ops
            .iter()
            .rev()
            .find(|op| !op.group_anchor && op.hit_id.unwrap_or(op.id) == id);
        let is_screen = root_op.map_or_else(
            || view.is_some_and(|v| v.screen.iter().any(|s| s.id == id)),
            |op| op.screen,
        );
        let hit_mouse_opacity = root_op.map_or(1, |op| op.mouse_opacity);
        let can_preview = button == "left"
            && view.is_some_and(|v| {
                crate::scene::flatten::can_preview_drag(v, id, is_screen, hit_mouse_opacity)
            });
        // The hit-test list already contains the ordered base, underlays and app.o overlays
        // with inherited icon states, directions, pixel offsets, alpha and colour matrices.
        let layers = ops
            .iter()
            .filter(|op| op.id == id && !op.group_anchor && op.alpha > 0. && !op.icon.is_empty())
            .cloned()
            .collect();
        actions.push(target.packet(MousePhase::Down, button));
        self.active_drag = Some(ActiveDrag {
            id,
            name: name.to_string(),
            layers,
            preview: None,
            asset_revision: None,
            start_pos: pos,
            start_ms,
            is_screen,
            can_preview,
            button,
            dragging: false,
            target,
            last_send: f64::NEG_INFINITY,
        });
    }

    fn move_drag(
        &mut self,
        pos: Pos2,
        target: MapTarget,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let Some(d) = &mut self.active_drag else {
            return;
        };
        if !d.dragging && pos.distance(d.start_pos) <= 5. {
            d.target = target;
            return;
        }
        d.dragging = true;
        if target.id != d.target.id || now_ms - d.last_send >= 1000. / 30. {
            actions.push(target.packet(MousePhase::Drag, d.button));
            d.last_send = now_ms;
        }
        d.target = target;
    }

    fn end_drag(&mut self, target: MapTarget, double: bool, actions: &mut Vec<WorkspaceAction>) {
        if let Some(d) = self.active_drag.take() {
            if d.dragging {
                actions.push(target.packet(MousePhase::Drop, d.button));
                actions.push(target.packet(MousePhase::Up, d.button));
            } else {
                // BYOND & Web emit `MouseUp` BEFORE `Click` (and `DblClick`), so SS13's
                // `/client/MouseUp` `COMPONENT_CLIENT_MOUSEUP_INTERCEPT` (`automatic_fire`, etc.)
                // arms `click_intercept_time = world.time` to cancel THIS click rather than
                // leaving it dangling to swallow the player's next rapid click.
                actions.push(target.packet(MousePhase::Up, d.button));
                // BYOND & Web always emit normal `Click` before `DblClick` on the 2nd click;
                // SS13's `/mob/proc/DblClickOn()` is a no-op that relies on `Click` firing first.
                actions.push(target.packet(MousePhase::Click(false), d.button));
                if double {
                    actions.push(target.packet(MousePhase::Click(true), d.button));
                }
            }
        }
    }

    fn cancel_drag(&mut self, actions: &mut Vec<WorkspaceAction>) {
        if let Some(d) = self.active_drag.take() {
            actions.push(d.target.packet(MousePhase::Up, d.button));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn map_pointer(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        rect: Rect,
        camera: &CameraFollow,
        view: Option<&DecodedView>,
        assets: &AssetManager,
        now_ms: f64,
        time_ds: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        if self.pending_prompt.is_some()
            || !ui.input(|i| i.focused)
            || ui.input(|i| i.key_pressed(Key::Escape))
        {
            return;
        }
        let size = camera.logical_view_size();
        let ops = std::cell::OnceCell::new();
        let inside = |pos| {
            rect.contains(pos)
                && ui.ctx().layer_id_at(pos) == Some(resp.layer_id)
                && !ui.memory(|m| m.any_popup_open())
        };
        let target = |pos: Pos2, mods| {
            let x = (pos.x - rect.left()) / rect.width();
            let y = (rect.bottom() - pos.y) / rect.height();
            let point = LogicalVec2::new(x * size.x.get(), y * size.y.get());
            let hit = if inside(pos) {
                hit_test_with_sheet(
                    ops.get_or_init(|| view.map(build_hit_test_ops).unwrap_or_default()),
                    camera,
                    point,
                    now_ms,
                    time_ds,
                    |p| assets.get_hit_sheet_or_request(p),
                )
            } else {
                None
            };
            let (id, ix, iy) = hit.map_or((0, 16, 16), |h| (h.id, h.ix + 1, h.iy + 1));
            MapTarget {
                id,
                ix,
                iy,
                sl: format_click_screen_loc(point),
                mods,
            }
        };
        let (events, mods, hover) = ui.input(|i| {
            (
                i.events.clone(),
                i.modifiers,
                i.pointer.latest_pos().or_else(|| i.pointer.hover_pos()),
            )
        });
        let mut cursor = hover;
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    cursor = Some(pos);
                    let wire = match button {
                        egui::PointerButton::Primary => "left",
                        egui::PointerButton::Secondary => "right",
                        egui::PointerButton::Middle => "middle",
                        _ => continue,
                    };
                    if pressed && self.active_drag.is_none() && inside(pos) {
                        let hit = target(pos, modifiers);
                        // Collect appearance layers only on press, from the same ordered scene as the hit.
                        self.begin_drag_at(
                            pos,
                            now_ms,
                            hit,
                            wire,
                            view,
                            ops.get().map_or(&[][..], Vec::as_slice),
                            actions,
                        );
                    } else if !pressed
                        && self.active_drag.as_ref().is_some_and(|d| d.button == wire)
                    {
                        let hit = target(pos, modifiers);
                        if !self.is_dragging() {
                            self.move_drag(pos, hit.clone(), now_ms, actions);
                        }
                        if !inside(pos) && !self.is_dragging() {
                            self.cancel_drag(actions);
                        } else {
                            self.end_drag(hit, resp.double_clicked_by(button), actions);
                        }
                    }
                }
                egui::Event::PointerMoved(pos) => {
                    cursor = Some(pos);
                    if self.active_drag.is_some() {
                        self.move_drag(pos, target(pos, mods), now_ms, actions);
                    }
                }
                egui::Event::MouseWheel {
                    delta, modifiers, ..
                } => {
                    if let Some(pos) = cursor.filter(|p| inside(*p)) {
                        actions.push(target(pos, modifiers).packet(MousePhase::Wheel(delta), ""));
                    }
                }
                egui::Event::PointerGone => cursor = None,
                _ => {}
            }
        }
        if !self.has_custom_map_cursor && self.drag_ghost_enabled {
            if let (Some(d), Some(pos)) = (self.active_drag.as_mut().filter(|d| d.dragging), cursor)
            {
                let reveal_ready = d.can_preview
                    && (d.is_screen
                        || (pos.distance(d.start_pos)
                            >= crate::scene::flatten::WORLD_DRAG_GHOST_THRESHOLD_PX as f32
                            && (now_ms - d.start_ms)
                                >= crate::scene::flatten::WORLD_DRAG_GHOST_DELAY_MS));
                if reveal_ready {
                    d.paint(ui, pos, assets, time_ds);
                }
            }
        }
    }

    fn station_winset_branch<'a>(&self, params: &'a str, webview: &WebViewHost) -> Option<&'a str> {
        let (test, arms) = params.split_once('?')?;
        let (yes, no) = arms.split_once(':')?;
        let (property, expected) = test.split_once('=')?;
        let (id, key) = property.rsplit_once('.')?;
        fn token(s: &str) -> &str {
            s.trim().trim_matches(['"', '\'']).trim()
        }
        let (id, key, expected) = (token(id), token(key), token(expected));
        let leaf = id.rsplit('.').next().unwrap_or(id);
        let skin = self
            .skin_tree
            .winget_single(id, key)
            .or_else(|| self.skin_tree.winget_single(leaf, key));
        let matches = if key.eq_ignore_ascii_case("is-visible") {
            let is_true = |value: &str| value == "1" || value.eq_ignore_ascii_case("true");
            let matches_id = |window: &String| {
                window.eq_ignore_ascii_case(id) || window.eq_ignore_ascii_case(leaf)
            };
            let visible = if let Some(win) = webview.get(id).or_else(|| webview.get(leaf)) {
                win.visible
            } else if webview.visible_window_ids().iter().any(matches_id) {
                true
            } else if webview.window_ids().iter().any(matches_id) {
                false
            } else {
                skin.as_deref().is_some_and(is_true)
            };
            visible == is_true(expected)
        } else {
            skin.as_deref()
                .is_some_and(|value| value.eq_ignore_ascii_case(expected))
        };
        Some(strip_outer_quotes(if matches { yes } else { no }))
    }

    fn run_station_button(
        &mut self,
        command: &str,
        webview: &mut WebViewHost,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        for line in split_skin_command_lines(command) {
            if let Some((_, params)) = line
                .split_once(char::is_whitespace)
                .filter(|(cmd, _)| cmd.eq_ignore_ascii_case(".winset"))
            {
                let params = strip_outer_quotes(params).replace("\\\"", "\"");
                let branch = self.station_winset_branch(&params, webview);
                let choice = branch.unwrap_or(&params);
                self.handle_winset("", choice);
                if branch.is_some() {
                    for (property, value) in super::skin_controls::parse_winset_params(choice) {
                        if let Some((id, "is-visible")) = property.rsplit_once('.') {
                            if self.skin_tree.get(id).is_none() {
                                self.skin_tree.sync_browse_visibility(id, &value);
                            }
                        }
                    }
                }
                webview.apply_winset("", choice);
            } else if let Some(output) = line.strip_prefix(".output ") {
                let (target, payload) = output.split_once(' ').unwrap_or((output, ""));
                if !webview.dispatch_window_js(target, payload) {
                    self.handle_chat_output(Some(target), payload);
                }
            } else {
                if line.eq_ignore_ascii_case("toggle-stat-panel")
                    || line.eq_ignore_ascii_case("toggle_stat_panel")
                {
                    let tab = if self.dock_collapse.open && self.active_tab == SideTab::Status {
                        SideTab::Chat
                    } else {
                        SideTab::Status
                    };
                    self.switch_tab(tab);
                }
                actions.push(WorkspaceAction::SendPacket(ClientPacket::Command {
                    text: line,
                }));
            }
        }
    }
}

impl ActiveDrag {
    fn paint(&mut self, ui: &egui::Ui, pos: Pos2, assets: &AssetManager, time_ds: f64) {
        let revision = assets.revision();
        if self.asset_revision != Some(revision) {
            self.preview = ghost_texture(ui.ctx(), &self.layers, assets, time_ds);
            self.asset_revision = Some(revision);
        }
        let colors = ThemeColors::from_visuals(ui.visuals());
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            "station-drag-preview".into(),
        ));
        let frost = if ui.visuals().dark_mode {
            Color32::from_rgba_unmultiplied(245, 240, 232, 68)
        } else {
            Color32::from_white_alpha(200)
        };
        painter.circle_filled(pos, 25., frost);
        painter.circle_stroke(pos, 25., Stroke::new(1.5_f32, colors.accent_lavender));
        if let Some(tex) = &self.preview {
            let size = tex.size_vec2();
            painter.image(
                tex.id(),
                Rect::from_center_size(pos, size * (48. / size.max_elem())),
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::from_white_alpha(220),
            );
        }
        if self.target.id != 0 && self.target.id != self.id {
            for (x, y) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                let corner = pos + egui::vec2(28. * x, 28. * y);
                painter.line_segment(
                    [corner, corner - egui::vec2(6. * x, 0.)],
                    Stroke::new(1.6_f32, colors.accent_lavender),
                );
                painter.line_segment(
                    [corner, corner - egui::vec2(0., 6. * y)],
                    Stroke::new(1.6_f32, colors.accent_lavender),
                );
            }
        }
        if !self.name.is_empty() {
            let galley = painter.layout_no_wrap(
                self.name.chars().take(48).collect(),
                heading_font(ui, 12.),
                colors.text_primary,
            );
            let rect = Rect::from_center_size(
                pos + egui::vec2(0., 40.),
                galley.size() + egui::vec2(16., 6.),
            );
            painter.rect_filled(rect, 7., colors.bg_card.gamma_multiply(0.94));
            painter.galley(rect.min + egui::vec2(8., 3.), galley, colors.text_primary);
        }
    }
}

fn ghost_texture(
    ctx: &egui::Context,
    layers: &[crate::scene::DrawOp],
    assets: &AssetManager,
    time_ds: f64,
) -> Option<egui::TextureHandle> {
    use crate::scene::{apply_color_chain_rgba, parse_color, try_frame_uv_rect};
    use image::Pixel;
    let mut parts = Vec::new();
    let mut bounds = Rect::NOTHING;
    for op in layers {
        let Some(sheet) = assets.get_or_request(&op.icon) else {
            continue;
        };
        let Some((uv, [w, h])) = try_frame_uv_rect(
            &sheet.meta,
            sheet.width,
            sheet.height,
            &op.state,
            op.dir,
            time_ds,
        ) else {
            continue;
        };
        let rect = Rect::from_min_size(
            egui::pos2(op.px.round(), -op.py.round() - h),
            egui::vec2(w, h),
        );
        bounds = bounds.union(rect);
        let matrix = op.colors.iter().filter_map(parse_color).collect::<Vec<_>>();
        parts.push((sheet, uv, rect, matrix, op.alpha));
    }
    if parts.is_empty() || !bounds.is_finite() || bounds.width() > 1024. || bounds.height() > 1024.
    {
        return None;
    }
    let mut canvas = image::RgbaImage::new(bounds.width() as u32, bounds.height() as u32);
    for (sheet, uv, rect, matrix, alpha) in parts {
        let (x0, y0) = (
            (uv[0] * sheet.width as f32).round() as u32,
            (uv[1] * sheet.height as f32).round() as u32,
        );
        let offset = rect.min - bounds.min;
        for y in 0..(rect.height() as u32).min(sheet.height.saturating_sub(y0)) {
            for x in 0..(rect.width() as u32).min(sheet.width.saturating_sub(x0)) {
                let i = (((y0 + y) as usize) * sheet.width as usize + (x0 + x) as usize) * 4;
                let mut px = sheet.rgba.get(i..i + 4)?.try_into().ok()?;
                apply_color_chain_rgba(&mut px, &matrix);
                px[3] = (px[3] as f32 * alpha.clamp(0., 1.)).round() as u8;
                canvas
                    .get_pixel_mut(offset.x as u32 + x, offset.y as u32 + y)
                    .blend(&image::Rgba(px));
            }
        }
    }
    Some(upload_image(ctx, "station-drag", canvas))
}

pub(super) fn heading_font(ui: &egui::Ui, size: f32) -> egui::FontId {
    let font = semibold_font_id(size);
    // Raw egui contexts (including live gameplay QA) may use only bundled fonts.
    if ui.fonts(|f| {
        f.lock()
            .fonts
            .definitions()
            .families
            .contains_key(&font.family)
    }) {
        font
    } else {
        egui::FontId::proportional(size)
    }
}

fn chip_size(ui: &egui::Ui, label: &str) -> Vec2 {
    let width = if label.is_empty() {
        0.
    } else {
        ui.painter()
            .layout_no_wrap(label.into(), heading_font(ui, 12.), Color32::WHITE)
            .size()
            .x
            + 6.
    };
    egui::vec2(28. + width, 27.)
}

pub(super) fn icon_chip(
    ui: &mut egui::Ui,
    icon: VectorIcon,
    label: &str,
    active: bool,
) -> egui::Response {
    let c = ThemeColors::from_visuals(ui.visuals());
    let (rect, r) = ui.allocate_exact_size(chip_size(ui, label), egui::Sense::click());
    let fill = if active {
        c.accent_violet
    } else if r.hovered() {
        c.bg_hover
    } else {
        c.bg_card
    };
    let fg = if active {
        Color32::WHITE
    } else {
        c.text_primary
    };
    ui.painter().rect_filled(rect, 9., fill);
    ui.painter()
        .rect_stroke(rect, 9., c.border_subtle_stroke(), egui::StrokeKind::Inside);
    paint_icon(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(rect.left() + 14., rect.center().y),
            Vec2::splat(15.),
        ),
        icon,
        if active { fg } else { c.accent_lavender },
    );
    if !label.is_empty() {
        ui.painter().text(
            egui::pos2(rect.left() + 25., rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            heading_font(ui, 12.),
            fg,
        );
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn action_chip(ui: &mut egui::Ui, button: &super::skin_controls::SkinActionButton) -> bool {
    let icon = match button.label.to_ascii_lowercase().as_str() {
        "reconnect" => VectorIcon::Refresh,
        "wiki" | "use relay" => VectorIcon::Globe,
        "rules" => VectorIcon::Shield,
        "emotes" => VectorIcon::Sparkles,
        "menu" => VectorIcon::Settings,
        "hotkeys" => VectorIcon::DirectConnect,
        "toggle stat panel" => VectorIcon::SidebarCollapse,
        "ooc" => VectorIcon::User,
        "fullscreen" => VectorIcon::SidebarExpand,
        _ => VectorIcon::ExternalLink,
    };
    icon_chip(ui, icon, &button.label, button.is_checked)
        .on_hover_text(button.tooltip.as_ref().unwrap_or(&button.command))
        .clicked()
}

fn window_chip_label(webview: &WebViewHost, id: &str) -> String {
    webview
        .get(id)
        .map_or(id, |w| &w.title)
        .chars()
        .take(16)
        .collect()
}

fn window_chip(ui: &mut egui::Ui, webview: &mut WebViewHost, id: &str, locale: UiLocale) {
    let title = webview.get(id).map_or(id, |w| &w.title);
    let label = window_chip_label(webview, id);
    let chip = icon_chip(ui, VectorIcon::ExternalLink, &label, true)
        .on_hover_text(format!("{} {title}", locale.tr("切换到", "Focus")));
    ui.painter().circle_filled(
        chip.rect.left_top() + egui::vec2(6., 6.),
        2.5,
        ThemeColors::from_visuals(ui.visuals()).status_online,
    );
    if chip.clicked() {
        webview.focus_window(id);
        ui.close_menu();
    }
}

fn verb_category(verb: &str) -> (&str, &str) {
    if let Some((group, name)) = verb
        .split_once(':')
        .or_else(|| verb.split_once('/'))
        .filter(|(g, n)| !g.trim().is_empty() && !n.trim().is_empty())
    {
        return (group.trim(), name.trim());
    }
    let name = verb.to_lowercase();
    let words = name
        .split(|c: char| !c.is_alphanumeric())
        .collect::<Vec<_>>();
    let contains = |tokens: &[&str]| tokens.iter().any(|t| words.contains(t));
    let group = if contains(&[
        "admin",
        "debug",
        "ban",
        "kick",
        "spawn",
        "vv",
        "investigate",
        "reboot",
    ]) {
        "管理 / Admin"
    } else if contains(&[
        "ghost", "observe", "orbit", "reenter", "deadchat", "possess",
    ]) {
        "幽灵 / Ghost"
    } else if contains(&["ooc", "looc", "ahelp", "mentorhelp", "who", "discord"]) {
        "通讯 / OOC"
    } else if contains(&[
        "me", "emote", "emotes", "dance", "wave", "laugh", "salute", "clap", "scream", "smile",
    ]) {
        "动作 / Emote"
    } else if contains(&[
        "hotkeys",
        "preferences",
        "settings",
        "toggle",
        "ui",
        "fullscreen",
        "wiki",
        "rules",
        "changelog",
        "reconnect",
        "menu",
    ]) {
        "界面 / Client"
    } else if contains(&[
        "say",
        "whisper",
        "examine",
        "look",
        "rest",
        "resist",
        "sleep",
        "pull",
        "point",
        "inventory",
        "character",
        "equip",
        "drop",
    ]) {
        "角色 / IC"
    } else {
        "其他 / General"
    };
    (group, verb)
}

const ADMIN_RANK: usize = 8;

fn verb_category_rank(category: &str) -> usize {
    let name = category
        .rsplit('/')
        .next()
        .unwrap_or(category)
        .trim()
        .to_ascii_lowercase();
    if matches!(name.split('.').next(), Some("admin" | "debug")) {
        return ADMIN_RANK;
    }
    ["ic", "ghost", "ooc", "emote", "object", "client", "general"]
        .iter()
        .position(|&known| known == name)
        .unwrap_or(7)
}

fn verb_groups<'a>(
    verbs: &'a [String],
    categories: &'a HashMap<String, String>,
    filter: &str,
) -> std::collections::BTreeMap<&'a str, Vec<&'a str>> {
    let mut groups = std::collections::BTreeMap::new();
    let q = filter.trim().to_lowercase();
    for raw in verbs {
        let (group, name) = verb_category(raw);
        let group = categories.get(raw).map_or(group, String::as_str);
        if q.is_empty() || name.to_lowercase().contains(&q) || group.to_lowercase().contains(&q) {
            groups.entry(group).or_insert_with(Vec::new).push(name);
        }
    }
    groups
}

fn image_base(origin: Option<&str>, scope: Option<&str>, webview: &WebViewHost) -> String {
    let fallback = webview.effective_base_url();
    let root = origin.map(str::to_owned).or_else(|| {
        let url = url::Url::parse(&fallback).ok()?;
        matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
    });
    match (root, scope.or(webview.cache_scope())) {
        (Some(root), Some(scope)) => format!("{}/cache/{scope}/", root.trim_end_matches('/')),
        (Some(root), None) => format!("{}/", root.trim_end_matches('/')),
        _ => fallback,
    }
}

fn image_url(base: &str, src: &str) -> Option<url::Url> {
    let url = url::Url::parse(src)
        .or_else(|_| url::Url::parse(base)?.join(src))
        .ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

fn base64_image(data: &str) -> Option<Vec<u8>> {
    let (kind, encoded) = data.split_once(',')?;
    if !kind.starts_with("data:image/")
        || !kind.ends_with(";base64")
        || encoded.len() > MAX_IMAGE_BYTES * 2
    {
        return None;
    }
    let mut out = Vec::with_capacity(encoded.len() / 4 * 3);
    let mut buf = [0; 4];
    let mut count = 0;
    let mut padded = false;
    for b in encoded.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if padded {
            return None;
        }
        buf[count] = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => 64,
            _ => return None,
        };
        count += 1;
        if count == 4 {
            let [a, b, c, d] = buf;
            if a >= 64
                || b >= 64
                || (c == 64 && (d != 64 || b & 15 != 0))
                || (d == 64 && c != 64 && c & 3 != 0)
            {
                return None;
            }
            out.push(a << 2 | b >> 4);
            if c != 64 {
                out.push(b << 4 | c >> 2);
            }
            if d != 64 {
                out.push(c << 6 | d);
            }
            padded = d == 64;
            count = 0;
        }
    }
    (count == 0 && !out.is_empty() && out.len() <= MAX_IMAGE_BYTES).then_some(out)
}

fn decode_icon(bytes: &[u8]) -> Option<image::RgbaImage> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let dimensions = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    if u64::from(dimensions.0) * u64::from(dimensions.1) > 8 * 1024 * 1024 {
        return None;
    }
    let mut img = image::load_from_memory(bytes).ok()?;
    if let Some(meta) = crate::scene::parse_dmi_from_png(bytes).filter(|m| !m.states.is_empty()) {
        img = img.crop_imm(
            0,
            0,
            meta.width.min(img.width()),
            meta.height.min(img.height()),
        );
    }
    if img.width() > 192 || img.height() > 192 {
        img = img.resize(192, 192, image::imageops::FilterType::Nearest);
    }
    Some(img.to_rgba8())
}

fn upload_image(ctx: &egui::Context, name: &str, img: image::RgbaImage) -> egui::TextureHandle {
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        ),
        egui::TextureOptions::NEAREST,
    )
}

enum ImageSource {
    Data(String),
    Bytes(Vec<u8>),
    Http(url::Url),
}

impl ImageSource {
    fn load(self, agent: &ureq::Agent) -> Option<image::RgbaImage> {
        use std::io::Read;
        let bytes = match self {
            Self::Data(s) => base64_image(&s)?,
            Self::Bytes(bytes) => bytes,
            Self::Http(url) => {
                let mut bytes = Vec::new();
                agent
                    .get(url.as_str())
                    .call()
                    .ok()?
                    .into_reader()
                    .take(MAX_IMAGE_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
                bytes
            }
        };
        decode_icon(&bytes)
    }
}

struct ImageWorker {
    jobs: mpsc::SyncSender<(String, ImageSource)>,
    results: mpsc::Receiver<(String, Option<image::RgbaImage>)>,
}

impl ImageWorker {
    fn new(ctx: egui::Context) -> Option<Self> {
        let (jobs, rx) = mpsc::sync_channel::<(String, ImageSource)>(16);
        let (tx, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("station-chat-images".into())
            .spawn(move || {
                let agent = ureq::AgentBuilder::new()
                    .timeout(Duration::from_secs(5))
                    .build();
                while let Ok((key, source)) = rx.recv() {
                    if tx.send((key, source.load(&agent))).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self { jobs, results })
    }
}

struct WorkspaceImages {
    base: String,
    textures: LruCache<String, egui::TextureHandle>,
    failed: LruCache<String, Instant>,
    awaiting_sheet: LruCache<String, Instant>,
    pending: std::collections::HashSet<String>,
    worker: Option<ImageWorker>,
}
impl Default for WorkspaceImages {
    fn default() -> Self {
        let capacity = NonZeroUsize::new(128).unwrap();
        Self {
            base: String::new(),
            textures: LruCache::new(capacity),
            failed: LruCache::new(capacity),
            awaiting_sheet: LruCache::new(capacity),
            pending: Default::default(),
            worker: None,
        }
    }
}
impl WorkspaceImages {
    fn set_base(&mut self, base: String) {
        if self.base != base {
            *self = Self {
                base,
                ..Default::default()
            };
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(worker) = &self.worker {
            while let Ok((key, result)) = worker.results.try_recv() {
                self.pending.remove(&key);
                if let Some(img) = result {
                    self.textures
                        .put(key, upload_image(ctx, "station-chat", img));
                } else {
                    self.failed.put(key, Instant::now());
                }
            }
        }
    }
    fn texture(
        &mut self,
        ctx: &egui::Context,
        src: &str,
        assets: &AssetManager,
        webview: &WebViewHost,
    ) -> Option<egui::TextureHandle> {
        if let Some(tex) = self.textures.get(src) {
            return Some(tex.clone());
        }
        if self.pending.contains(src)
            || self.pending.len() >= 17
            || self
                .failed
                .get(src)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return None;
        }
        let path = src.strip_prefix("dmrun://rsc/").unwrap_or(src);
        let source = if src.starts_with("data:image/") {
            ImageSource::Data(src.into())
        } else if src.starts_with("https://") || src.starts_with("http://") {
            ImageSource::Http(image_url(&self.base, src)?)
        } else {
            let response = webview.resolve_custom_protocol(&format!("dmrun://rsc/{path}"));
            if response.status == 200 {
                match std::str::from_utf8(&response.body).ok().map(str::trim) {
                    Some(s) if s.starts_with("data:image/") => ImageSource::Data(s.into()),
                    Some(s) if !s.is_empty() => ImageSource::Http(image_url(&self.base, s)?),
                    _ => ImageSource::Bytes(response.body),
                }
            } else {
                if path.to_ascii_lowercase().ends_with(".dmi") || path.starts_with("icons/") {
                    if let Some(sheet) = assets.get_or_request(path) {
                        // Copy the first cell only. A DMI may contain thousands of frames.
                        let w = sheet.meta.width.min(sheet.width);
                        let h = sheet.meta.height.min(sheet.height);
                        let mut icon = image::RgbaImage::new(w.min(192), h.min(192));
                        for (x, y, pixel) in icon.enumerate_pixels_mut() {
                            let sx = x * w / w.min(192);
                            let sy = y * h / h.min(192);
                            let i = (sy as usize * sheet.width as usize + sx as usize) * 4;
                            *pixel = image::Rgba(sheet.rgba.get(i..i + 4)?.try_into().ok()?);
                        }
                        let tex = upload_image(ctx, "station-dmi", icon);
                        self.textures.put(src.into(), tex.clone());
                        return Some(tex);
                    }
                    // An offline AssetManager has no completion to wait for. Give the
                    // sprite request a head start, then try the scoped HTTP alias.
                    let since = self
                        .awaiting_sheet
                        .get_or_insert(path.to_owned(), Instant::now);
                    if !assets.is_failed(path) && since.elapsed() < Duration::from_millis(250) {
                        ctx.request_repaint_after(Duration::from_millis(250));
                        return None;
                    }
                }
                ImageSource::Http(image_url(&self.base, path)?)
            }
        };
        if self.worker.is_none() {
            self.worker = ImageWorker::new(ctx.clone());
        }
        let worker = self.worker.as_ref()?;
        if worker.jobs.try_send((src.to_string(), source)).is_ok() {
            self.pending.insert(src.to_string());
        }
        None
    }
}

fn link_response(
    ui: &mut egui::Ui,
    response: egui::Response,
    href: &str,
    locale: UiLocale,
    actions: &mut Vec<WorkspaceAction>,
) {
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(href);
    response.context_menu(|ui| {
        if ui.button(locale.tr("复制链接", "Copy link")).clicked() {
            ui.ctx().copy_text(href.into());
            ui.close_menu();
        }
    });
    if response.clicked() {
        if let Some(topic) = href
            .strip_prefix("byond://")
            .or_else(|| href.starts_with('?').then_some(href))
        {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::Topic {
                href: topic.into(),
            }));
        } else if let Some(url) = image_url("", href) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url.as_str()));
        }
    }
}

/// A station Topic link occupies a full row in legacy browse windows.
fn browse_cta_href(segment: &ChatSegment) -> Option<&str> {
    segment_href(segment).filter(|href| href.starts_with('?') || href.starts_with("byond://"))
}

fn draw_segments(
    ui: &mut egui::Ui,
    segments: &[ChatSegment],
    images: &mut WorkspaceImages,
    assets: &AssetManager,
    webview: &WebViewHost,
    browse: bool,
    locale: UiLocale,
    actions: &mut Vec<WorkspaceAction>,
) {
    let c = ThemeColors::from_visuals(ui.visuals());
    for line in segments.split_inclusive(|s| matches!(s, ChatSegment::Break | ChatSegment::Divider))
    {
        let structural = matches!(line.last(), Some(ChatSegment::Break | ChatSegment::Divider));
        let content = &line[..line.len() - usize::from(structural)];
        for group in content.chunk_by(|a, b| !browse || browse_cta_href(a) == browse_cta_href(b)) {
            if browse
                && !group.iter().any(|s| match s {
                    ChatSegment::Text(r) => !r.text.trim().is_empty(),
                    ChatSegment::Image(i) => {
                        browse_texture(ui, i, images, assets, webview).is_some()
                    }
                    _ => false,
                })
            {
                continue;
            }
            let href = browse.then(|| browse_cta_href(&group[0])).flatten();
            let quote = group
                .iter()
                .any(|s| matches!(s, ChatSegment::Text(r) if r.quote));
            let centered = group
                .iter()
                .any(|s| matches!(s, ChatSegment::Text(r) if r.centered));
            let frame = if href.is_some() {
                egui::Frame::NONE
                    .fill(c.bg_card)
                    .stroke(c.border_accent_stroke(95))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(16, 10))
            } else if quote {
                egui::Frame::NONE
                    .fill(c.bg_card)
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(9, 4))
            } else {
                egui::Frame::NONE
            };
            let mut row = frame.begin(ui);
            let body = &mut row.content_ui;
            if href.is_some() || quote {
                body.set_min_width(body.available_width());
            }
            body.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0., 1.);
                ui.set_row_height(18.);
                if centered && href.is_none() {
                    let width: f32 = group
                        .iter()
                        .map(|s| match s {
                            ChatSegment::Text(r) => {
                                ui.painter()
                                    .layout_no_wrap(
                                        r.text.clone(),
                                        egui::FontId::proportional(r.size.unwrap_or(13) as f32),
                                        c.text_primary,
                                    )
                                    .size()
                                    .x
                            }
                            ChatSegment::Image(i) => i.width.unwrap_or(18) as f32,
                            _ => 0.,
                        })
                        .sum();
                    ui.add_space(((ui.available_width() - width) / 2.).max(0.));
                }
                for segment in group {
                    draw_inline(
                        ui,
                        segment,
                        images,
                        assets,
                        webview,
                        browse,
                        href.is_some(),
                        locale,
                        actions,
                    );
                }
            });
            let response = row.allocate_space(ui);
            if let Some(href) = href {
                let response = response.interact(egui::Sense::click());
                if response.hovered() {
                    row.frame.fill = c.bg_hover;
                    row.frame.stroke = c.border_accent_stroke(185);
                }
                link_response(ui, response, href, locale, actions);
            } else if quote {
                let rect = response.rect;
                ui.painter().vline(
                    rect.left() + 1.,
                    rect.y_range(),
                    Stroke::new(2.0_f32, c.accent_lavender),
                );
            }
            row.paint(ui);
        }
        if matches!(line.last(), Some(ChatSegment::Divider)) {
            ui.separator();
        }
    }
}

fn browse_texture(
    ui: &egui::Ui,
    img: &crate::ui::chat_html::ChatImage,
    images: &mut WorkspaceImages,
    assets: &AssetManager,
    webview: &WebViewHost,
) -> Option<egui::TextureHandle> {
    if img.width.is_some_and(|w| w <= 24) || img.height.is_some_and(|h| h <= 24) {
        return None;
    }
    images
        .texture(ui.ctx(), &img.src, assets, webview)
        .filter(|tex| tex.size_vec2().max_elem() > 24.)
}

fn segment_href(s: &ChatSegment) -> Option<&str> {
    match s {
        ChatSegment::Text(r) => r.href.as_deref(),
        ChatSegment::Image(img) => img.href.as_deref(),
        _ => None,
    }
}

fn draw_inline(
    ui: &mut egui::Ui,
    s: &ChatSegment,
    images: &mut WorkspaceImages,
    assets: &AssetManager,
    webview: &WebViewHost,
    browse: bool,
    cta: bool,
    locale: UiLocale,
    actions: &mut Vec<WorkspaceAction>,
) {
    let dark = ui.visuals().dark_mode;
    let link = !cta && segment_href(s).is_some();
    let sense = if link {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let response = match s {
        ChatSegment::Text(run) => {
            let size = run.size.unwrap_or(13) as f32;
            let mut rt = egui::RichText::new(&run.text).size(size).color(if cta {
                ThemeColors::from_visuals(ui.visuals()).text_primary
            } else {
                run.resolve_color(dark)
            });
            if run.bold || cta {
                rt = rt.font(heading_font(ui, size));
            }
            if let Some(bg) = run.resolve_bg(dark) {
                rt = rt.background_color(bg);
            }
            if run.italic {
                rt = rt.italics();
            }
            if run.underline && !cta {
                rt = rt.underline();
            }
            if run.strike {
                rt = rt.strikethrough();
            }
            if run.monospace {
                rt = rt.monospace().size(size);
            }
            ui.add(egui::Label::new(rt).wrap().sense(sense))
        }
        ChatSegment::Image(img) => {
            let h = img.height.unwrap_or(18).clamp(16, 22) as f32;
            let visible = ui.cursor().top() <= ui.clip_rect().bottom()
                && ui.cursor().top() + 24. >= ui.clip_rect().top();
            let texture = if browse {
                let Some(texture) = browse_texture(ui, img, images, assets, webview) else {
                    return;
                };
                Some(texture)
            } else {
                visible
                    .then(|| images.texture(ui.ctx(), &img.src, assets, webview))
                    .flatten()
            };
            let ratio = match (img.width, img.height) {
                (Some(w), Some(h)) if h > 0 => w as f32 / h as f32,
                _ => texture.as_ref().map_or(1., |t| t.aspect_ratio()),
            };
            let size = if let Some(tex) = texture.as_ref().filter(|_| browse) {
                let height = img
                    .height
                    .map(|h| h as f32)
                    .or_else(|| img.width.map(|w| w as f32 / ratio))
                    .unwrap_or(tex.size_vec2().y);
                let height = height.min(140.).min(ui.available_width() / ratio);
                egui::vec2(height * ratio, height)
            } else {
                egui::vec2((h * ratio).clamp(10., 96.), h)
            };
            let (rect, response) = ui.allocate_exact_size(size, sense);
            if let Some(tex) = texture {
                ui.painter().image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            } else {
                paint_icon(
                    ui.painter(),
                    rect.shrink(3.),
                    VectorIcon::OrbitMark,
                    ThemeColors::from_visuals(ui.visuals()).text_muted,
                );
            }
            if !img.alt.is_empty() {
                response.on_hover_text(&img.alt)
            } else {
                response
            }
        }
        _ => return,
    };
    if let Some(href) = segment_href(s).filter(|_| !cta) {
        link_response(ui, response, href, locale, actions);
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    const MENU: &str = r#".WiNsEt "mapwindow.escape_menu.is-visible=true?mapwindow.escape_menu.is-visible=false:mapwindow.escape_menu.is-visible=true"
.output mapwindow.escape_menu:update %7B%22type%22%3A%22toggle%22%7D"#;

    #[test]
    fn station_menu_toggles_live_visibility_and_synchronizes_skin_aliases() {
        for (window_id, skin_id) in [
            ("escape_menu", "escape_menu"),
            ("Escape_Menu", "mapwindow.escape_menu"),
        ] {
            let mut host = WebViewHost::new();
            host.open_or_update(&format!("window={window_id}"), "<div>Menu</div>");
            host.apply_winset(window_id, "is-visible=false");
            let mut ws = WorkspaceState::new();
            // The WebView may already have been closed via its native close button.
            ws.skin_tree.winset(skin_id, "type=BROWSER;is-visible=true");
            let mut actions = vec![];
            for visible in [true, false] {
                ws.run_station_button(MENU, &mut host, &mut actions);
                assert_eq!(host.get(window_id).unwrap().visible, visible);
                assert_eq!(
                    ws.skin_tree.winget_single(skin_id, "is-visible"),
                    Some(visible.to_string())
                );
            }
            assert!(actions.is_empty());
        }

        let mut ws = WorkspaceState::new();
        let mut host = WebViewHost::new();
        let mut actions = vec![];
        let early = r#".winset mapwindow.escape_menu.IS-VISIBLE = "0" ? mapwindow.escape_menu.is-visible=1 : mapwindow.escape_menu.is-visible=0"#;
        for visible in [true, false] {
            ws.run_station_button(early, &mut host, &mut actions);
            assert_eq!(
                ws.skin_tree.winget_single("escape_menu", "is-visible"),
                Some(visible.to_string())
            );
            assert_eq!(host.is_window_visible("escape_menu"), visible);
        }
    }

    #[test]
    fn status_button_updates_dock_and_unread_count_and_forwards_original_command() {
        let mut ws = WorkspaceState::new();
        let mut host = WebViewHost::new();
        let mut actions = vec![];
        ws.dock_collapse.set_open(false);
        ws.push_chat_html("one");
        assert_eq!(ws.unread_chat_count, 1);
        ws.run_station_button("toggle-stat-panel", &mut host, &mut actions);
        assert!(ws.dock_collapse.open);
        assert_eq!(ws.active_tab, SideTab::Status);
        ws.push_system_note("two", Color32::WHITE);
        assert_eq!(ws.unread_chat_count, 2);
        ws.run_station_button("TOGGLE_STAT_PANEL", &mut host, &mut actions);
        assert_eq!((ws.active_tab, ws.unread_chat_count), (SideTab::Chat, 0));
        assert!(
            matches!(&actions[..], [WorkspaceAction::SendPacket(ClientPacket::Command{text: a}), WorkspaceAction::SendPacket(ClientPacket::Command{text: b})] if a == "toggle-stat-panel" && b == "TOGGLE_STAT_PANEL")
        );
        ws.switch_tab(SideTab::Verbs);
        ws.push_chat_html("three");
        ws.switch_tab(SideTab::Chat);
        ws.push_chat_html("four");
        assert_eq!(ws.unread_chat_count, 0);
        ws.active_chat_channel = "whisper".into();
        ws.switch_tab(SideTab::Status);
        ws.push_chat_html("five");
        ws.reset_for_connection("another station".into());
        assert_eq!(
            (ws.active_chat_channel.as_str(), ws.unread_chat_count),
            ("say", 0)
        );
    }

    #[test]
    fn history_returns_to_unsent_draft_and_resets_between_worlds() {
        let mut ws = WorkspaceState::new();
        ws.command_input = "say 未发送".into();
        ws.command_history = vec!["say first".into(), "me second".into()];
        ws.browse_chat_history(true);
        assert_eq!(ws.command_input, "me second");
        ws.browse_chat_history(true);
        ws.browse_chat_history(true);
        assert_eq!(ws.command_input, "say first");
        ws.browse_chat_history(false);
        ws.browse_chat_history(false);
        assert_eq!(ws.command_input, "say 未发送");
        ws.browse_chat_history(true);
        ws.active_stat_panel = 3;
        ws.reset_for_connection("next".into());
        ws.browse_chat_history(true);
        assert_eq!(ws.active_stat_panel, 0);
        assert!(ws.command_input.is_empty() && ws.command_history.is_empty() && ws.history_draft.is_empty());
    }

    #[test]
    fn latency_and_composer_preserve_channel_and_explicit_commands() {
        for (sample, label) in [
            (None, "— ms"),
            (Some(0.), "<1 ms"),
            (Some(0.99), "<1 ms"),
            (Some(1.), "1 ms"),
            (Some(17.6), "18 ms"),
        ] {
            assert_eq!(format_rtt_ms(sample), label);
        }
        for (line, verb, arg) in [
            ("hello station", "whisper", "hello station"),
            ("OOC hi", "ooc", "hi"),
            ("Examine plant", "Examine", "plant"),
        ] {
            let mut actions = vec![];
            dispatch_command_line(line, &["Examine".into()], "whisper", &mut actions);
            assert!(
                matches!(&actions[..], [WorkspaceAction::SendPacket(ClientPacket::Cmd{verb: v, arg: a})] if v == verb && a == arg)
            );
        }
    }

    fn text_rect(frame: &egui::FullOutput, text: &str) -> Option<Rect> {
        frame.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == text => {
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                shape.clip_rect.contains(rect.center()).then_some(rect)
            }
            _ => None,
        })
    }

    fn click_events(pos: Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]
    }

    struct BrowseFixture {
        ctx: egui::Context,
        ws: WorkspaceState,
        host: WebViewHost,
        assets: AssetManager,
        actions: Vec<WorkspaceAction>,
        screen: Vec2,
    }

    impl BrowseFixture {
        fn new(id: &str, html: &str) -> Self {
            let mut host = WebViewHost::new();
            host.open_or_update(&format!("window={id};size=620x620"), html);
            host.apply_winset(id, "is-visible=true");
            let mut ws = WorkspaceState::new();
            ws.locale = UiLocale::En;
            Self {
                ctx: Default::default(),
                ws,
                host,
                assets: AssetManager::new(1),
                actions: vec![],
                screen: egui::vec2(1200., 800.),
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    self.ws.show_browse_windows(
                        ctx,
                        &mut self.host,
                        &self.assets,
                        &mut self.actions,
                    )
                },
            )
        }

        fn settled(&mut self) -> egui::FullOutput {
            for _ in 0..3 {
                self.frame(vec![]);
            }
            self.frame(vec![])
        }

        fn click(&mut self, frame: &egui::FullOutput, label: &str) {
            let pos = text_rect(frame, label)
                .unwrap_or_else(|| panic!("missing visible label {label}"))
                .center();
            for pressed in [true, false] {
                self.frame(click_events(pos, pressed));
            }
        }
    }

    #[test]
    fn lobby_scroll_reaches_eighth_station_action() {
        let mut html = String::from("<img width=12 height=12 src='missing.png'>");
        for i in 1..=7 {
            html.push_str(&format!(
                "<div>&nbsp;</div><p><a href='?pick={i}'>☐ Action {i}</a></p>"
            ));
        }
        html.push_str("<!-- <a href='byond://?src=[0x123];server_swap=1'>切换服务器</a> -->");
        let mut f = BrowseFixture::new("nova_title_browser", &html);
        f.screen = egui::vec2(720., 380.);
        let first = f.settled();
        assert!(text_rect(&first, "[ ] Action 1").is_some());
        assert!(text_rect(&first, "切换服务器").is_none());
        let pos = text_rect(&first, "[ ] Action 1").unwrap().center();
        f.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -700.),
                modifiers: Default::default(),
            },
        ]);
        let last = f.settled();
        f.click(&last, "切换服务器");
        assert!(
            matches!(&f.actions[..], [WorkspaceAction::SendPacket(ClientPacket::Topic{href})] if href == "?src=[0x123];server_swap=1")
        );
    }

    #[test]
    fn visible_server_switch_link_is_rendered_once() {
        let f = BrowseFixture::new(
            "nova_title_browser",
            "<a href='byond://?src=1;server_swap=1'>切换服务器</a>",
        );
        let segments = browse_document(f.host.get("nova_title_browser").unwrap(), true);
        assert_eq!(
            segments.iter().filter_map(segment_href).collect::<Vec<_>>(),
            ["byond://?src=1;server_swap=1"]
        );
    }

    #[test]
    fn compact_prompt_puts_choices_in_one_row_and_replies_with_the_wire_value() {
        let ctx = egui::Context::default();
        let mut ws = WorkspaceState::new();
        ws.pending_prompt = Some(PromptMsg {
            id: 42,
            kind: "alert".into(),
            message: "Reconnect?".into(),
            title: "Confirm".into(),
            choices: vec!["accept".into(), "stay".into()],
            labels: vec!["Yes".into(), "No".into()],
            cancelable: false,
            default: Some("stay".into()),
            upload_token: None,
            max_bytes: None,
        });
        let mut actions = vec![];
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| ws.show_prompt_modal(ctx, &mut actions),
            )
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        let output = frame(vec![]);
        let yes = text_rect(&output, "Yes").unwrap().center();
        let no = text_rect(&output, "No").unwrap().center();
        assert!(yes.x < no.x && (yes.y - no.y).abs() < 1.);
        for pressed in [true, false] {
            frame(click_events(no, pressed));
        }
        assert!(
            matches!(&actions[..], [WorkspaceAction::SendPacket(ClientPacket::PromptReply{id:42,value:Some(value)})] if value == "stay")
        );
        assert!(ws.pending_prompt.is_none());
    }

    #[test]
    fn fallback_prompt_modal_shows_cancel_only_for_uploads_and_normalizes_colors() {
        for kind in ["file", "sound", "icon"] {
            let ctx = egui::Context::default();
            let mut ws = WorkspaceState::new();
            ws.locale = UiLocale::En;
            ws.pending_prompt = Some(PromptMsg {
                id: 77,
                kind: kind.into(),
                message: "Pick file".into(),
                title: "Upload".into(),
                choices: vec![],
                labels: vec![],
                cancelable: true,
                default: None,
                upload_token: Some("tok".into()),
                max_bytes: Some(1024),
            });
            let mut actions = vec![];
            let mut frame = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| ws.show_prompt_modal(ctx, &mut actions),
                )
            };
            for _ in 0..3 {
                frame(vec![]);
            }
            let output = frame(vec![]);
            assert!(
                text_rect(&output, "Submit").is_none(),
                "egui fallback must not show Submit button for kind={kind}"
            );
            let cancel = text_rect(&output, "Cancel")
                .expect("egui fallback must show Cancel button for upload prompts")
                .center();
            for pressed in [true, false] {
                frame(click_events(cancel, pressed));
            }
            assert!(matches!(
                &actions[..],
                [WorkspaceAction::SendPacket(ClientPacket::PromptReply { id: 77, value: None })]
            ));
            assert!(ws.pending_prompt.is_none());
        }

        // Color prompt rejects invalid input and normalizes #AbC -> #aabbcc on Submit.
        let ctx = egui::Context::default();
        let mut ws = WorkspaceState::new();
        ws.locale = UiLocale::En;
        ws.prompt_text_input = "<script>".into();
        ws.pending_prompt = Some(PromptMsg {
            id: 88,
            kind: "color".into(),
            message: "Pick color".into(),
            title: "Color".into(),
            choices: vec![],
            labels: vec![],
            cancelable: true,
            default: Some("#ffffff".into()),
            upload_token: None,
            max_bytes: None,
        });
        let mut actions = vec![];
        let run_frame = |ws: &mut WorkspaceState, actions: &mut Vec<WorkspaceAction>, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| ws.show_prompt_modal(ctx, actions),
            )
        };
        for _ in 0..3 {
            run_frame(&mut ws, &mut actions, vec![]);
        }
        let invalid_out = run_frame(&mut ws, &mut actions, vec![]);
        let submit_pos = text_rect(&invalid_out, "Submit").unwrap().center();
        for pressed in [true, false] {
            run_frame(&mut ws, &mut actions, click_events(submit_pos, pressed));
        }
        assert!(actions.is_empty(), "invalid hex color must not submit");
        assert!(ws.pending_prompt.is_some());

        ws.prompt_text_input = "#AbC".into();
        let valid_out = run_frame(&mut ws, &mut actions, vec![]);
        let submit_pos = text_rect(&valid_out, "Submit").unwrap().center();
        for pressed in [true, false] {
            run_frame(&mut ws, &mut actions, click_events(submit_pos, pressed));
        }
        assert!(matches!(
            &actions[..],
            [WorkspaceAction::SendPacket(ClientPacket::PromptReply { id: 88, value: Some(v) })] if v == "#aabbcc"
        ));
        assert!(ws.pending_prompt.is_none());
    }

    #[test]
    fn escape_fallback_routes_commands_and_resume_closes_both_views() {
        let id = "escape_menu";
        let mut f = BrowseFixture::new(id, "<p>Loading</p>");
        let win = f.host.get_mut(id).unwrap();
        win.html = "<noscript>002B:C562F1B7</noscript>".into();
        win.tgui_title = Some("Station controls".into());
        win.tgui_data = Some(serde_json::json!({"station": "Test Station"}));
        f.ws.skin_tree
            .winset("mapwindow.escape_menu", "type=BROWSER;is-visible=true");
        let frame = f.settled();
        assert!(text_rect(&frame, "002B:C562F1B7").is_none());
        for label in ["Station controls", "TGUI", "Test Station"] {
            assert!(text_rect(&frame, label).is_some(), "{label}");
        }
        for (label, expected) in [
            ("OOC", "OOC"),
            ("Rules", "Rules"),
            ("Reconnect", ".reconnect"),
        ] {
            f.click(&frame, label);
            assert!(
                matches!(f.actions.pop(), Some(WorkspaceAction::SendPacket(ClientPacket::Command{text})) if text == expected)
            );
        }
        f.click(&frame, "Quit");
        assert!(matches!(f.actions.pop(), Some(WorkspaceAction::Disconnect)));
        f.click(&frame, "Resume");
        assert!(!f.host.get(id).unwrap().visible);
        assert_eq!(
            f.ws.skin_tree.winget_single(id, "is-visible").as_deref(),
            Some("false")
        );
        f.ws.run_station_button(MENU, &mut f.host, &mut f.actions);
        assert!(f.host.get(id).unwrap().visible);
    }

    #[test]
    fn job_fallback_uses_live_data_and_emits_an_encoded_topic_only_for_available_jobs() {
        use serde_json::json;
        let jobs =
            json!({"Chem & Med": {"open_slots":2}, "Chief":{"unavailable_reason":"Reserved"}});
        for (data, interface, action) in [
            (
                json!({"departments":{"Medical":{"jobs":jobs}}}),
                "JobSelection",
                "select_job",
            ),
            (
                json!({"jobs":[{"title":"Chem & Med","open_slots":2},{"name":"Chief","unavailable_reason":"Reserved"}]}),
                "Latejoin",
                "join",
            ),
            (
                json!({"jobs":{"Chem & Med":"2","Chief":{"unavailable_reason":"Reserved"}}}),
                "Station",
                "join",
            ),
        ] {
            let mut f = BrowseFixture::new("jobs roles", "<p>Loading</p>");
            // Use a registered window id containing a space to exercise URL encoding.
            let id = f.host.window_ids()[0].clone();
            let win = f.host.get_mut(&id).unwrap();
            win.tgui_interface = Some(interface.into());
            win.tgui_data = Some(data);
            win.html = "<noscript>002B:C562F1B7</noscript>".into();
            let frame = f.settled();
            assert!(text_rect(&frame, "002B:C562F1B7").is_none());
            f.click(&frame, "Chief · Reserved");
            assert!(f.actions.is_empty());
            f.click(&frame, "Chem & Med · Slots 2");
            let expected = format!(
                "?tgui=1&window_id={}&type=act/{action}&payload=%7B%22job%22%3A%22Chem%20%26%20Med%22%7D",
                crate::agent_api::url_encode_component(&id)
            );
            assert!(
                matches!(&f.actions[..], [WorkspaceAction::SendPacket(ClientPacket::Topic{href})] if href == &expected)
            );
        }
    }

    #[test]
    fn generic_tgui_shows_summary_and_links_without_shell_or_icon_payloads() {
        let mut f = BrowseFixture::new("window-summary", "<p>Loading</p>");
        let win = f.host.get_mut("window-summary").unwrap();
        win.is_tgui = true;
        win.html = "<noscript>002B:C562F1B7</noscript>".into();
        let blob = "A".repeat(300);
        win.tgui_data = Some(serde_json::json!({"crew":["Alice","Bob"],"icon":blob}));
        win.extracted_links = vec![("☑ Confirm".into(), "?ok=1".into())];
        let frame = f.settled();
        for label in ["crew", "Alice", "Bob", "(Asset data omitted)"] {
            assert!(text_rect(&frame, label).is_some(), "{label}");
        }
        assert!(text_rect(&frame, &blob).is_none() && text_rect(&frame, "002B:C562F1B7").is_none());
        f.click(&frame, "[✓] Confirm");
        assert!(
            matches!(&f.actions[..], [WorkspaceAction::SendPacket(ClientPacket::Topic{href})] if href == "?ok=1")
        );
    }

    #[test]
    fn paper_sheet_fallback_renders_basic_html_without_literal_tags() {
        let mut f = BrowseFixture::new("tgui-window-1", "<p>Loading</p>");
        let win = f.host.get_mut("tgui-window-1").unwrap();
        win.is_tgui = true;
        win.tgui_interface = Some("PaperSheet".into());
        win.tgui_title = Some("Visitor Information".into());
        win.tgui_data = Some(serde_json::json!({
            "user_name": "Corey Batten",
            "raw_text_input": [
                {
                    "raw_text": "<b> XCC-P5831 Visitor Information </b><br>Greetings, visitor! Watch <i>PLASTEEL CHEF</i> and <i>THUNDERDOME LIVE</i>.<br>We hope you enjoy your stay!",
                    "font": null,
                    "color": null,
                    "bold": false
                }
            ]
        }));
        let frame = f.settled();
        let all_texts: Vec<String> = frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        let joined = all_texts.join("\n");
        assert!(
            joined.contains("XCC-P5831 Visitor Information"),
            "PaperSheet title text must appear: {joined}"
        );
        assert!(
            joined.contains("PLASTEEL CHEF"),
            "PaperSheet italic text must appear: {joined}"
        );
        assert!(
            joined.contains("We hope you enjoy your stay!"),
            "PaperSheet body text must appear: {joined}"
        );
        for raw_tag in ["<b>", "</b>", "<br>", "<i>", "</i>"] {
            assert!(
                !joined.contains(raw_tag),
                "PaperSheet fallback must not render literal HTML tag {raw_tag}: {joined}"
            );
        }
    }

    #[test]
    fn fallback_modals_stay_inside_left_stage_without_overlapping_right_dock() {
        let ctx = egui::Context::default();
        let mut ws = WorkspaceState::new();
        ws.connected = true;
        let assets = AssetManager::new(1);
        let camera = CameraFollow::new(false);
        let gpu = GpuBackendInfo {
            adapter_name: "TestGPU".into(),
            backend: "Vulkan".into(),
            device_type: "DiscreteGpu".into(),
            driver: String::new(),
            dedicated_vram_mb: None,
        };
        let telemetry = RenderTelemetry::default();
        let mut webview = WebViewHost::new();
        webview.open_or_update(
            "window=title_browser",
            "<h1>Lobby</h1><a href='byond://?ready=1'>Ready</a>",
        );
        webview.open_or_update(
            "window=escape_menu;titlebar=0",
            r#"<html><head><meta id="tgui:windowId" content="escape_menu" /></head><body></body></html>"#,
        );
        webview.apply_winset("mapwindow.escape_menu", "is-visible=true");
        webview.open_or_update(
            "window=manual;size=1120x760;title=Medical Space Compendium",
            "<p>// VERY_LONG_UNBROKEN_MANUAL_HEADER_LINE_THAT_SHOULD_WRAP_AND_NEVER_OVERFLOW_INTO_THE_RIGHT_CHAT_DOCK_PANEL</p>",
        );

        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.));
        let side_width = 360.0;
        for _ in 0..4 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    let _ = ws.show(
                        ctx,
                        0.016,
                        60.0,
                        &gpu,
                        &telemetry,
                        None,
                        None,
                        &camera,
                        &assets,
                        &mut webview,
                        side_width,
                        0.0,
                        0.0,
                    );
                },
            );
        }

        let stage = ws
            .last_stage_rect
            .expect("CentralPanel must record stage rect");
        assert!(
            stage.right() <= 1280.0 - side_width + 2.0,
            "stage right {} should stop before right dock",
            stage.right()
        );
        for id in ["title_browser", "escape_menu", "manual"] {
            let rect = ctx
                .memory(|m| m.area_rect(egui::Id::new(("browse_win", id))))
                .unwrap_or_else(|| panic!("missing area_rect for modal '{id}'"));
            assert!(
                rect.left() >= stage.left() - 1.0 && rect.right() <= stage.right() + 1.0,
                "modal '{id}' rect {rect:?} must fit inside left stage {stage:?} without overlapping right dock"
            );
            assert!(
                rect.top() >= stage.top() - 1.0 && rect.bottom() <= stage.bottom() + 1.0,
                "modal '{id}' rect {rect:?} must fit vertically inside stage {stage:?}"
            );
        }
    }

    #[test]
    fn verb_headers_prioritize_players_collapse_large_admin_groups_and_expand_search() {
        let mut ws = WorkspaceState::new();
        let categories = [
            "角色 / IC",
            "Ghost",
            "通讯 / OOC",
            "Emote",
            "物品 / Object",
            "Client",
            "其他 / General",
            "Engineering",
            "Research",
            "Admin",
            "Admin.Events",
            "Debug.Tools",
            "管理 / Admin",
        ];
        for group in categories.iter().rev() {
            let count = if verb_category_rank(group) == ADMIN_RANK {
                4
            } else {
                1
            };
            for i in 0..count {
                let verb = format!("verb {group} {i}").replace('/', "-");
                ws.verbs.push(verb.clone());
                ws.verb_categories.insert(verb, group.to_string());
            }
        }
        let ctx = egui::Context::default();
        let mut render = |filter: &str| {
            ws.verb_filter = filter.into();
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(700., 1200.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| ws.show_verbs_tab(ui, &mut vec![]));
                },
            )
        };
        let frame = render("");
        let ys: Vec<_> = categories
            .iter()
            .map(|group| text_rect(&frame, group).unwrap().center().y)
            .collect();
        assert!(ys.windows(2).all(|pair| pair[0] < pair[1]), "{ys:?}");
        assert!(text_rect(&frame, "verb Ghost 0").is_some());
        assert!(text_rect(&frame, "verb Admin.Events 2").is_none());
        let frame = render("Admin.Events 2");
        assert!(text_rect(&frame, "verb Admin.Events 2").is_some());
    }

    fn target(id: u64) -> MapTarget {
        MapTarget {
            id,
            ix: 7,
            iy: 11,
            sl: "8:7,1:11".into(),
            mods: egui::Modifiers::SHIFT,
        }
    }

    #[test]
    fn categories_preserve_wire_names_and_search_both_fields() {
        let verbs = [
            "Admin:Inspect",
            "Research/Run Scan",
            "say",
            "OOC",
            "Emote-Panel",
            "Observe",
            "Hotkeys-Help",
            "Reboot",
            "Unknown",
        ];
        let verbs = verbs.map(str::to_string);
        let categories = HashMap::from([("Unknown".to_string(), "Station".to_string())]);
        let groups = verb_groups(&verbs, &categories, "");
        assert_eq!(
            verb_category("管理 / Admin:Inspect"),
            ("管理 / Admin", "Inspect")
        );
        assert_eq!(groups["Research"], ["Run Scan"]);
        assert_eq!(groups["Admin"], ["Inspect"]);
        assert_eq!(groups["角色 / IC"], ["say"]);
        assert_eq!(groups["通讯 / OOC"], ["OOC"]);
        assert_eq!(groups["动作 / Emote"], ["Emote-Panel"]);
        assert_eq!(groups["幽灵 / Ghost"], ["Observe"]);
        assert_eq!(groups["界面 / Client"], ["Hotkeys-Help"]);
        assert_eq!(groups["管理 / Admin"], ["Reboot"]);
        assert_eq!(verb_groups(&verbs, &categories, "sCAn").len(), 1);
        assert_eq!(
            verb_groups(&verbs, &categories, "station")["Station"],
            ["Unknown"]
        );
        assert!(verb_groups(&verbs, &categories, "missing").is_empty());
        assert_eq!(verb_category("Something"), ("其他 / General", "Something"));
    }

    #[test]
    fn drag_transitions_throttle_and_release_the_hover_target() {
        use WorkspaceAction::SendPacket as Send;
        let mut ws = WorkspaceState::new();
        let mut out = Vec::new();
        ws.begin_drag(Pos2::ZERO, target(11), "middle", None, &[], &mut out);
        ws.move_drag(egui::pos2(5., 0.), target(11), 1., &mut out);
        assert!(!ws.is_dragging());
        ws.move_drag(egui::pos2(6., 0.), target(22), 2., &mut out);
        assert!(ws.is_dragging());
        assert_eq!(ws.active_drag_atom_id(), Some(11));
        ws.move_drag(egui::pos2(7., 0.), target(22), 3., &mut out);
        ws.move_drag(egui::pos2(8., 0.), target(33), 4., &mut out);
        ws.end_drag(target(33), false, &mut out);
        assert!(matches!(
            out.as_slice(),
            [
                Send(ClientPacket::MouseDown {
                    id: 11,
                    button: "middle",
                    ..
                }),
                Send(ClientPacket::MouseDrag { id: 22, .. }),
                Send(ClientPacket::MouseDrag { id: 33, .. }),
                Send(ClientPacket::MouseDrop {
                    id: 33,
                    shift: true,
                    ix: 7,
                    ..
                }),
                Send(ClientPacket::MouseUp { id: 33, .. })
            ]
        ));
        assert_eq!(ws.active_drag_atom_id(), None);
    }

    #[test]
    fn short_click_wheel_and_cancel_have_distinct_packets() {
        use WorkspaceAction::SendPacket as Send;
        let mut ws = WorkspaceState::new();
        let mut out = Vec::new();
        ws.begin_drag(Pos2::ZERO, target(7), "right", None, &[], &mut out);
        ws.end_drag(target(7), true, &mut out);
        assert!(matches!(
            out.as_slice(),
            [
                Send(ClientPacket::MouseDown {
                    button: "right",
                    ..
                }),
                Send(ClientPacket::MouseUp { .. }),
                Send(ClientPacket::Click {
                    id: 7,
                    double: false,
                    ..
                }),
                Send(ClientPacket::Click {
                    id: 7,
                    double: true,
                    ..
                })
            ]
        ));
        out.clear();
        ws.begin_drag(Pos2::ZERO, target(8), "left", None, &[], &mut out);
        ws.cancel_drag(&mut out);
        assert!(matches!(
            out.as_slice(),
            [
                Send(ClientPacket::MouseDown { .. }),
                Send(ClientPacket::MouseUp { id: 8, .. })
            ]
        ));
        assert!(matches!(
            target(3).packet(MousePhase::Wheel(egui::vec2(0., -12.)), ""),
            Send(ClientPacket::MouseWheel {
                id: 3,
                dx: 0.,
                dy: -120.,
                iy: 11,
                shift: true,
                ..
            })
        ));
    }

    #[test]
    fn live_qa_bottom_center_tile_receives_a_short_primary_click() {
        use WorkspaceAction::SendPacket as Send;
        let mut ws = WorkspaceState::new();
        ws.connected = true;
        let view = crate::protocol::ViewAppearances::new()
            .decode_view_json(&serde_json::json!({
                "t":"view","cx":8,"cy":8,"rx":7,"ry":7,"atoms":[],
                "screen":[[701,"CENTER:0,SOUTH:0","Intent",{"i":"hud.dmi","m":2}]]
            }))
            .unwrap();
        let ctx = egui::Context::default();
        let mut camera = CameraFollow::new(false);
        camera.on_view(&view, 0.);
        let mut webview = WebViewHost::new();
        let assets = AssetManager::new(4);
        let pos = egui::pos2(480., 774.47);
        let mut out = Vec::new();
        let btn = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(pos)],
            vec![btn(true)],
            vec![btn(false)],
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0., 1.),
                modifiers: Default::default(),
            }],
        ] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                out.extend(
                    ws.show(
                        ctx,
                        0.016,
                        60.,
                        &Default::default(),
                        &Default::default(),
                        Some(egui::TextureId::Managed(0)),
                        Some(&view),
                        &camera,
                        &assets,
                        &mut webview,
                        320.,
                        0.,
                        0.,
                    )
                    .0,
                );
            });
        }
        assert_eq!(ws.user_dock_width, None);
        assert_eq!(ws.last_viewport_logical.x, 960.);
        assert!((40.0..=44.0).contains(&(800.0 - ws.last_viewport_logical.y)));
        assert!(
            matches!(
                out.as_slice(),
                [
                    Send(ClientPacket::MouseDown { id: 701, .. }),
                    Send(ClientPacket::MouseUp { id: 701, .. }),
                    Send(ClientPacket::Click { id: 701, .. }),
                    Send(ClientPacket::MouseWheel {
                        id: 701,
                        dy: 120.,
                        ..
                    })
                ]
            ),
            "{out:?}"
        );
    }

    #[test]
    fn cached_image_urls_and_base64_padding() {
        let mut host = WebViewHost::new();
        host.set_http_origin(Some("https://station.example".into()));
        host.set_cache_scope(Some("round-1".into()));
        assert_eq!(
            image_base(None, None, &host),
            "https://station.example/cache/round-1/"
        );
        let base = image_base(Some("https://other.example/"), Some("round-2"), &host);
        assert_eq!(
            image_url(&base, "crew.png").unwrap().as_str(),
            "https://other.example/cache/round-2/crew.png"
        );
        for (payload, expected) in [("TQ==", "M"), ("TWE=", "Ma"), ("TWFu", "Man")] {
            assert_eq!(
                base64_image(&format!("data:image/png;base64,{payload}")).unwrap(),
                expected.as_bytes()
            );
        }
        for bad in ["=ABC", "TR==", "TWF=", "TQ==YQ==", "T"] {
            assert!(base64_image(&format!("data:image/png;base64,{bad}")).is_none());
        }
    }
    #[test]
    fn ghost_composites_hud_base_and_overlay_pixels() {
        let ctx = egui::Context::default();
        let assets = AssetManager::new(2);
        for (path, pixels) in [
            ("base.dmi", vec![255, 0, 0, 255, 255, 0, 0, 255]),
            ("coat.dmi", vec![0, 0, 0, 0, 0, 255, 0, 255]),
        ] {
            assets.insert_sheet(crate::scene::DecodedSpriteSheet {
                path: path.into(),
                width: 2,
                height: 1,
                rgba: pixels,
                meta: crate::scene::DmiMetadata {
                    width: 2,
                    height: 1,
                    ..Default::default()
                },
            });
        }
        let view = crate::protocol::ViewAppearances::new()
            .decode_view_json(&serde_json::json!({
                "t":"view","rx":7,"ry":7,"atoms":[],
                "screen":[[42,"CENTER","Officer",{"i":"base.dmi","o":[{"i":"coat.dmi"}]}]]
            }))
            .unwrap();
        let ops = build_hit_test_ops(&view);
        let mut ws = WorkspaceState::new();
        let mut actions = Vec::new();
        ws.begin_drag(
            Pos2::ZERO,
            target(42),
            "left",
            Some(&view),
            &ops,
            &mut actions,
        );
        ws.move_drag(egui::pos2(15., 5.), target(99), 1., &mut actions);
        let drag = ws.active_drag.as_mut().unwrap();
        assert_eq!(drag.name, "Officer");
        let frame = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                drag.paint(ui, egui::pos2(100., 100.), &assets, 0.)
            });
        });
        let texture = drag.preview.as_ref().unwrap();
        let (_, delta) = frame
            .textures_delta
            .set
            .iter()
            .find(|(id, _)| *id == texture.id())
            .unwrap();
        assert_eq!(delta.options, egui::TextureOptions::NEAREST);
        let egui::ImageData::Color(img) = &delta.image else {
            panic!("expected a sprite texture")
        };
        assert_eq!(img.pixels, [Color32::RED, Color32::GREEN]);
    }

    #[test]
    fn fallback_lobby_fits_viewport_and_routes_the_full_width_button() {
        let ctx = egui::Context::default();
        let mut ws = WorkspaceState::new();
        let mut host = WebViewHost::new();
        host.open_or_update(
            "window=title_browser;size=220x250",
            "<h1>Station arrivals</h1><a href='byond://?join=1'><b>Join station</b></a>",
        );
        host.apply_winset("title_browser", "is-visible=true");
        let assets = AssetManager::new(1);
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.));
        let mut actions = Vec::new();
        let mut step = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| ws.show_browse_windows(ctx, &mut host, &assets, &mut actions),
            )
        };
        for _ in 0..3 {
            step(vec![]);
        }
        let frame = step(vec![]);
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::new(("browse_win", "title_browser"))))
            .unwrap();
        assert!(rect.center().distance(screen.center()) < 2., "{rect:?}");
        assert!(
            (rect.width() - 780.).abs() < 2. && (rect.height() - 700.).abs() < 2.,
            "{rect:?}"
        );
        let y = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Join station" => {
                    Some(t.pos.y + t.galley.size().y / 2.)
                }
                _ => None,
            })
            .unwrap();
        let pos = egui::pos2(rect.right() - 70., y);
        for pressed in [true, false] {
            step(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
        assert!(actions.iter().any(|a|matches!(a,WorkspaceAction::SendPacket(ClientPacket::Topic{href}) if href=="?join=1")));
    }

    #[test]
    fn cached_browse_image_decodes_off_thread_and_dmi_uses_first_cell() {
        let ctx = egui::Context::default();
        let assets = AssetManager::new(2);
        let mut host = WebViewHost::new();
        let icon = image::RgbaImage::from_pixel(3, 2, image::Rgba([50, 70, 90, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        icon.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        host.register_resource_bytes(
            "badge.png".into(),
            bytes.into_inner(),
            Some("image/png".into()),
        );
        let mut images = WorkspaceImages::default();
        assert!(images.texture(&ctx, "badge.png", &assets, &host).is_none());
        let deadline = Instant::now() + Duration::from_secs(3);
        let texture = loop {
            images.poll(&ctx);
            if let Some(t) = images.texture(&ctx, "badge.png", &assets, &host) {
                break t;
            }
            assert!(Instant::now() < deadline, "cached image never arrived");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(texture.size(), [3, 2]);
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "icons/chip.dmi".into(),
            width: 4,
            height: 2,
            rgba: vec![255; 32],
            meta: crate::scene::DmiMetadata {
                width: 2,
                height: 2,
                ..Default::default()
            },
        });
        assert_eq!(
            images
                .texture(&ctx, "icons/chip.dmi", &assets, &host)
                .unwrap()
                .size(),
            [2, 2]
        );
        images.set_base("https://next.example/cache/other/".into());
        assert!(images.textures.is_empty());
    }
    #[test]
    fn station_button_is_clickable_in_white_and_dark_workspaces() {
        for dark in [true, false] {
            let ctx = egui::Context::default();
            ctx.set_visuals(if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            });
            let mut ws = WorkspaceState::new();
            ws.connected = true;
            ws.handle_skin_packet(&serde_json::json!({"windows":{"mainwindow":{"elems":[
                {"id":"split","type":"CHILD","left":"infobuttons"}]},"infobuttons":{"elems":[
                {"id":"emotes","type":"BUTTON","text":"Emotes","command":"Emote-Panel"}]}}}));
            let assets = AssetManager::new(1);
            let camera = CameraFollow::new(false);
            let mut webview = WebViewHost::new();
            let mut out = Vec::new();
            let mut step = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        out.extend(
                            ws.show(
                                ctx,
                                0.016,
                                60.,
                                &Default::default(),
                                &Default::default(),
                                None,
                                None,
                                &camera,
                                &assets,
                                &mut webview,
                                320.,
                                0.,
                                0.,
                            )
                            .0,
                        )
                    },
                )
            };
            step(vec![]);
            let frame = step(vec![]);
            let pos = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "Emotes" => {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .unwrap();
            assert!(pos.y < 45. && pos.x < 1280.);
            for pressed in [true, false] {
                step(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]);
            }
            assert!(
                matches!(out.as_slice(),[WorkspaceAction::SendPacket(ClientPacket::Command{text})] if text=="Emote-Panel"),
                "{out:?}"
            );
        }
    }
    #[test]
    fn dock_width_changes_only_after_dragging_the_left_edge() {
        let ctx = egui::Context::default();
        let assets = AssetManager::new(1);
        let camera = CameraFollow::new(false);
        let mut webview = WebViewHost::new();
        let mut ws = WorkspaceState::new();
        let edge = egui::pos2(963., 400.);
        let moved = edge - egui::vec2(80., 0.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(edge)],
            vec![button(edge, true)],
            vec![egui::Event::PointerMoved(moved)],
            vec![button(moved, false)],
            vec![],
        ] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                ws.show(
                    ctx,
                    0.016,
                    60.,
                    &Default::default(),
                    &Default::default(),
                    None,
                    None,
                    &camera,
                    &assets,
                    &mut webview,
                    320.,
                    0.,
                    0.,
                );
            });
        }
        assert_eq!(ws.user_dock_width, Some(400.));
        assert_eq!(ws.last_viewport_logical.x, 880.);
    }

    #[test]
    fn map_text_style_reads_dmf_style_and_map_font_defaults() {
        let mut ws = WorkspaceState::new();
        ws.handle_skin_packet(&serde_json::json!({
            "windows": {
                "mapwindow": {
                    "elems": [{
                        "id": "map",
                        "type": "MAP",
                        "font-family": "Fusion Pixel 12px Mono zh_hans",
                        "font-size": "9",
                        "style": ".maptext { font-family: 'Spess Font'; font-size: 6pt; }"
                    }]
                }
            }
        }));
        let css = ws.map_text_style().expect("map_text_style should be extracted");
        assert_eq!(
            css,
            "#maptext{font-family:\"Fusion Pixel 12px Mono zh_hans\";font-size:9pt;}\n.maptext { font-family: 'Spess Font'; font-size: 6pt; }"
        );

        // `map_screen.map` fallback with `style` and explicit unit `font-size`.
        let mut ws_screen = WorkspaceState::new();
        ws_screen.handle_skin_packet(&serde_json::json!({
            "windows": {
                "map_screen": {
                    "elems": [{
                        "id": "map",
                        "type": "MAP",
                        "font-family": "Pixellari, sans-serif",
                        "font-size": "12px",
                        "style": ".center { color: white; }"
                    }]
                }
            }
        }));
        let css_screen = ws_screen
            .map_text_style()
            .expect("map_screen.map style should be extracted");
        assert_eq!(
            css_screen,
            "#maptext{font-family:Pixellari, sans-serif;font-size:12px;}\n.center { color: white; }"
        );

        // Legacy `text-style` fallback when `style` is absent and `font-size = 0`.
        let mut ws_legacy = WorkspaceState::new();
        ws_legacy.handle_skin_packet(&serde_json::json!({
            "windows": {
                "mainwindow": {
                    "elems": [{
                        "id": "map",
                        "type": "MAP",
                        "font-size": "0",
                        "text-style": "font-family: 'TinyUnicode'; font-size: 8px;"
                    }]
                }
            }
        }));
        let css_legacy = ws_legacy
            .map_text_style()
            .expect("text-style fallback should be extracted");
        assert_eq!(css_legacy, "font-family: 'TinyUnicode'; font-size: 8px;");
    }

    #[test]
    fn direct_alt_walk_repeats_at_half_speed_and_clears_on_focus_loss() {
        let mut ws = WorkspaceState::new();
        let mut actions = Vec::new();
        for (key, dir) in [("W", 1), ("A", 8), ("S", 2), ("D", 4)] {
            assert!(ws.handle_key_down(key, true, false, false, 0.0, &mut actions));
            assert!(matches!(
                actions.pop(),
                Some(WorkspaceAction::SendPacket(ClientPacket::Move { dir: d, .. })) if d == dir
            ));
            ws.handle_key_down(key, true, false, false, 50.0, &mut actions);
            ws.tick_held_movement(199.0, &mut actions);
            assert!(actions.is_empty());
            ws.tick_held_movement(200.0, &mut actions);
            assert_eq!(actions.len(), 1);
            ws.handle_key_up("Alt", &mut actions);
            assert_eq!(ws.move_repeat_period_ms(), 100.0);
            ws.tick_held_movement(400.0, &mut actions);
            ws.tick_held_movement(500.0, &mut actions);
            assert_eq!(actions.len(), 3);
            ws.handle_key_down("Alt", true, false, false, 520.0, &mut actions);
            assert_eq!(ws.move_repeat_period_ms(), 200.0);
            ws.release_all_keys(&mut actions);
            actions.clear();
            ws.tick_held_movement(800.0, &mut actions);
            assert!(actions.is_empty());
            assert_eq!(ws.move_repeat_period_ms(), 100.0);
        }
        assert!(!ws.handle_key_down("West", true, false, false, 0.0, &mut actions));
        assert!(!ws.handle_key_down("W", true, true, false, 0.0, &mut actions));
        assert!(!ws.handle_key_down("S", false, true, false, 0.0, &mut actions));
        assert!(actions.is_empty());
        ws.handle_key_down("W", true, false, false, 0.0, &mut actions);
        ws.reset_for_connection("Next".into());
        assert_eq!(ws.move_repeat_period_ms(), 100.0);
    }

    #[test]
    fn opposite_held_directions_cancel_out() {
        let mut ws = WorkspaceState::new();
        let mut actions = Vec::new();
        for (key, sent) in [("W", Some(1)), ("A", Some(9)), ("D", Some(1)), ("S", None)] {
            assert!(ws.handle_key_down(key, false, false, false, 0.0, &mut actions));
            let dir = actions.pop().map(|action| match action {
                WorkspaceAction::SendPacket(ClientPacket::Move { dir, .. }) => dir,
                _ => panic!("{key} must only move"),
            });
            assert_eq!(dir, sent, "{key}");
        }
        ws.tick_held_movement(500.0, &mut actions);
        assert!(actions.is_empty());
        ws.handle_key_up("A", &mut actions);
        ws.tick_held_movement(1000.0, &mut actions);
        assert!(matches!(
            actions.as_slice(),
            [WorkspaceAction::SendPacket(ClientPacket::Move { dir: 4, .. })]
        ));
    }

    #[test]
    fn repeating_macros_run_each_tick_and_walk_through_move_packets() {
        let mut ws = WorkspaceState::new();
        ws.handle_skin_packet(&serde_json::json!({
            "windows": {"mainwindow": {"elems": [
                {"id":"mainwindow", "type":"MAIN", "is-default":"true", "macro":"default"}
            ]}},
            "macros": {"default": {"elems": [
                {"id":"fire", "name":"Space+REP", "command":"fire"},
                {"id":"walk", "name":"W+REP", "command":".north"},
                {"id":"combo", "name":"CTRL+ALT+X", "command":"combo"}
            ]}}
        }));
        let mut actions = Vec::new();
        ws.handle_key_down("Space", false, false, false, 0.0, &mut actions);
        assert_eq!(drain_input(&mut actions), ["fire"]);
        ws.tick_held_movement(99.0, &mut actions);
        assert!(actions.is_empty());
        ws.tick_held_movement(100.0, &mut actions);
        assert_eq!(drain_input(&mut actions), ["fire"]);
        ws.tick_held_movement(900.0, &mut actions);
        assert_eq!(drain_input(&mut actions), ["fire"]);
        ws.handle_key_up("Space", &mut actions);
        ws.tick_held_movement(2000.0, &mut actions);
        assert!(actions.is_empty());
        ws.handle_key_down("W", false, false, false, 3000.0, &mut actions);
        ws.tick_held_movement(3100.0, &mut actions);
        ws.handle_key_up("W", &mut actions);
        ws.tick_held_movement(3300.0, &mut actions);
        assert_eq!(drain_input(&mut actions), ["move 1", "move 1"]);
        ws.handle_key_down("X", true, true, false, 4000.0, &mut actions);
        assert_eq!(drain_input(&mut actions), ["combo"]);
    }

    fn drain_input(actions: &mut Vec<WorkspaceAction>) -> Vec<String> {
        actions
            .drain(..)
            .map(|action| match action {
                WorkspaceAction::SendPacket(ClientPacket::Command { text }) => text,
                WorkspaceAction::SendPacket(ClientPacket::Move { dir, .. }) => {
                    format!("move {dir}")
                }
                _ => panic!("unexpected action"),
            })
            .collect()
    }

    #[test]
    fn alt_walk_defers_to_skin_down_and_release_macros() {
        for (binding, expected) in [("Alt+W", "AltWalk"), ("W", "Walk"), ("Any", "AnyWalk")] {
            let mut ws = WorkspaceState::new();
            ws.handle_skin_packet(&serde_json::json!({
                "windows": {"mainwindow": {"elems": [
                    {"id":"mainwindow", "type":"MAIN", "is-default":"true", "macro":"default"}
                ]}},
                "macros": {"default": {"elems": [
                    {"id":"down", "name":binding, "command":expected},
                    {"id":"up", "name":"Any+UP", "command":"Release [[*]]"}
                ]}}
            }));
            let mut actions = Vec::new();
            ws.handle_key_down("W", true, false, false, 0.0, &mut actions);
            ws.tick_held_movement(500.0, &mut actions);
            ws.release_all_keys(&mut actions);
            ws.handle_key_up("W", &mut actions);
            assert!(matches!(
                actions.as_slice(),
                [WorkspaceAction::SendPacket(ClientPacket::Command { text: down }),
                 WorkspaceAction::SendPacket(ClientPacket::Command { text: up })]
                if down == expected && up == "Release W"
            ));
        }
    }

    #[test]
    fn tg_nova_combat_right_click_winset_and_shift_macros_toggle_correctly() {
        let mut ws = WorkspaceState::new();
        // Exact TG/NovaSector `interface/skin.dmf` layout (`map_screen.map` + `default` Shift macros
        // + secondary `preferences_window.character_preview_map`).
        ws.handle_skin_packet(&serde_json::json!({
            "windows": {
                "mainwindow": {
                    "elems": [{
                        "id": "mainwindow",
                        "type": "MAIN",
                        "is-default": "true",
                        "macro": "default"
                    }]
                },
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
                }
            },
            "macros": {
                "default": {
                    "elems": [
                        {"id": "Shift", "name": "SHIFT", "command": ".winset :map.right-click=false"},
                        {"id": "ShiftUp", "name": "SHIFT+UP", "command": ".winset \"default.Shift.is-disabled=false ? map.right-click=true\""}
                    ]
                }
            }
        }));

        // 1. Default `.dmf` loads `map_screen.map` with `right-click = true` (combat/secondary mode).
        assert!(ws.map_right_click_enabled());

        // 2. Pressing Shift temporarily disables right-click (context menu mode); releasing Shift
        //    executes the conditional `.winset "default.Shift.is-disabled=false ? map.right-click=true"`
        //    and MUST restore `map_right_click_enabled() == true`!
        let mut actions = Vec::new();
        ws.handle_key_down("Shift", false, false, true, 100.0, &mut actions);
        assert!(
            !ws.map_right_click_enabled(),
            "holding Shift must temporarily disable map.right-click for Shift+RMB context menu"
        );
        ws.handle_key_up("Shift", &mut actions);
        assert!(
            ws.map_right_click_enabled(),
            "releasing Shift must restore map.right-click=true via conditional ShiftUp macro"
        );

        // 3. Server `set_right_click_menu_mode(FALSE)` (observer): disables right-click & Shift macros.
        ws.handle_winset("map_screen.map", "right-click=false");
        ws.handle_winset("default.Shift", "is-disabled=true");
        ws.handle_winset("default.ShiftUp", "is-disabled=true");
        assert!(!ws.map_right_click_enabled());
        // Conditional ShiftUp must NOT re-enable right-click when `default.Shift.is-disabled=true`.
        ws.eval_client_winset("default.Shift.is-disabled=false ? :map.right-click=true");
        assert!(!ws.map_right_click_enabled());

        // 4. Server `set_right_click_menu_mode(TRUE)` (living/combat): re-enables right-click!
        ws.handle_winset("map_screen.map", "right-click=true");
        ws.handle_winset("default.Shift", "is-disabled=false");
        ws.handle_winset("default.ShiftUp", "is-disabled=false");
        assert!(ws.map_right_click_enabled());

        // 5. Conditional with `:map.` selector on true branch works without mis-splitting `:`.
        ws.handle_winset("map_screen.map", "right-click=false");
        ws.eval_client_winset(
            "default.Shift.is-disabled=false ? :map.right-click=true :map.right-click=false",
        );
        assert!(ws.map_right_click_enabled());
        // False branch with no space after `:` (`:map.right-click=false`) also works when condition is false.
        ws.handle_winset("default.Shift", "is-disabled=true");
        ws.eval_client_winset(
            "default.Shift.is-disabled=false ? :map.right-click=true :map.right-click=false",
        );
        assert!(!ws.map_right_click_enabled());
        let forwarded = ws.drain_macro_winsets();
        assert!(
            forwarded.iter().any(|(_, p)| p == "map.right-click=true"),
            "forwarded macro winset should normalize :map. -> map. for WebView shell: {forwarded:?}"
        );
    }

    #[test]
    fn f3_output_macro_queues_browser_callback_without_polluting_chat() {
        let mut ws = WorkspaceState::new();
        let payload = "%7b%22type%22%3a%22open%22%2c%22payload%22%3a%7b%22channel%22%3a%22Admin%22%7d%7d";

        // 1. Quoted command form: `winset("default-F3", "parent=default;name=F3;command=\".output ...\"")`.
        ws.handle_winset(
            "default-F3",
            &format!("parent=default;name=F3;command=\".output tgui_say.browser:update {payload}\""),
        );
        assert!(ws.has_explicit_macro("F3", false, false, false));
        assert!(ws.has_macro_or_any("F3"));

        let mut actions = Vec::new();
        assert!(ws.handle_key_down("F3", false, false, false, 100.0, &mut actions));
        assert!(
            actions.is_empty(),
            "client-side .output macro must not send a server command: {actions:?}"
        );
        assert!(
            ws.chat.is_empty(),
            "tgui_say.browser:update callback must never be dumped into chat"
        );
        assert_eq!(
            ws.drain_macro_outputs(),
            vec![("tgui_say.browser:update".to_string(), payload.to_string())]
        );
        assert!(ws.drain_macro_outputs().is_empty());
        ws.handle_key_up("F3", &mut actions);

        // 2. Unquoted TianGuan13 form: `winset("default-[0x1234]", "parent=default;name=F3;command=.output ...")`.
        let mut ws_unquoted = WorkspaceState::new();
        ws_unquoted.handle_winset(
            "default-[0x1234]",
            &format!("parent=default;name=F3;command=.output tgui_say.browser:update {payload}"),
        );
        let mut actions2 = Vec::new();
        assert!(ws_unquoted.handle_key_down("F3", false, false, false, 100.0, &mut actions2));
        assert!(actions2.is_empty());
        assert!(ws_unquoted.chat.is_empty());
        assert_eq!(
            ws_unquoted.drain_macro_outputs(),
            vec![("tgui_say.browser:update".to_string(), payload.to_string())]
        );

        // 3. `.output` targeting chat preserves multi-token spacing and adds a single chat entry.
        let mut ws_chat = WorkspaceState::new();
        ws_chat.handle_winset(
            "default-F6",
            "parent=default;name=F6;command=\".output   chatwindow   Hello   from   macro\"",
        );
        ws_chat.handle_winset(
            "default-F7",
            "parent=default;name=F7;command=\".output\ttgui_say.browser:focus\"",
        );
        ws_chat.handle_winset("default-F9", "parent=default;name=F9;command=\".output\"");
        let mut chat_acts = Vec::new();
        assert!(ws_chat.handle_key_down("F6", false, false, false, 100.0, &mut chat_acts));
        assert!(ws_chat.handle_key_down("F7", false, false, false, 120.0, &mut chat_acts));
        assert!(ws_chat.handle_key_down("F9", false, false, false, 140.0, &mut chat_acts));
        assert!(chat_acts.is_empty());
        assert_eq!(ws_chat.chat.len(), 1);
        assert_eq!(
            ws_chat.drain_macro_outputs(),
            vec![
                ("chatwindow".to_string(), "Hello   from   macro".to_string()),
                ("tgui_say.browser:focus".to_string(), String::new()),
            ]
        );

        // 4. `reset_for_connection` discards stale queued macro outputs.
        ws_chat.handle_key_up("F6", &mut chat_acts);
        assert!(ws_chat.handle_key_down("F6", false, false, false, 200.0, &mut chat_acts));
        ws_chat.reset_for_connection("Next".into());
        assert!(ws_chat.drain_macro_outputs().is_empty());
    }

    #[test]
    fn paper_sheet_fallback_renders_malformed_closing_br_as_newlines() {
        let ctx = egui::Context::default();
        let data = serde_json::json!({
            "raw_text_input": [
                { "raw_text": "<b>Station Memo</b></br>Line Alpha</br>Line Beta" }
            ]
        });
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    draw_paper_sheet_fallback(ui, UiLocale::ZhHans, &data);
                });
            },
        );
        let rendered_texts: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        assert!(
            rendered_texts
                .iter()
                .any(|t| t.contains("Station Memo\nLine Alpha\nLine Beta")),
            "expected malformed </br> to preserve newlines in PaperSheet fallback, got: {rendered_texts:?}"
        );
    }

    #[test]
    fn tgui_summary_caps_large_cargo_json_tree_and_shows_footer() {
        let ctx = egui::Context::default();
        let packs: Vec<serde_json::Value> = (0..400)
            .map(|i| {
                serde_json::json!({
                    "id": format!("pack_{i}"),
                    "name": format!("Supply Pack #{i}"),
                    "cost": 1000 + i * 10,
                    "desc": "Crate containing emergency medical supplies and tools.",
                    "contents": ["medkit", "wrench", "crowbar"]
                })
            })
            .collect();
        let big_payload = serde_json::json!({
            "points": 5000,
            "packs": packs,
        });

        let mut stats = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 16000.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    stats = Some(draw_tgui_summary_capped(
                        ui,
                        UiLocale::ZhHans,
                        &big_payload,
                        TGUI_SUMMARY_MAX_NODES,
                    ));
                });
            },
        );
        let stats = stats.expect("stats captured");
        assert!(stats.truncated);
        assert_eq!(stats.rendered_nodes, TGUI_SUMMARY_MAX_NODES);
        assert!(
            stats.total_nodes > 3000,
            "expected large total node count, got {}",
            stats.total_nodes
        );
        let expected_footer = format!(
            "… (共 {} 项，桌面原生 WebView 下完整展示)",
            stats.total_nodes
        );
        let has_footer = output.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Text(t) => t.galley.text().contains(&expected_footer),
            _ => false,
        });
        assert!(has_footer, "missing expected truncation footer: {expected_footer}");

        // Small JSON stays untruncated with no footer.
        let small_payload = serde_json::json!({ "points": 250, "status": "ready" });
        let mut small_stats = None;
        let small_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    small_stats = Some(draw_tgui_summary_capped(
                        ui,
                        UiLocale::ZhHans,
                        &small_payload,
                        TGUI_SUMMARY_MAX_NODES,
                    ));
                });
            },
        );
        let small_stats = small_stats.unwrap();
        assert!(!small_stats.truncated);
        assert_eq!(small_stats.rendered_nodes, 2);
        assert!(!small_out.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Text(t) => t.galley.text().contains("桌面原生 WebView 下完整展示"),
            _ => false,
        }));
    }
}
