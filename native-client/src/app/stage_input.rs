use super::*;

/// BYOND-accurate 1/64 s (`15.625 ms`) pointer-move coalescing interval for hover sweeps.
pub const MAP_HOVER_COALESCE_INTERVAL: Duration = Duration::from_nanos(15_625_000);
/// BYOND-accurate 1/64 s (`15.625 ms`) pointer-move coalescing interval in milliseconds.
pub const MAP_HOVER_COALESCE_MS: f64 = 1000.0 / 64.0;

/// Last known cursor coordinate and modifier state while the pointer rests over the map stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoverCursorSample {
    pub x: f64,
    pub y: f64,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// Resolved map or HUD atom hit under the cursor for hover transitions & status-bar naming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverPick {
    pub id: u64,
    pub name: Option<String>,
    pub ix: i32,
    pub iy: i32,
    pub vx: Option<i32>,
    pub vy: Option<i32>,
    pub is_hud: bool,
    pub sl: String,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// Side effects produced by a [`MapHover`] transition: outbound wire packets plus an optional
/// deduplicated status-bar hover name update (`Some(Some(name))` or `Some(None)` to clear).
#[derive(Debug, Clone, Default)]
pub struct HoverOutcome {
    pub packets: Vec<ClientPacket>,
    pub status_name_update: Option<Option<String>>,
}

/// Map hover state machine implementing:
/// - BYOND-accurate 1/64 s (`15.625 ms`) `MouseMove` coalescing with trailing-edge delivery so
///   high-polling-rate (e.g. 1000 Hz) mice never flood the server with redundant hover packets.
/// - Immediate `MouseExited` / `MouseEntered` + status-bar hover name updates whenever the target
///   atom changes so hover transitions remain snappy.
/// - Stationary-cursor re-picking whenever a newly rendered frame moves or glides an atom beneath
///   an unmoving pointer.
#[derive(Debug, Clone)]
pub struct MapHover {
    cursor: Option<HoverCursorSample>,
    hovered_id: u64,
    hovered_name: Option<String>,
    last_move_sent: Option<(u64, i32, i32, Option<i32>, Option<i32>)>,
    last_move_emit_ms: f64,
    pending_move: Option<HoverPick>,
    last_repick_ms: f64,
    last_repick_view_rev: u64,
    repick_needed: bool,
}

impl Default for MapHover {
    fn default() -> Self {
        Self::new()
    }
}

impl MapHover {
    pub fn new() -> Self {
        Self {
            cursor: None,
            hovered_id: 0,
            hovered_name: None,
            last_move_sent: None,
            last_move_emit_ms: f64::NEG_INFINITY,
            pending_move: None,
            last_repick_ms: f64::NEG_INFINITY,
            last_repick_view_rev: 0,
            repick_needed: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    #[inline]
    pub fn cursor(&self) -> Option<HoverCursorSample> {
        self.cursor
    }

    #[inline]
    pub fn hovered_id(&self) -> u64 {
        self.hovered_id
    }

    #[inline]
    pub fn hovered_name(&self) -> Option<&str> {
        self.hovered_name.as_deref()
    }

    #[inline]
    pub fn has_pending_move(&self) -> bool {
        self.pending_move.is_some()
    }

    /// Synchronize an externally mutated `hover_id` (e.g. legacy test harness hooks).
    #[inline]
    pub(super) fn sync_external_hover_id(&mut self, id: u64) {
        if self.hovered_id != id {
            self.hovered_id = id;
            if id == 0 {
                self.hovered_name = None;
                self.last_move_sent = None;
                self.pending_move = None;
            }
        }
    }

    /// Mark that a new view, stage geometry change, or post-drag release should re-pick the
    /// hovered atom beneath a stationary cursor on the next rendered frame.
    #[inline]
    pub fn mark_scene_dirty(&mut self) {
        if self.cursor.is_some() {
            self.repick_needed = true;
        }
    }

    /// Clear any buffered trailing-edge `MouseMove` (e.g. when a button press or drag begins).
    #[inline]
    pub fn clear_pending_move(&mut self) {
        self.pending_move = None;
    }

    fn update_status_name(&mut self, next_name: Option<String>, out: &mut HoverOutcome) {
        let normalized = next_name.filter(|s| !s.trim().is_empty());
        if self.hovered_name != normalized {
            self.hovered_name = normalized.clone();
            out.status_name_update = Some(normalized);
        }
    }

    /// Clear cursor and emit `MouseExited` + status-bar clear when the pointer leaves the map.
    pub fn on_pointer_leave(
        &mut self,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
    ) -> HoverOutcome {
        let mut out = HoverOutcome::default();
        self.cursor = None;
        self.last_move_sent = None;
        self.pending_move = None;
        self.repick_needed = false;
        if self.hovered_id != 0 {
            let prev = self.hovered_id;
            self.hovered_id = 0;
            out.packets.push(ClientPacket::MouseExited {
                id: prev,
                ix: 16,
                iy: 16,
                vx: None,
                vy: None,
                button: "left",
                shift,
                ctrl,
                alt,
                sl,
                control: None,
            });
        }
        self.update_status_name(None, &mut out);
        out
    }

    /// Emit `MouseExited` when the previously hovered atom disappeared from the world view and
    /// no live cursor position is known for a full re-pick.
    pub fn on_target_vanished(&mut self) -> HoverOutcome {
        let mut out = HoverOutcome::default();
        self.last_move_sent = None;
        self.pending_move = None;
        if self.hovered_id != 0 {
            let prev = self.hovered_id;
            self.hovered_id = 0;
            out.packets.push(ClientPacket::MouseExited {
                id: prev,
                ix: 16,
                iy: 16,
                vx: None,
                vy: None,
                button: "left",
                shift: false,
                ctrl: false,
                alt: false,
                sl: String::new(),
                control: None,
            });
        }
        self.update_status_name(None, &mut out);
        out
    }

    /// Process a pointer enter/move over the map stage:
    /// - Target changes (`pick.id != hovered_id`) emit `MouseExited` / `MouseEntered` and update
    ///   status-bar hover names immediately (snappy target transitions).
    /// - Same-target cursor motion is deduplicated and coalesced to 1/64 s (`15.625 ms`), storing
    ///   only the latest cursor coordinate for trailing-edge delivery in [`Self::flush_pending_move`].
    pub fn on_pointer_move(
        &mut self,
        cursor: HoverCursorSample,
        pick: HoverPick,
        now_ms: f64,
        view_rev: u64,
        allow_move_packet: bool,
    ) -> HoverOutcome {
        let mut out = HoverOutcome::default();
        self.cursor = Some(cursor);
        self.repick_needed = false;
        self.last_repick_ms = now_ms;
        self.last_repick_view_rev = view_rev;

        if pick.id != self.hovered_id {
            let prev = self.hovered_id;
            self.hovered_id = pick.id;
            self.pending_move = None;
            if prev != 0 {
                out.packets.push(ClientPacket::MouseExited {
                    id: prev,
                    ix: pick.ix,
                    iy: pick.iy,
                    vx: pick.vx,
                    vy: pick.vy,
                    button: "left",
                    shift: pick.shift,
                    ctrl: pick.ctrl,
                    alt: pick.alt,
                    sl: pick.sl.clone(),
                    control: None,
                });
            }
            if pick.id != 0 {
                out.packets.push(ClientPacket::MouseEntered {
                    id: pick.id,
                    ix: pick.ix,
                    iy: pick.iy,
                    vx: pick.vx,
                    vy: pick.vy,
                    button: "left",
                    shift: pick.shift,
                    ctrl: pick.ctrl,
                    alt: pick.alt,
                    sl: pick.sl.clone(),
                    control: None,
                });
                self.last_move_sent = Some((pick.id, pick.ix, pick.iy, pick.vx, pick.vy));
                self.last_move_emit_ms = now_ms;
                self.update_status_name(pick.name, &mut out);
            } else {
                self.last_move_sent = None;
                self.update_status_name(None, &mut out);
            }
            return out;
        }

        // Same target atom: keep status-bar hover name current even if the atom was renamed.
        let next_name = if pick.id != 0 { pick.name.clone() } else { None };
        self.update_status_name(next_name, &mut out);

        if pick.id == 0 || !allow_move_packet {
            self.pending_move = None;
            return out;
        }

        let key = (pick.id, pick.ix, pick.iy, pick.vx, pick.vy);
        if self.last_move_sent == Some(key) {
            self.pending_move = None;
            return out;
        }

        if now_ms - self.last_move_emit_ms >= MAP_HOVER_COALESCE_MS {
            self.last_move_emit_ms = now_ms;
            self.last_move_sent = Some(key);
            self.pending_move = None;
            out.packets.push(ClientPacket::MouseMove {
                id: pick.id,
                ix: pick.ix,
                iy: pick.iy,
                vx: pick.vx,
                vy: pick.vy,
                button: "left",
                shift: pick.shift,
                ctrl: pick.ctrl,
                alt: pick.alt,
                sl: pick.sl,
                control: None,
            });
        } else {
            self.pending_move = Some(pick);
        }
        out
    }

    /// Flush any coalesced trailing-edge `MouseMove` once the 1/64 s (`15.625 ms`) window elapses.
    pub fn flush_pending_move(&mut self, now_ms: f64, allow_move_packet: bool) -> HoverOutcome {
        let mut out = HoverOutcome::default();
        if !allow_move_packet {
            self.pending_move = None;
            return out;
        }
        let Some(pending) = self.pending_move.as_ref() else {
            return out;
        };
        if pending.id == 0 || pending.id != self.hovered_id {
            self.pending_move = None;
            return out;
        }
        let key = (pending.id, pending.ix, pending.iy, pending.vx, pending.vy);
        if self.last_move_sent == Some(key) {
            self.pending_move = None;
            return out;
        }
        if now_ms - self.last_move_emit_ms < MAP_HOVER_COALESCE_MS {
            return out;
        }
        let pending = self.pending_move.take().expect("checked pending_move");
        self.last_move_emit_ms = now_ms;
        self.last_move_sent = Some(key);
        out.packets.push(ClientPacket::MouseMove {
            id: pending.id,
            ix: pending.ix,
            iy: pending.iy,
            vx: pending.vx,
            vy: pending.vy,
            button: "left",
            shift: pending.shift,
            ctrl: pending.ctrl,
            alt: pending.alt,
            sl: pending.sl,
            control: None,
        });
        out
    }

    /// Exact wall-clock `Instant` when a buffered trailing-edge hover move becomes eligible to flush.
    #[inline]
    pub fn next_flush_at(&self, now: Instant, now_ms: f64) -> Option<Instant> {
        self.pending_move.as_ref()?;
        let rem_ms = (self.last_move_emit_ms + MAP_HOVER_COALESCE_MS - now_ms).max(0.0);
        Some(now + Duration::from_secs_f64(rem_ms * 0.001))
    }

    /// Decide whether a newly rendered frame should re-pick the hovered atom under a stationary cursor.
    ///
    /// Always returns `true` on a new `view_rev` or geometry invalidation, and paces continuous
    /// glide/animation re-picks at 1/64 s (`15.625 ms`) so stationary hover tracks moving mobs
    /// smoothly without spamming hit-tests at 240 Hz.
    #[inline]
    pub fn should_repick_on_frame(&self, view_rev: u64, frame_changed: bool, now_ms: f64) -> bool {
        if self.cursor.is_none() {
            return false;
        }
        if self.repick_needed || view_rev != self.last_repick_view_rev {
            return true;
        }
        frame_changed && (now_ms - self.last_repick_ms >= MAP_HOVER_COALESCE_MS)
    }

    /// Apply the result of re-picking the hovered atom underneath a **stationary** cursor after
    /// a new rendered frame arrives or atoms glide/move beneath the pointer.
    ///
    /// Emits `MouseExited` / `MouseEntered` and updates status-bar hover names whenever the atom
    /// beneath the cursor changed, without emitting redundant `MouseMove` packets when stationary.
    pub fn apply_stationary_repick(
        &mut self,
        pick: HoverPick,
        view_rev: u64,
        now_ms: f64,
    ) -> HoverOutcome {
        let mut out = HoverOutcome::default();
        self.repick_needed = false;
        self.last_repick_view_rev = view_rev;
        self.last_repick_ms = now_ms;

        if pick.id != self.hovered_id {
            let prev = self.hovered_id;
            self.hovered_id = pick.id;
            self.pending_move = None;
            if prev != 0 {
                out.packets.push(ClientPacket::MouseExited {
                    id: prev,
                    ix: pick.ix,
                    iy: pick.iy,
                    vx: pick.vx,
                    vy: pick.vy,
                    button: "left",
                    shift: pick.shift,
                    ctrl: pick.ctrl,
                    alt: pick.alt,
                    sl: pick.sl.clone(),
                    control: None,
                });
            }
            if pick.id != 0 {
                out.packets.push(ClientPacket::MouseEntered {
                    id: pick.id,
                    ix: pick.ix,
                    iy: pick.iy,
                    vx: pick.vx,
                    vy: pick.vy,
                    button: "left",
                    shift: pick.shift,
                    ctrl: pick.ctrl,
                    alt: pick.alt,
                    sl: pick.sl,
                    control: None,
                });
                self.last_move_sent = Some((pick.id, pick.ix, pick.iy, pick.vx, pick.vy));
                self.last_move_emit_ms = now_ms;
                self.update_status_name(pick.name, &mut out);
            } else {
                self.last_move_sent = None;
                self.update_status_name(None, &mut out);
            }
        } else {
            let next_name = if pick.id != 0 { pick.name } else { None };
            self.update_status_name(next_name, &mut out);
        }
        out
    }
}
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
    pub(super) track_buttons: bool,
    pub(super) start_x: f64,
    pub(super) start_y: f64,
    pub(super) start_logical: [f32; 2],
    pub(super) press_started_ms: f64,
    pub(super) dragging: bool,
    pub(super) last_drag_ms: f64,
    pub(super) last_target: (u64, i32, i32, String),
    pub(super) down_hit_is_actor: bool,
    pub(super) down_target: (u64, i32, i32, String),
}

#[derive(Debug, Clone)]
pub(super) struct PendingMouseMove {
    pub(super) dedup_pos: (u64, i32, i32),
    pub(super) is_hud: bool,
    pub(super) packet: ClientPacket,
}

#[derive(Debug, Clone)]
pub(super) struct StagePointerState {
    pub(super) hover_id: u64,
    pub(super) hover: MapHover,
    pub(super) last_move_send_ms: f64,
    pub(super) last_move_sent: Option<(u64, i32, i32)>,
    pub(super) pending_move: Option<PendingMouseMove>,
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
    #[cfg(test)]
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

    /// Emit `ClientPacket::MouseMove` immediately when outside the pacing window, or record the
    /// latest cursor position so `flush_pending_mouse_move` delivers the final resting sample
    /// once the 50 ms (HUD) / 100 ms (world) interval elapses.
    #[cfg(test)]
    pub(super) fn queue_or_send_mouse_move(
        &mut self,
        id: u64,
        key_x: i32,
        key_y: i32,
        is_hud: bool,
        now_ms: f64,
        packet: ClientPacket,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        if id == 0 {
            self.pending_move = None;
            return;
        }
        let pos = (id, key_x, key_y);
        if self.last_move_sent == Some(pos) {
            self.pending_move = None;
            return;
        }
        if self.should_send_mouse_move(id, key_x, key_y, is_hud, now_ms) {
            self.pending_move = None;
            actions.push(WorkspaceAction::SendPacket(packet));
        } else {
            self.pending_move = Some(PendingMouseMove {
                dedup_pos: pos,
                is_hud,
                packet,
            });
        }
    }

    /// Deliver any deferred trailing-edge `ClientPacket::MouseMove` once its pacing interval has
    /// elapsed (matching the Web client's trailing throttle so scope panning never stops short).
    pub(super) fn flush_pending_mouse_move(
        &mut self,
        now_ms: f64,
        actions: &mut Vec<WorkspaceAction>,
    ) -> bool {
        if self.active_button.is_some() {
            self.pending_move = None;
            return false;
        }
        let Some(pending) = self.pending_move.as_ref() else {
            return false;
        };
        if pending.dedup_pos.0 == 0 || self.last_move_sent == Some(pending.dedup_pos) {
            self.pending_move = None;
            return false;
        }
        let min_interval_ms = if pending.is_hud { 50.0 } else { 100.0 };
        if now_ms - self.last_move_send_ms < min_interval_ms {
            return false;
        }
        let pending = self.pending_move.take().expect("checked pending_move");
        self.last_move_send_ms = now_ms;
        self.last_move_sent = Some(pending.dedup_pos);
        actions.push(WorkspaceAction::SendPacket(pending.packet));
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

    /// DOM `MouseEvent.buttons` bitmask for a `MouseEvent.button` index
    /// (`0` = left -> 1, `1` = middle -> 4, `2` = right -> 2).
    #[inline]
    pub(super) fn button_bitmask(button_num: i32) -> u32 {
        match button_num {
            0 => 1,
            1 => 4,
            2 => 2,
            _ => 0,
        }
    }

    /// Returns `true` when `buttons` proves `active` is no longer physically held.
    /// Synthetic callers that omit `buttons` (`0`) without `track_buttons` return `false`
    /// so chorded-press tests without `buttons` remain intact.
    #[inline]
    pub(super) fn is_button_released(active: &ActiveStageButton, buttons: u32) -> bool {
        let mask = Self::button_bitmask(active.button_num);
        mask != 0 && (buttons > 0 || active.track_buttons) && (buttons & mask) == 0
    }

    /// Returns `true` during pointer motion when an active press that observed real DOM
    /// `buttons` bits is no longer reported as pressed (missed `pointerup`).
    #[inline]
    pub(super) fn is_active_button_stale(&self, buttons: u32) -> bool {
        self.active_button.as_ref().is_some_and(|active| {
            let mask = Self::button_bitmask(active.button_num);
            active.track_buttons && mask != 0 && (buttons & mask) == 0
        })
    }

    /// Cancel any active pointer press (focus loss, Escape, `pointercancel`) by emitting a clean
    /// `MouseUp` without synthesizing `Click` or `MouseDrop`.
    pub(super) fn cancel_active_button(&mut self, actions: &mut Vec<WorkspaceAction>) {
        self.drag_ghost = None;
        self.popup_press = false;
        self.pending_move = None;
        self.hover.clear_pending_move();
        self.hover.mark_scene_dirty();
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
            hover: MapHover::new(),
            last_move_send_ms: f64::NEG_INFINITY,
            last_move_sent: None,
            pending_move: None,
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
    /// Reconcile cached `winit` pointer button & modifier flags against an authoritative OS
    /// snapshot so buttons or modifiers released outside the main HWND never stick.
    pub(super) fn reconcile_pointer_mods(
        &mut self,
        kind: WebViewMouseEventKind,
        os: OsPointerState,
    ) {
        self.pointer_mods = reconcile_pointer_mods_with_os(self.pointer_mods, kind, os);
        if !self.pointer_mods.left_button {
            self.pending_window_drag = false;
        }
    }

    /// Clear all cached pointer button/modifier flags and cancel any active stage pointer press
    /// (emitting `MouseUp` without synthesizing `Click`/`MouseDrop`), e.g. when focus moves from
    /// the main window to an owned standalone TGUI popout window.
    pub(super) fn clear_pointer_state_on_focus_loss(&mut self, actions: &mut Vec<WorkspaceAction>) {
        self.pointer_mods = WebViewModifierKeys::default();
        self.key_mods_alt = false;
        self.pending_window_drag = false;
        let had_ghost = self.stage_pointer.drag_ghost.is_some();
        self.stage_pointer.cancel_active_button(actions);
        if had_ghost {
            self.swapchain_dirty = true;
        }
    }

    /// Release all held keyboard keys, cached pointer button/modifier flags, and any active
    /// stage pointer press when the native window loses focus so inputs never wedge.
    pub(super) fn release_input_on_focus_loss(&mut self, actions: &mut Vec<WorkspaceAction>) {
        self.clear_pointer_state_on_focus_loss(actions);
        self.workspace.release_all_keys(actions);
        self.flush_workspace_macro_side_effects();
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_cursor(x: f64, y: f64) -> HoverCursorSample {
        HoverCursorSample {
            x,
            y,
            shift: false,
            ctrl: false,
            alt: false,
        }
    }

    fn mk_pick(id: u64, name: Option<&str>, ix: i32, iy: i32) -> HoverPick {
        HoverPick {
            id,
            name: name.map(str::to_string),
            ix,
            iy,
            vx: None,
            vy: None,
            is_hud: false,
            sl: format!("1:{ix},1:{iy}"),
            shift: false,
            ctrl: false,
            alt: false,
        }
    }

    #[test]
    fn map_hover_coalesces_1000hz_sweeps_to_1_64s_while_target_changes_are_immediate() {
        let mut hover = MapHover::new();

        // 1. Initial entry onto atom 10 emits MouseEntered immediately and updates status name.
        let out = hover.on_pointer_move(
            mk_cursor(10.0, 10.0),
            mk_pick(10, Some("steel floor"), 10, 10),
            100.0,
            1,
            true,
        );
        assert_eq!(out.packets.len(), 1);
        assert!(matches!(
            out.packets[0],
            ClientPacket::MouseEntered { id: 10, ix: 10, iy: 10, .. }
        ));
        assert_eq!(out.status_name_update, Some(Some("steel floor".to_string())));

        // 2. Simulate a 1000 Hz gaming mouse sweeping across 14 pixels on atom 10 within 14 ms
        //    (inside the 1/64 s = 15.625 ms window): zero MouseMove packets emitted immediately!
        for step in 1..=14 {
            let t = 100.0 + f64::from(step);
            let out = hover.on_pointer_move(
                mk_cursor(10.0 + f64::from(step), 10.0),
                mk_pick(10, Some("steel floor"), 10 + step, 10),
                t,
                1,
                true,
            );
            assert!(
                out.packets.is_empty(),
                "1000 Hz sweep inside 1/64 s window must coalesce at step {step}"
            );
            assert!(out.status_name_update.is_none());
        }
        assert!(hover.has_pending_move());

        // Still inside 15.625 ms window at 115.0 ms -> trailing flush defers.
        assert!(hover.flush_pending_move(115.0, true).packets.is_empty());

        // At 100.0 + 15.625 ms -> trailing edge flushes ONLY the final resting coordinate (24, 10)!
        let flushed = hover.flush_pending_move(100.0 + MAP_HOVER_COALESCE_MS, true);
        assert_eq!(flushed.packets.len(), 1);
        assert!(matches!(
            flushed.packets[0],
            ClientPacket::MouseMove { id: 10, ix: 24, iy: 10, .. }
        ));
        assert!(!hover.has_pending_move());

        // 3. Target change onto atom 20 just 2 ms later (well inside 15.625 ms) fires
        //    MouseExited(10) + MouseEntered(20) + status name update IMMEDIATELY!
        let snap = hover.on_pointer_move(
            mk_cursor(32.0, 10.0),
            mk_pick(20, Some("security officer"), 1, 10),
            100.0 + MAP_HOVER_COALESCE_MS + 2.0,
            1,
            true,
        );
        assert_eq!(snap.packets.len(), 2);
        assert!(matches!(
            snap.packets[0],
            ClientPacket::MouseExited { id: 10, .. }
        ));
        assert!(matches!(
            snap.packets[1],
            ClientPacket::MouseEntered { id: 20, .. }
        ));
        assert_eq!(
            snap.status_name_update,
            Some(Some("security officer".to_string()))
        );
    }

    #[test]
    fn map_hover_stationary_cursor_repicks_when_new_atom_moves_under_cursor() {
        let mut hover = MapHover::new();

        // Cursor settles over floor (id=10) at view_rev=1.
        let _ = hover.on_pointer_move(
            mk_cursor(16.0, 16.0),
            mk_pick(10, Some("floor"), 16, 16),
            100.0,
            1,
            true,
        );
        assert_eq!(hover.hovered_id(), 10);
        assert_eq!(hover.hovered_name(), Some("floor"));

        // Unchanged frame with same view_rev -> no re-pick needed.
        assert!(!hover.should_repick_on_frame(1, false, 105.0));

        // New view_rev=2 arrives -> stationary re-pick triggers immediately!
        assert!(hover.should_repick_on_frame(2, true, 105.0));
        let repick = hover.apply_stationary_repick(
            mk_pick(42, Some("medical crate"), 16, 16),
            2,
            105.0,
        );
        assert_eq!(repick.packets.len(), 2);
        assert!(matches!(
            repick.packets[0],
            ClientPacket::MouseExited { id: 10, .. }
        ));
        assert!(matches!(
            repick.packets[1],
            ClientPacket::MouseEntered { id: 42, .. }
        ));
        assert_eq!(
            repick.status_name_update,
            Some(Some("medical crate".to_string()))
        );
        assert_eq!(hover.hovered_id(), 42);
        assert_eq!(hover.hovered_name(), Some("medical crate"));

        // Continuous glide on same view_rev paces stationary re-pick at 1/64 s (15.625 ms).
        assert!(!hover.should_repick_on_frame(2, true, 110.0));
        assert!(hover.should_repick_on_frame(2, true, 105.0 + MAP_HOVER_COALESCE_MS));

        // Atom glides back out from under stationary cursor -> floor re-entered, no spurious MouseMove.
        let back = hover.apply_stationary_repick(
            mk_pick(10, Some("floor"), 16, 16),
            2,
            105.0 + MAP_HOVER_COALESCE_MS,
        );
        assert_eq!(back.packets.len(), 2);
        assert!(matches!(
            back.packets[0],
            ClientPacket::MouseExited { id: 42, .. }
        ));
        assert!(matches!(
            back.packets[1],
            ClientPacket::MouseEntered { id: 10, .. }
        ));
        assert_eq!(back.status_name_update, Some(Some("floor".to_string())));

        // Pointer leaves stage -> emits MouseExited and clears status name.
        let leave = hover.on_pointer_leave(false, false, false, "1:16,1:16".into());
        assert_eq!(leave.packets.len(), 1);
        assert!(matches!(
            leave.packets[0],
            ClientPacket::MouseExited { id: 10, .. }
        ));
        assert_eq!(leave.status_name_update, Some(None));
        assert!(hover.cursor().is_none());
        assert!(!hover.should_repick_on_frame(3, true, 200.0));
    }

    #[test]
    fn focus_loss_clears_all_pointer_modifiers_alt_and_active_button() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.pointer_mods = WebViewModifierKeys {
            left_button: true,
            right_button: true,
            middle_button: true,
            xbutton1: true,
            xbutton2: true,
            shift: true,
            ctrl: true,
        };
        app.key_mods_alt = true;
        app.pending_window_drag = true;
        app.stage_pointer.popup_press = true;
        app.stage_pointer.active_button = Some(ActiveStageButton {
            button_num: 2,
            button_name: "right",
            track_buttons: true,
            start_x: 16.0,
            start_y: 16.0,
            start_logical: [16.0, 16.0],
            press_started_ms: 100.0,
            dragging: false,
            last_drag_ms: f64::NEG_INFINITY,
            last_target: (101, 16, 16, "1:16,1:16".into()),
            down_hit_is_actor: false,
            down_target: (101, 16, 16, "1:16,1:16".into()),
        });

        let mut actions = Vec::new();
        app.release_input_on_focus_loss(&mut actions);

        assert_eq!(app.pointer_mods, WebViewModifierKeys::default());
        assert!(!app.key_mods_alt);
        assert!(!app.pending_window_drag);
        assert!(app.stage_pointer.active_button.is_none());
        assert!(app.stage_pointer.drag_ghost.is_none());
        assert!(!app.stage_pointer.popup_press);
        assert!(actions.iter().any(|a| matches!(
            a,
            WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id: 0,
                button: "right",
                ..
            })
        )));
    }

    #[test]
    fn clear_pointer_state_on_focus_loss_clears_popout_transition_state() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.pointer_mods = WebViewModifierKeys {
            left_button: true,
            right_button: true,
            middle_button: true,
            xbutton1: false,
            xbutton2: false,
            shift: true,
            ctrl: true,
        };
        app.key_mods_alt = true;
        app.pending_window_drag = true;
        app.stage_pointer.active_button = Some(ActiveStageButton {
            button_num: 0,
            button_name: "left",
            track_buttons: true,
            start_x: 32.0,
            start_y: 32.0,
            start_logical: [32.0, 32.0],
            press_started_ms: 50.0,
            dragging: false,
            last_drag_ms: f64::NEG_INFINITY,
            last_target: (42, 16, 16, "2:16,2:16".into()),
            down_hit_is_actor: true,
            down_target: (42, 16, 16, "2:16,2:16".into()),
        });

        let mut actions = Vec::new();
        app.clear_pointer_state_on_focus_loss(&mut actions);

        assert_eq!(app.pointer_mods, WebViewModifierKeys::default());
        assert!(!app.key_mods_alt);
        assert!(!app.pending_window_drag);
        assert!(app.stage_pointer.active_button.is_none());
        assert!(matches!(
            actions.as_slice(),
            [WorkspaceAction::SendPacket(ClientPacket::MouseUp {
                id: 0,
                button: "left",
                ..
            })]
        ));
    }

    #[test]
    fn reconcile_pointer_mods_unblocks_stuck_right_button_and_ctrl_before_left_click() {
        let mut app = DmrunApp::new(LaunchOptions {
            headless_gpu: true,
            ..Default::default()
        })
        .expect("init app");
        app.pointer_mods = WebViewModifierKeys {
            left_button: true,
            right_button: true,
            middle_button: true,
            xbutton1: false,
            xbutton2: false,
            shift: true,
            ctrl: true,
        };
        app.pending_window_drag = true;

        // Cursor returns to main HWND with all buttons and modifiers physically released.
        app.reconcile_pointer_mods(WebViewMouseEventKind::Move, OsPointerState::default());
        assert_eq!(app.pointer_mods, WebViewModifierKeys::default());
        assert!(!app.pending_window_drag);

        // Even if CursorMoved was skipped and MouseInput(Pressed, Left) arrived while stale
        // right_button + ctrl were still set, reconciling Down(Left) keeps ONLY left_button.
        app.pointer_mods = WebViewModifierKeys {
            left_button: true,
            right_button: true,
            middle_button: false,
            xbutton1: false,
            xbutton2: false,
            shift: true,
            ctrl: true,
        };
        app.reconcile_pointer_mods(
            WebViewMouseEventKind::Down(WebViewMouseButton::Left),
            OsPointerState {
                left_button: true,
                right_button: false,
                middle_button: false,
                xbutton1: false,
                xbutton2: false,
                shift: false,
                ctrl: false,
            },
        );
        assert!(app.pointer_mods.left_button);
        assert!(!app.pointer_mods.right_button);
        assert!(!app.pointer_mods.ctrl);
        assert!(!app.pointer_mods.shift);
    }
}
