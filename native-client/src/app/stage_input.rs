use super::*;
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(super) struct StageRectInfo {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
    pub(super) dpr: f64,
    pub(super) vw: f64,
    pub(super) vh: f64,
    pub(super) phys_x: i32,
    pub(super) phys_y: i32,
    pub(super) phys_w: u32,
    pub(super) phys_h: u32,
}

#[derive(Debug, Clone)]
pub(super) struct ActiveStageButton {
    pub(super) button_num: i32,
    pub(super) button_name: &'static str,
    pub(super) start_x: f64,
    pub(super) start_y: f64,
    pub(super) start_logical: [f32; 2],
    pub(super) dragging: bool,
    pub(super) last_drag_ms: f64,
    pub(super) last_target: (u64, i32, i32, String),
}

#[derive(Debug, Clone)]
pub(super) struct StagePointerState {
    pub(super) interaction_lens: crate::render::InteractionLens,
    pub(super) lens_key_down: bool,
    pub(super) hover_id: u64,
    pub(super) last_move_send_ms: f64,
    pub(super) last_move_sent: Option<(u64, i32, i32)>,
    pub(super) active_button: Option<ActiveStageButton>,
    pub(super) drag_ghost: Option<crate::scene::flatten::DragGhostState>,
    pub(super) popup_press: bool,
    pub(super) popup_menus_enabled: bool,
    pub(super) next_context_menu_req: u64,
    pub(super) last_click_ms: f64,
    pub(super) last_click_id: u64,
    pub(super) last_click_btn: i32,
}

impl StagePointerState {
    /// Fallback for shells forwarding Alt+Z as map keys. Consume its release
    /// even if Alt was released first, without swallowing a plain Z.
    pub(super) fn lens_shortcut(&mut self, kind: &str, alt: bool, repeat: bool) -> bool {
        if !self.lens_key_down && !(alt && kind == "down") {
            return false;
        }
        if kind == "down" && !repeat && !self.lens_key_down {
            self.interaction_lens.active ^= true;
        }
        self.lens_key_down = kind == "down";
        true
    }


    /// Decide whether a `ClientPacket::MouseMove` should be emitted for `(id, ix, iy)`.
    ///
    /// Deduplicates identical `(id, ix, iy)` samples and paces HUD screen objects at 20 Hz
    /// (`50.0 ms`) vs world atoms at 10 Hz (`100.0 ms`) so cursor motion never floods the
    /// upstream TCP window on high-RTT links.
    pub(super) fn should_send_mouse_move(
        &mut self,
        id: u64,
        ix: i32,
        iy: i32,
        is_hud: bool,
        now_ms: f64,
    ) -> bool {
        if id == 0 {
            return false;
        }
        let pos = (id, ix, iy);
        if self.last_move_sent == Some(pos) {
            return false;
        }
        let min_interval_ms = if is_hud { 50.0 } else { 100.0 };
        if now_ms - self.last_move_send_ms < min_interval_ms {
            return false;
        }
        self.last_move_send_ms = now_ms;
        self.last_move_sent = Some(pos);
        true
    }

    /// Record a non-drag click and emit BYOND-accurate `Click` (always) plus optional `DblClick`.
    ///
    /// In BYOND (and browsers), the second click of a double-click fires normal `Click` first
    /// followed by `DblClick`. SS13's `/mob/proc/DblClickOn()` is a no-op that relies on `Click`
    /// firing on every press, and double-click pairs reset after the second click so rapid 3rd/4th
    /// clicks (e.g. syringe injections / drinking) are never swallowed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_click_packets(
        &mut self,
        id: u64,
        ix: i32,
        iy: i32,
        button_num: i32,
        button_name: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: &str,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let is_double = id != 0
            && id == self.last_click_id
            && button_num == self.last_click_btn
            && (now_ms - self.last_click_ms) <= 400.0;
        if is_double {
            self.last_click_ms = f64::NEG_INFINITY;
            self.last_click_id = 0;
            self.last_click_btn = -1;
        } else {
            self.last_click_ms = now_ms;
            self.last_click_id = id;
            self.last_click_btn = button_num;
        }
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Click {
            id,
            ix,
            iy,
            button: button_name,
            shift,
            ctrl,
            alt,
            sl: sl.to_string(),
            double: false,
        }));
        if is_double {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::Click {
                id,
                ix,
                iy,
                button: button_name,
                shift,
                ctrl,
                alt,
                sl: sl.to_string(),
                double: true,
            }));
        }
    }

    /// Cancel any active pointer press (focus loss, Escape, `pointercancel`) by emitting a clean
    /// `MouseUp` without synthesizing `Click` or `MouseDrop`.
    pub(super) fn cancel_active_button(&mut self, actions: &mut Vec<WorkspaceAction>) {
        self.drag_ghost = None;
        if let Some(active) = self.active_button.take() {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id: 0,
                ix: 16,
                iy: 16,
                button: active.button_name,
                shift: false,
                ctrl: false,
                alt: false,
                sl: String::new(),
            }));
        }
    }

    /// Returns `true` when pointer travel exceeds the drag start threshold in BOTH CSS pixels and
    /// BYOND logical pixels (`>= 5 px` at 1×, `>= 10 px` at 2×, `>= 15 px` at 3×), preventing tiny
    /// high-DPI hand twitches during rapid shooting/clicking from swallowing `Click` into `MouseDrop`.
    pub(super) fn exceeds_drag_threshold(
        active: &ActiveStageButton,
        x: f64,
        y: f64,
        logical: [f32; 2],
    ) -> bool {
        let dist_css = (x - active.start_x).hypot(y - active.start_y);
        let dist_logical = f64::from(
            (logical[0] - active.start_logical[0]).hypot(logical[1] - active.start_logical[1]),
        );
        dist_css > crate::scene::flatten::DRAG_START_THRESHOLD_PX
            && dist_logical > crate::scene::flatten::DRAG_START_THRESHOLD_PX
    }

    /// Complete a matching button release with BYOND/Web-accurate packet ordering:
    /// - Drag release: `MouseDrop` -> `MouseUp` (server looks up `mouse_down` during `MouseDrop`).
    /// - Click release: `MouseUp` -> `Click` [-> `DblClick`] so SS13's `/client/MouseUp`
    ///   `COMPONENT_CLIENT_MOUSEUP_INTERCEPT` (`automatic_fire`) cancels THIS click rather than
    ///   leaving `click_intercept_time` dangling to swallow the next rapid click.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_button_up(
        &mut self,
        button: i32,
        id: u64,
        ix: i32,
        iy: i32,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        if !self
            .active_button
            .as_ref()
            .is_some_and(|active| active.button_num == button)
        {
            return;
        }
        self.drag_ghost = None;
        let active = self.active_button.take().unwrap();
        if active.dragging {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseDrop {
                id,
                ix,
                iy,
                button: active.button_name,
                shift,
                ctrl,
                alt,
                sl: sl.clone(),
            }));
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id,
                ix,
                iy,
                button: active.button_name,
                shift,
                ctrl,
                alt,
                sl,
            }));
        } else {
            actions.push(WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id,
                ix,
                iy,
                button: active.button_name,
                shift,
                ctrl,
                alt,
                sl: sl.clone(),
            }));
            self.push_click_packets(
                id,
                ix,
                iy,
                active.button_num,
                active.button_name,
                shift,
                ctrl,
                alt,
                &sl,
                now_ms,
                actions,
            );
        }
    }
}

impl Default for StagePointerState {
    fn default() -> Self {
        Self {
            interaction_lens: Default::default(),
            lens_key_down: false,
            hover_id: 0,
            last_move_send_ms: f64::NEG_INFINITY,
            last_move_sent: None,
            active_button: None,
            drag_ghost: None,
            popup_press: false,
            popup_menus_enabled: true,
            next_context_menu_req: 1,
            last_click_ms: f64::NEG_INFINITY,
            last_click_id: 0,
            last_click_btn: -1,
        }
    }
}

impl DmrunApp {
    pub(super) fn replay_camera_key(&self, key: &str) {
        let (dx, dy) = match key.to_ascii_uppercase().as_str() {
            "W" | "NORTH" => (0, 1),
            "S" | "SOUTH" => (0, -1),
            "A" | "WEST" => (-1, 0),
            "D" | "EAST" => (1, 0),
            _ => return,
        };
        if let Some(player) = &self.replay.playback {
            player.control(serde_json::json!({"action":"camera","dx":dx,"dy":dy}));
        }
    }
}

#[test]
fn lens_shortcut_consumes_repeats_and_preserves_pointer() {
    let mut state = StagePointerState::default();
    state.hover_id = 123;
    state.interaction_lens.cursor_x = 77;
    assert!(!state.lens_shortcut("down", false, false));
    assert!(state.lens_shortcut("down", true, false));
    assert!(state.lens_shortcut("down", true, true));
    assert!(state.lens_shortcut("up", false, false));
    assert!(state.interaction_lens.active);
    assert!(state.lens_shortcut("down", true, false));
    assert!(!state.interaction_lens.active);
    assert_eq!(state.hover_id, 123);
    assert_eq!(state.interaction_lens.cursor_x, 77);
}
