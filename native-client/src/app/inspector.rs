//! Developer-mode F4 requests. Only the server can supply atom variables and VM state.
use super::*;

impl DmrunApp {
    pub(super) fn inspect_atom(&self, id: u64, actions: &mut Vec<WorkspaceAction>) {
        if !self.config.developer_mode {
            return;
        }
        let Some(view) = self.current_view.as_ref() else {
            return;
        };
        let id = if id != 0 {
            id
        } else if self.stage_pointer.hover_id != 0 {
            self.stage_pointer.hover_id
        } else {
            view.mob_id.or(view.eye_id).unwrap_or_default()
        };
        if let Some(bridge) = self.ui_bridge.as_ref() {
            let mut graph: Vec<_> = view
                .screen
                .iter()
                .map(|r| (r.id, &r.app))
                .chain(view.atoms.iter().map(|r| (r.id, &r.app)))
                .filter(|(_, app)| {
                    app.f.unwrap_or(0) & crate::scene::PLANE_MASTER != 0
                        || app.rt.is_some()
                        || app.rs.is_some()
                })
                .map(|(id, app)| {
                    serde_json::json!({
                        "id": id, "plane": app.p.unwrap_or_default(),
                        "target": app.rt, "source": app.rs,
                        "blend": app.b.unwrap_or_default(), "filters": app.filters
                    })
                })
                .collect();
            graph.sort_by_key(|row| row["plane"].as_i64());
            bridge.send_json(&serde_json::json!({"t":"inspect_planes","id":id,"graph":graph}));
        }
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Inspect { id }));
        actions.push(WorkspaceAction::SendPacket(ClientPacket::Telemetry));
    }
}
