use super::{Runtime, player::SPEEDS};
use crate::ui::i18n::UiLocale;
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
    fn recorder(&self, ui: &mut egui::Ui, locale: UiLocale, out: &mut Vec<LauncherAction>) {
        let mut on = self.enabled;
        if ui
            .checkbox(
                &mut on,
                locale.tr(
                    "本地视角录制 · 3 分钟 / 32 MiB",
                    "Record POV · 3 min / 32 MiB",
                ),
            )
            .changed()
        {
            out.push(action("toggle_pov_recorder", json!({"enabled":on})));
        }
        if ui
            .add_enabled(
                on,
                egui::Button::new(locale.tr("保存回放 (.dmrec) · F9", "Save clip (.dmrec) · F9")),
            )
            .clicked()
        {
            out.push(action("save_pov_clip", Value::Null));
        }
    }
    pub fn browse(&mut self, ui: &mut egui::Ui, locale: UiLocale, out: &mut Vec<LauncherAction>) {
        ui.horizontal(|ui| self.recorder(ui, locale, out));
        ui.separator();
        ui.label(locale.tr(
            "打开本地 .dmrec 路径、回放链接，或输入服务器地址",
            "Open a .dmrec path, a replay URL, or enter a server address",
        ));
        ui.text_edit_singleline(&mut self.address);
        ui.add(
            egui::TextEdit::singleline(&mut self.asset_server).hint_text(locale.tr(
                "可选：用于本地回合的贴图与音频资源服务器",
                "Optional asset server for local rounds",
            )),
        );
        ui.horizontal(|ui| {
            if ui.button(locale.tr("本地片段", "Local clips")).clicked() {
                out.push(action("list_local_replays", Value::Null));
            }
            if ui
                .button(locale.tr("服务器回合", "Server rounds"))
                .clicked()
            {
                out.push(action(
                    "fetch_server_replays",
                    json!({"address":self.address}),
                ));
            }
            if ui.button(locale.tr("打开", "Open")).clicked() {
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
        locale: UiLocale,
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
            let (vx, vy, shift, dt) = ctx.input(|i| {
                let mut vx = 0.0f64;
                let mut vy = 0.0f64;
                if i.key_down(W) || i.key_down(ArrowUp) {
                    vy += 1.0;
                }
                if i.key_down(S) || i.key_down(ArrowDown) {
                    vy -= 1.0;
                }
                if i.key_down(A) || i.key_down(ArrowLeft) {
                    vx -= 1.0;
                }
                if i.key_down(D) || i.key_down(ArrowRight) {
                    vx += 1.0;
                }
                (vx, vy, i.modifiers.shift, f64::from(i.stable_dt).clamp(0.001, 0.05))
            });
            if vx != 0.0 || vy != 0.0 {
                let norm = if vx != 0.0 && vy != 0.0 {
                    std::f64::consts::FRAC_1_SQRT_2
                } else {
                    1.0
                };
                let speed = if shift { 22.0 } else { 10.0 };
                send(json!({
                    "action": "camera",
                    "dx": vx * norm * speed * dt,
                    "dy": vy * norm * speed * dt
                }));
                ctx.request_repaint();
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
                let dx = -f64::from(d.x) / 32.0;
                let dy = f64::from(d.y) / 32.0;
                if dx.abs() >= 1.0 / 64.0 || dy.abs() >= 1.0 / 64.0 {
                    send(json!({"action":"camera","dx":dx,"dy":dy}));
                }
            }
        }
        egui::Window::new(if s.is_null() {
            locale.tr("视角录制", "POV clips")
        } else {
            locale.tr("回合回放", "Round replay")
        })
        .default_open(!s.is_null())
        .default_pos([12., 60.])
        .show(ctx, |ui| {
            if s.is_null() {
                self.recorder(ui, locale, out);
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
                    .text(locale.tr("帧", "Tick")),
                )
                .changed()
            {
                send(json!({"action":"seek","tick":t}));
            }
            ui.horizontal(|ui| {
                let playing = s["playing"] == true;
                let op = if playing { "pause" } else { "play" };
                let op_label = if playing {
                    locale.tr("暂停", "Pause")
                } else {
                    locale.tr("播放", "Play")
                };
                if ui.button(op_label).clicked() {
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
                if ui.button(locale.tr("关闭", "Close")).clicked() {
                    send(json!({"action":"close"}));
                }
            });
            if s["pov"] != true {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{}  {}",
                        locale.tr("WASD / 拖拽", "WASD / drag"),
                        s["camera"]
                    ));
                    for dz in [-1, 1] {
                        if ui.button(format!("Z{dz:+}")).clicked() {
                            send(json!({"action":"z","dz":dz}));
                        }
                    }
                    let cur_light = s["lighting_mode"].as_str().unwrap_or("standard");
                    for (mode, zh, en) in [
                        ("standard", "标准光照", "Std"),
                        ("nightvision", "夜视", "NVG"),
                        ("fullbright", "全亮", "Full"),
                    ] {
                        if ui
                            .selectable_label(cur_light == mode, locale.tr(zh, en))
                            .clicked()
                        {
                            send(json!({"action":"lighting","mode":mode}));
                        }
                    }
                    egui::ComboBox::from_id_salt("follow")
                        .selected_text(locale.tr("跟随角色", "Follow mob"))
                        .show_ui(ui, |ui| {
                            if ui.button(locale.tr("自由视角", "Free camera")).clicked() {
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
