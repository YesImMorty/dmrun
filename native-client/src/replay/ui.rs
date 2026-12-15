use super::{Runtime, player::SPEEDS};
use crate::ui::launcher::LauncherAction;
use serde_json::{Value, json};
#[derive(Default)]
pub struct Browser {
    pub asset_server: String,
    pub address: String,
    pub files: Vec<String>,
    pub message: String,
    pub enabled: bool,
    drag: [f32; 2],
}
fn action(a: &'static str, p: Value) -> LauncherAction {
    LauncherAction::Replay(a, p)
}
impl Browser {
    fn recorder(&self, ui: &mut egui::Ui, out: &mut Vec<LauncherAction>) {
        let mut on = self.enabled;
        if ui
            .checkbox(&mut on, "Record POV · 3 min / 32 MiB")
            .changed()
        {
            out.push(action("toggle_pov_recorder", json!({"enabled":on})));
        }
        if ui
            .add_enabled(on, egui::Button::new("Save clip (.dmrec) · F9"))
            .clicked()
        {
            out.push(action("save_pov_clip", Value::Null));
        }
    }
    pub fn browse(&mut self, ui: &mut egui::Ui, out: &mut Vec<LauncherAction>) {
        ui.horizontal(|ui| self.recorder(ui, out));
        ui.separator();
        ui.label("Open a .dmrec path, a replay URL, or enter a server address");
        ui.text_edit_singleline(&mut self.address);
        ui.add(
            egui::TextEdit::singleline(&mut self.asset_server)
                .hint_text("Optional asset server for local rounds"),
        );
        ui.horizontal(|ui| {
            if ui.button("Local clips").clicked() {
                out.push(action("list_local_replays", Value::Null));
            }
            if ui.button("Server rounds").clicked() {
                out.push(action(
                    "fetch_server_replays",
                    json!({"address":self.address}),
                ));
            }
            if ui.button("Open").clicked() {
                out.push(action(
                    "open_replay_file",
                    json!({"path":self.address,"asset_base_url":self.asset_server}),
                ));
            }
        });
        ui.label(&self.message);
        egui::ScrollArea::vertical().show(ui, |ui| {
            for f in &self.files {
                if ui.button(f).clicked() {
                    out.push(action(
                        "open_replay_file",
                        json!({"path":f,"asset_base_url":self.asset_server}),
                    ));
                }
            }
        });
    }
    pub fn overlay(
        &mut self,
        ctx: &egui::Context,
        map: Option<egui::Rect>,
        r: &Runtime,
        out: &mut Vec<LauncherAction>,
    ) {
        if self.enabled && ctx.input(|i| i.key_pressed(egui::Key::F9)) {
            out.push(action("save_pov_clip", Value::Null));
        }
        let s = &r.status;
        let mut send = |v| out.push(action("replay_control", v));
        if !s.is_null() && s["pov"] != true && !ctx.wants_keyboard_input() {
            use egui::Key::*;
            for (a, b, dx, dy) in [
                (W, ArrowUp, 0, 1),
                (S, ArrowDown, 0, -1),
                (A, ArrowLeft, -1, 0),
                (D, ArrowRight, 1, 0),
            ] {
                if ctx.input(|i| i.key_pressed(a) || i.key_pressed(b)) {
                    send(json!({"action":"camera","dx":dx,"dy":dy}));
                }
            }
            let origin = ctx.input(|i| i.pointer.press_origin());
            let on_map = origin.zip(map).is_some_and(|(p, rect)| {
                rect.contains(p)
                    && ctx
                        .layer_id_at(p)
                        .is_none_or(|l| l.order == egui::Order::Background)
            });
            if !ctx.input(|i| i.pointer.primary_down()) {
                self.drag = [0.; 2];
            } else if on_map {
                let d = ctx.input(|i| i.pointer.delta());
                self.drag[0] -= d.x;
                self.drag[1] += d.y;
                let [dx, dy] = self.drag.map(|n| (n / 32.) as i32);
                if dx != 0 || dy != 0 {
                    self.drag[0] -= dx as f32 * 32.;
                    self.drag[1] -= dy as f32 * 32.;
                    send(json!({"action":"camera","dx":dx,"dy":dy}));
                }
            }
        }
        egui::Window::new(if s.is_null() {
            "POV clips"
        } else {
            "Round replay"
        })
        .default_open(!s.is_null())
        .default_pos([12., 60.])
        .show(ctx, |ui| {
            if s.is_null() {
                self.recorder(ui, out);
                return;
            }
            let mut send = |v| out.push(action("replay_control", v));
            let mut t = s["tick"].as_u64().unwrap_or_default() as u32;
            let last = s["last"].as_u64().unwrap_or_default() as u32;
            if ui
                .add(
                    egui::Slider::new(
                        &mut t,
                        s["first"].as_u64().unwrap_or_default() as u32..=last,
                    )
                    .text("Tick"),
                )
                .changed()
            {
                send(json!({"action":"seek","tick":t}));
            }
            ui.horizontal(|ui| {
                let op = if s["playing"] == true {
                    "pause"
                } else {
                    "play"
                };
                if ui.button(op).clicked() {
                    send(json!({"action":op}));
                }
                for d in [-1, 1] {
                    if ui.button(format!("{d:+}")).clicked() {
                        send(json!({"action":"step","delta":d}));
                    }
                }
                for speed in SPEEDS {
                    if ui
                        .selectable_label(s["speed"] == speed, format!("{speed}×"))
                        .clicked()
                    {
                        send(json!({"action":"speed","speed":speed}));
                    }
                }
                if ui.button("Close").clicked() {
                    send(json!({"action":"close"}));
                }
            });
            if s["pov"] != true {
                ui.horizontal(|ui| {
                    ui.label(format!("WASD / drag  {}", s["camera"]));
                    for dz in [-1, 1] {
                        if ui.button(format!("Z{dz:+}")).clicked() {
                            send(json!({"action":"z","dz":dz}));
                        }
                    }
                    egui::ComboBox::from_id_salt("follow")
                        .selected_text("Follow mob")
                        .show_ui(ui, |ui| {
                            if ui.button("Free camera").clicked() {
                                send(json!({"action":"follow"}));
                            }
                            for m in s["mobs"].as_array().into_iter().flatten() {
                                if ui.button(format!("{} #{}", m["name"], m["id"])).clicked() {
                                    send(json!({"action":"follow","id":m["id"]}));
                                }
                            }
                        });
                });
            }
        });
    }
}
