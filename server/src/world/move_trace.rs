//! Explicit, anonymous browser movement diagnostics from the game's Move exits.

use serde::Serialize;

use crate::interp::*;
use crate::value::*;

const SUBSCRIPTION_VAR: &str = "dmrun_trace_movement";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Pose {
    pub center: (i32, i32, i32),
    pub step: [i32; 2],
}

struct Attempt {
    tick: u64,
    body: ObjId,
    before: Pose,
}

pub(crate) enum MoveRoute {
    Pixel,
    Grid,
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct TraceMove {
    pub(super) seq: u32,
    pub(super) path: &'static str,
    pub(super) dx: i32,
    pub(super) dy: i32,
}

struct Pending {
    attempt: Attempt,
    after: Pose,
    movement: TraceMove,
}

#[derive(Default)]
pub(crate) struct MoveTrace {
    attempt: Option<Attempt>,
    pending: Option<Pending>,
}

impl MoveTrace {
    pub(super) fn take(&mut self, tick: u64, body: ObjId, from: Option<Pose>, to: Pose) -> Option<TraceMove> {
        let p = self.pending.take()?;
        (p.attempt.tick == tick && p.attempt.body == body && from == Some(p.attempt.before) && p.after == to)
            .then_some(p.movement)
    }
}

impl Vm {
    pub(super) fn subscribe_move_trace(&mut self, client: ObjId, enabled: bool) {
        let Some(conn) = self.clients.get(&client).filter(|c| c.native.is_none()) else { return; };
        let was_enabled = conn.move_trace.is_some();
        if enabled == was_enabled { return; }
        let enabled = enabled && self.has_var(client, SUBSCRIPTION_VAR);
        if enabled {
            if self.set_var(&Value::Ref(client), SUBSCRIPTION_VAR, Value::bool(true)).is_err() { return; }
            self.clients.get_mut(&client).unwrap().move_trace = Some(Box::new(MoveTrace::default()));
        } else if was_enabled {
            self.clear_move_trace(client);
        }
        let _ = self.clients[&client].out.send(serde_json::json!({"t":"movement_trace_status", "enabled":enabled}).to_string());
    }

    pub(crate) fn clear_move_trace(&mut self, client: ObjId) {
        if let Some(conn) = self.clients.get_mut(&client) {
            if conn.move_trace.take().is_some() {
                let _ = self.set_var(&Value::Ref(client), SUBSCRIPTION_VAR, Value::bool(false));
            }
        }
    }

    fn trace_pose(&self, client: ObjId, body: ObjId) -> Option<Pose> {
        if self.client_mob(client)? != body { return None; }
        let eye = self.obj(client)?.vars.get_sym(sym::EYE).and_then(Value::as_ref);
        if eye.is_some_and(|id| id != body) { return None; }
        let mob = self.obj(body)?;
        if self.obj(mob.loc?)?.kind != Kind::Turf { return None; }
        let (sx, sy, ..) = self.atom_bounds_i32(mob);
        Some(Pose { center: self.coords(body)?, step: [sx, sy] })
    }

    pub(crate) fn begin_move_trace(&mut self, client: ObjId, body: ObjId) -> Option<u32> {
        self.clients.get(&client)?.move_trace.as_ref()?;
        let before = self.trace_pose(client, body)?;
        let conn = self.clients.get_mut(&client)?;
        // DM numbers are f32. Limit the token to exactly representable values.
        if conn.move_trace_seq == (1 << 24) - 1 { return None; }
        conn.move_trace_seq += 1;
        conn.move_trace.as_mut()?.attempt = Some(Attempt { tick: self.clock_tick, body, before });
        Some(conn.move_trace_seq)
    }

    pub(crate) fn finish_move_trace(&mut self, client: ObjId, token: u32, route: MoveRoute, accepted: bool) {
        let Some(conn) = self.clients.get_mut(&client) else { return; };
        if conn.move_trace_seq != token { return; }
        let Some(attempt) = conn.move_trace.as_mut().and_then(|t| t.attempt.take()) else { return; };
        if attempt.tick != self.clock_tick { return; }
        let Some(after) = self.trace_pose(client, attempt.body) else { return; };
        if after.center.2 != attempt.before.center.2 { return; }
        let (width, height) = (i32::from(self.icon_size.0), i32::from(self.icon_size.1));
        let dx = (after.center.0 - attempt.before.center.0) * width + after.step[0] - attempt.before.step[0];
        let dy = (after.center.1 - attempt.before.center.1) * height + after.step[1] - attempt.before.step[1];
        if dx.abs() > width || dy.abs() > height { return; }
        let conn = self.clients.get_mut(&client).unwrap();
        if dx == 0 && dy == 0 {
            let path = if accepted { "other" } else { "blocked" };
            let _ = conn.out.send(serde_json::json!({"t":"movement_trace_blocked", "seq":token, "path":path}).to_string());
            return;
        }
        let path = match (route, accepted) {
            (_, false) => "other",
            (MoveRoute::Grid, true) => "grid",
            (MoveRoute::Pixel, true) if after.center == attempt.before.center => "pixel-in-cell",
            (MoveRoute::Pixel, true) => "pixel-cross",
        };
        conn.move_trace.as_mut().unwrap().pending = Some(Pending {
            attempt, after, movement: TraceMove { seq: token, path, dx, dy },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value as Json};
    use std::sync::mpsc;

    #[test]
    fn browser_markers_match_own_view_and_are_consumed_once() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("movement-trace.dme");
        std::fs::write(&dme, "/world\n    maxx = 5\n    maxy = 5\n    maxz = 1\n/client/var/tmp/dmrun_trace_movement = FALSE\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let connect = |vm: &mut Vm, key: &str| {
            let (tx, rx) = mpsc::channel();
            let login = crate::net::Login {
                key: key.into(), locale: "en".into(), address: "127.0.0.1".into(),
                token: String::new(), cid: String::new(), view_delta: true,
            };
            (vm.connect(&login, crate::net::WsOut::from_channel(tx)), rx)
        };
        let messages = |rx: &mpsc::Receiver<String>| -> Vec<Json> {
            rx.try_iter().filter_map(|s| serde_json::from_str(&s).ok()).collect()
        };
        let (client, rx) = connect(&mut vm, "Trace");
        let (other, other_rx) = connect(&mut vm, "Other");
        let body = vm.client_mob(client).unwrap();
        let other_body = vm.client_mob(other).unwrap();
        vm.tick();
        messages(&rx);
        messages(&other_rx);

        assert!(vm.begin_move_trace(client, body).is_none());
        vm.handle_input(client, r#"{"t":"movement_trace","enabled":true}"#);
        assert_eq!(messages(&rx), [json!({"t":"movement_trace_status","enabled":true})]);
        assert!(vm.begin_move_trace(client, other_body).is_none());
        assert!(vm.begin_move_trace(other, other_body).is_none());

        let seq = vm.begin_move_trace(client, body).unwrap();
        assert!(vm.set_cell_step(body, 8.0, 0.0));
        vm.finish_move_trace(client, seq, MoveRoute::Pixel, true);
        vm.handle_input(client, r#"{"t":"movement_trace","enabled":true}"#);
        vm.tick();
        assert_eq!(messages(&rx).into_iter().filter_map(|m| m.get("moveTrace").cloned()).collect::<Vec<_>>(),
            [json!({"seq":seq, "path":"pixel-in-cell", "dx":8, "dy":0})]);
        assert!(messages(&other_rx).iter().all(|m| m.get("moveTrace").is_none()));
        vm.tick();
        assert!(messages(&rx).iter().all(|m| m.get("moveTrace").is_none()));

        let stale = vm.begin_move_trace(client, body).unwrap();
        assert!(vm.set_cell_step(body, 10.0, 0.0));
        vm.finish_move_trace(client, stale, MoveRoute::Pixel, true);
        // The final pose is the authoritative view, and differs from the
        // individual move that was marked before a different change.
        assert!(vm.set_cell_step(body, 12.0, 0.0));
        vm.tick();
        assert!(messages(&rx).iter().all(|m| m.get("moveTrace").is_none()));

        let blocked = vm.begin_move_trace(client, body).unwrap();
        vm.finish_move_trace(client, blocked, MoveRoute::Grid, false);
        assert_eq!(messages(&rx), [json!({"t":"movement_trace_blocked","seq":blocked,"path":"blocked"})]);

        vm.handle_input(client, r#"{"t":"movement_trace","enabled":false}"#);
        assert!(vm.begin_move_trace(client, body).is_none());
        vm.handle_input(client, r#"{"t":"movement_trace","enabled":true}"#);
        assert!(vm.begin_move_trace(client, body).unwrap() > blocked);
    }
}
