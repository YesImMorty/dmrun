use super::*;
#[derive(Debug, Clone, Copy, PartialEq)]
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
    pub(super) down_hit_is_actor: bool,
    pub(super) down_target: (u64, i32, i32, String),
}

#[derive(Debug, Clone)]
pub(super) struct StagePointerState {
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
    pub(super) last_click_pos: Option<(f64, f64)>,
}

impl StagePointerState {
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
    #[cfg(test)]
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
        self.push_click_packets_at(
            id, ix, iy, button_num, button_name, shift, ctrl, alt, sl, None, now_ms, actions,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_click_packets_at(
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
        click_pos: Option<(f64, f64)>,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let same_spot = match (click_pos, self.last_click_pos) {
            (Some((x1, y1)), Some((x0, y0))) => (x1 - x0).hypot(y1 - y0) <= 8.0,
            _ => false,
        };
        let is_double = id != 0
            && (id == self.last_click_id || same_spot)
            && button_num == self.last_click_btn
            && (now_ms - self.last_click_ms) <= 500.0;
        if is_double {
            self.last_click_ms = f64::NEG_INFINITY;
            self.last_click_id = 0;
            self.last_click_btn = -1;
            self.last_click_pos = None;
        } else {
            self.last_click_ms = now_ms;
            self.last_click_id = id;
            self.last_click_btn = button_num;
            self.last_click_pos = click_pos;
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
            control: None,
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
                control: None,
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
                control: None,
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

    /// Returns `true` when `hit` landed on a non-HUD world actor (`rank >= 1`, i.e. mob/obj,
    /// excluding floor/wall turfs `rank == 0` and screen HUD elements).
    pub(super) fn is_world_actor_hit(
        hit: &crate::scene::HitResult,
        view: Option<&DecodedView>,
    ) -> bool {
        !hit.screen
            && hit.id != 0
            && view.is_some_and(|v| v.atoms.iter().any(|a| a.id == hit.id && a.rank >= 1))
    }

    /// Preserve a non-drag `Click` on a moving world actor (`rank >= 1`) when the sprite glides
    /// out from under a nearly stationary cursor between `"down"` and `"up"`, causing `"up"`
    /// hit-testing to fall through to empty space (`id == 0`) or a turf (`rank == 0`).
    pub(super) fn resolve_preserved_actor_click(
        &self,
        button: i32,
        x: f64,
        y: f64,
        up_hit: Option<&crate::scene::HitResult>,
        view: Option<&DecodedView>,
    ) -> Option<(u64, i32, i32, String)> {
        let active = self.active_button.as_ref()?;
        if active.button_num != button || active.dragging || !active.down_hit_is_actor {
            return None;
        }
        let down_id = active.down_target.0;
        if down_id == 0 {
            return None;
        }
        let dist_css = (x - active.start_x).hypot(y - active.start_y);
        if dist_css > crate::scene::flatten::DRAG_START_THRESHOLD_PX {
            return None;
        }
        let fell_through = match up_hit {
            None => true,
            Some(h) if h.screen => false,
            Some(h) if h.id == 0 => true,
            Some(h) => view
                .and_then(|v| v.atoms.iter().find(|a| a.id == h.id))
                .is_some_and(|a| a.rank == 0),
        };
        if !fell_through {
            return None;
        }
        let still_present =
            view.is_some_and(|v| v.atoms.iter().any(|a| a.id == down_id && a.rank >= 1));
        still_present.then(|| active.down_target.clone())
    }

    /// Complete a matching button release with BYOND/Web-accurate packet ordering:
    /// - Drag release: `MouseDrop` -> `MouseUp` (server looks up `mouse_down` during `MouseDrop`).
    /// - Click release: `MouseUp` -> `Click` [-> `DblClick`] so SS13's `/client/MouseUp`
    ///   `COMPONENT_CLIENT_MOUSEUP_INTERCEPT` (`automatic_fire`) cancels THIS click rather than
    ///   leaving `click_intercept_time` dangling to swallow the next rapid click.
    #[cfg(test)]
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
        self.finish_button_up_with_click_override(
            button, id, ix, iy, shift, ctrl, alt, sl, None, now_ms, actions,
        );
    }

    /// Variant of [`Self::finish_button_up`] allowing a non-drag click to preserve a moving
    /// world actor hit captured on `"down"` when `"up"` fell through to the floor behind it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_button_up_with_click_override(
        &mut self,
        button: i32,
        id: u64,
        ix: i32,
        iy: i32,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        click_override: Option<(u64, i32, i32, String)>,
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
                control: None,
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
                control: None,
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
                control: None,
            }));
            let (cid, cix, ciy, csl) = click_override.unwrap_or((id, ix, iy, sl));
            self.push_click_packets_at(
                cid,
                cix,
                ciy,
                active.button_num,
                active.button_name,
                shift,
                ctrl,
                alt,
                &csl,
                Some((active.start_x, active.start_y)),
                now_ms,
                actions,
            );
        }
    }
}

impl Default for StagePointerState {
    fn default() -> Self {
        Self {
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
            last_click_pos: None,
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
