use super::*;
use crate::replay::{Playback, Update, recorder};
use serde_json::{Value, json};
use std::path::Path;

fn is_valid_replay_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && !id.contains("..")
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

/// Resolve a direct `.dmrec` URL, `/api/replays/<id>/file` URL, or a web replay share link
/// (`https://host/play/?replay=<id>`) into the concrete streamable replay file URL.
fn resolve_direct_replay_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return None;
    }
    let mut parsed = url::Url::parse(trimmed).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let lower_path = parsed.path().to_ascii_lowercase();
    if lower_path.ends_with(".dmrec")
        || (lower_path.contains("/api/replays/") && lower_path.ends_with("/file"))
    {
        return Some(trimmed.to_string());
    }
    let replay_id = parsed
        .query_pairs()
        .find_map(|(k, v)| (k == "replay").then(|| v.trim().to_string()))?;
    if !is_valid_replay_id(&replay_id) || replay_id == "1" {
        return None;
    }
    let base_path = parsed
        .path()
        .strip_suffix("/index.html")
        .unwrap_or_else(|| parsed.path())
        .trim_end_matches('/')
        .to_string();
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.set_path(&format!("{base_path}/api/replays/{replay_id}/file"));
    Some(parsed.to_string())
}

fn open_local_directory(dir: &Path) -> Result<(), String> {
    if !dir.exists() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Failed to create directory '{}': {e}", dir.display()))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("xdg-open failed: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("open failed: {e}"))
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("explorer failed: {e}"))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Err(format!("Unsupported OS for opening directory '{}'", dir.display()))
    }
}

impl DmrunApp {
    pub(super) fn auto_save_session_replay_if_enabled(&mut self) {
        if !self.config.auto_save_replay_on_exit
            || self.replay.playback.is_some()
            || self.is_automated_run()
            || !self.replay.has_recorded_view()
        {
            return;
        }
        let now = self.start_instant.elapsed().as_millis() as u64;
        let base = self.active_endpoint.as_ref().map(|ep| ep.http_base.clone());
        let locale = crate::ui::i18n::UiLocale::from_code(&self.config.locale);
        if let Some(res) = self.replay.save_sync(now, base, Duration::from_secs(8)) {
            match res {
                Ok(path) => {
                    tracing::info!("Auto-saved full-session replay on exit/round-end: {path}");
                    let name = Path::new(&path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&path);
                    let msg = if locale.is_zh() {
                        format!("已自动保存整局录像：{name}")
                    } else {
                        format!("Auto-saved session replay: {name}")
                    };
                    self.replay_reply(json!({"message": msg, "source": "local", "files": recorder::list()}));
                }
                Err(e) => {
                    tracing::warn!("Failed to auto-save session replay: {e}");
                }
            }
        }
    }
    pub(super) fn replay_reply(&mut self, mut reply: Value) {
        reply["t"] = json!("replay_state");
        reply["enabled"] = json!(self.replay.recording());
        self.launcher.replays.enabled = self.replay.recording();
        if let Some(files) = reply["files"].as_array() {
            self.launcher.replays.files = files
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
        }
        if let Some(msg) = reply["message"].as_str() {
            self.launcher.replays.message = msg.into();
            self.toasts.push(msg, ToastSeverity::Info, 4.);
        }
        if let Some(bridge) = &self.ui_bridge {
            bridge.send_json(&reply);
        }
    }
    pub(super) fn replay_action(&mut self, a: &str, p: &Value) {
        let locale = crate::ui::i18n::UiLocale::from_code(&self.config.locale);
        let mut reply = json!({});
        match a {
            "list_local_replays" => {
                reply["source"] = json!("local");
                reply["files"] = json!(recorder::list());
            }
            "fetch_server_replays" => {
                let base = p["address"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        self.active_endpoint
                            .as_ref()
                            .map(|ep| ep.http_base.as_str())
                    })
                    .unwrap_or("");
                if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(base) {
                    self.replay.fetch(ep.http_base);
                } else {
                    reply["message"] = json!(locale.tr(
                        "请输入有效的 DMRun 服务器地址",
                        "Enter a DMRun server address",
                    ));
                }
            }
            "toggle_pov_recorder" => {
                let on = p["enabled"].as_bool().unwrap_or(!self.replay.recording());
                self.replay
                    .record_with_mode(on, self.config.auto_save_replay_on_exit);
            }
            "open_replays_dir" => match recorder::directory() {
                Ok(dir) => match open_local_directory(&dir) {
                    Ok(()) => {
                        reply["message"] = json!(if locale.is_zh() {
                            format!("已打开录像目录：{}", dir.display())
                        } else {
                            format!("Opened replays folder: {}", dir.display())
                        });
                    }
                    Err(e) => {
                        reply["message"] = json!(if locale.is_zh() {
                            format!("无法打开录像目录：{e}")
                        } else {
                            format!("Failed to open replays folder: {e}")
                        });
                    }
                },
                Err(e) => {
                    reply["message"] = json!(e.to_string());
                }
            },
            "delete_local_replay" => {
                let path = p["path"].as_str().unwrap_or("").trim();
                match recorder::delete(path) {
                    Ok(deleted) => {
                        let name = deleted
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(path);
                        reply["source"] = json!("local");
                        reply["files"] = json!(recorder::list());
                        reply["message"] = json!(if locale.is_zh() {
                            format!("已删除录像：{name}")
                        } else {
                            format!("Deleted replay: {name}")
                        });
                    }
                    Err(e) => {
                        reply["source"] = json!("local");
                        reply["files"] = json!(recorder::list());
                        reply["message"] = json!(if locale.is_zh() {
                            format!("删除录像失败：{e}")
                        } else {
                            format!("Failed to delete replay: {e}")
                        });
                    }
                }
            }
            "save_pov_clip" => {
                let now = self.start_instant.elapsed().as_millis() as u64;
                if !self.replay.save(
                    now,
                    self.active_endpoint.as_ref().map(|ep| ep.http_base.clone()),
                ) {
                    reply["message"] = json!(locale.tr(
                        "本地视角录制未开启或正在保存中",
                        "POV recording is off or busy",
                    ));
                }
            }
            "open_replay_file" => {
                let path = p["path"]
                    .as_str()
                    .or_else(|| p["url"].as_str())
                    .unwrap_or("")
                    .trim();
                if path.is_empty() {
                    self.replay.choose_file(p["asset_base_url"].clone());
                    return;
                }
                let local_path = Path::new(path);
                if local_path.is_dir() {
                    match open_local_directory(local_path) {
                        Ok(()) => {
                            reply["message"] = json!(if locale.is_zh() {
                                format!("已打开目录：{}", local_path.display())
                            } else {
                                format!("Opened folder: {}", local_path.display())
                            });
                        }
                        Err(e) => {
                            reply["message"] = json!(if locale.is_zh() {
                                format!("无法打开目录：{e}")
                            } else {
                                format!("Failed to open folder: {e}")
                            });
                        }
                    }
                } else if path.starts_with("http://") || path.starts_with("https://") {
                    if let Some(direct_url) = resolve_direct_replay_url(path) {
                        let assets = p["asset_base_url"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        if !self.launch_opts.is_game_window_mode()
                            && !self.is_automated_run()
                            && !cfg!(test)
                            && self.ui_bridge.is_some()
                        {
                            self.spawn_replay_window(&direct_url, assets.as_deref());
                            return;
                        }
                        self.replay.playback = Some(Playback::open_with_wake(
                            direct_url,
                            assets,
                            self.session_wake_cb.clone(),
                        ));
                        reply["message"] = json!(locale.tr("正在打开回放…", "Opening replay…"));
                    } else if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(path) {
                        self.replay.fetch(ep.http_base);
                        reply["message"] = json!(locale.tr(
                            "正在拉取该服务器的回放列表…",
                            "Fetching replay archives from server…",
                        ));
                    } else {
                        reply["message"] = json!(locale.tr(
                            "请输入有效的 .dmrec 回放链接或服务器地址",
                            "Enter a valid .dmrec replay URL or server address",
                        ));
                    }
                } else if path.to_ascii_lowercase().ends_with(".dmrec") {
                    if !local_path.is_file() {
                        reply["message"] = json!(if locale.is_zh() {
                            format!("未找到回放文件：{path}")
                        } else {
                            format!("Replay file not found: {path}")
                        });
                    } else {
                        let assets = p["asset_base_url"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        // When invoked from the standalone Launcher window (which intentionally skips
                        // eager GPU/compositor initialization on Linux GTK and keeps an opaque window),
                        // spawn a dedicated replay Game Window so GPU rendering, transparent shell
                        // composition, and VSync frame pacing are all active immediately.
                        if !self.launch_opts.is_game_window_mode()
                            && !self.is_automated_run()
                            && !cfg!(test)
                            && self.ui_bridge.is_some()
                        {
                            self.spawn_replay_window(path, assets.as_deref());
                            return;
                        }
                        self.replay.playback = Some(Playback::open_with_wake(
                            path.to_owned(),
                            assets,
                            self.session_wake_cb.clone(),
                        ));
                        reply["message"] = json!(locale.tr("正在打开回放…", "Opening replay…"));
                    }
                } else if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(path) {
                    self.replay.fetch(ep.http_base);
                    reply["message"] = json!(locale.tr(
                        "正在拉取该服务器的回放列表…",
                        "Fetching replay archives from server…",
                    ));
                } else {
                    reply["message"] = json!(locale.tr(
                        "请选择 .dmrec 回放文件、录像目录或服务器地址",
                        "Choose a .dmrec file, replay folder, or server address",
                    ));
                }
            }
            "replay_control" => {
                if p["action"] == "close" {
                    self.replay.cancel_export();
                    if self.launch_opts.initial_replay.is_some() && self.ui_bridge.is_some() {
                        self.disconnect_inner(false);
                        self.pending_quit = true;
                    } else {
                        self.disconnect();
                    }
                    reply["player"] = Value::Null;
                } else if let Some(player) = &self.replay.playback {
                    let act = p["action"].as_str().unwrap_or("");
                    if matches!(act, "seek" | "step" | "pause") {
                        self.audio.stop_all();
                        self.pending_flicks.clear();
                    }
                    player.control(p.clone());
                    if act == "pause" {
                        if let Some(obj) = self.replay.status.as_object_mut() {
                            obj.insert("playing".into(), json!(false));
                        }
                        self.replay_reply(json!({"player": {"playing": false}}));
                    }
                    return;
                }
            }
            "replay_export_video" => {
                let Some(player) = &self.replay.playback else {
                    if let Some(bridge) = &self.ui_bridge {
                        bridge.send_json(&json!({
                            "t": "replay_export",
                            "event": "error",
                            "error": locale.tr("当前没有打开的回放", "No active replay"),
                        }));
                    }
                    return;
                };
                let start_tick = p["startTick"].as_u64().unwrap_or(0) as u32;
                let end_tick = p["endTick"].as_u64().unwrap_or(u64::from(start_tick)) as u32;
                let speed = p["speed"].as_f64().unwrap_or(1.0);
                let fps = p["fps"].as_u64().unwrap_or(30) as u32;
                let bitrate_mbps = p["bitrateMbps"].as_u64().unwrap_or(12) as u32;
                let watermark = p["watermark"].as_bool().unwrap_or(true);
                let format_id = p["formatId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("av1-mp4")
                    .to_owned();
                let st = &self.replay.status;
                let camera = [
                    st["x"].as_i64().unwrap_or(1) as i32,
                    st["y"].as_i64().unwrap_or(1) as i32,
                    st["z"].as_i64().unwrap_or(1) as i32,
                ];
                let follow = st["follow"].as_u64();
                let logical = self.camera.logical_view_size();
                let base_w = (logical.x.get().round() as u32).max(480);
                let base_h = (logical.y.get().round() as u32).max(480);
                let scale = if base_w <= 640 { 2 } else { 1 };
                let req = crate::replay::export::VideoExportRequest {
                    source_path: player.source_path.clone(),
                    start_tick,
                    end_tick,
                    speed,
                    fps,
                    bitrate_mbps,
                    watermark,
                    format_id,
                    camera,
                    follow,
                    width: (base_w * scale).min(1920) & !1,
                    height: (base_h * scale).min(1440) & !1,
                };
                self.replay
                    .start_export_video(req, self.assets.clone(), self.config.render.clone());
                return;
            }
            "replay_export_dmrec" => {
                let Some(player) = &self.replay.playback else {
                    if let Some(bridge) = &self.ui_bridge {
                        bridge.send_json(&json!({
                            "t": "replay_export",
                            "event": "error",
                            "error": locale.tr("当前没有打开的回放", "No active replay"),
                        }));
                    }
                    return;
                };
                let start_tick = p["startTick"].as_u64().unwrap_or(0) as u32;
                let end_tick = p["endTick"].as_u64().unwrap_or(u64::from(start_tick)) as u32;
                self.replay
                    .start_export_dmrec(player.source_path.clone(), start_tick, end_tick);
                return;
            }
            "replay_export_cancel" => {
                self.replay.cancel_export();
                return;
            }
            _ => return,
        }
        self.replay_reply(reply);
    }
    pub(super) fn poll_replay(&mut self) -> Vec<SessionEvent> {
        while let Ok(msg) = self.replay.replies.try_recv() {
            if msg["t"] == "replay_export" {
                if msg["event"] == "done" {
                    if let Some(name) = msg["filename"].as_str() {
                        let locale = crate::ui::i18n::UiLocale::from_code(&self.config.locale);
                        let toast_msg = if locale.is_zh() {
                            format!("回放导出完成：{name}")
                        } else {
                            format!("Replay export complete: {name}")
                        };
                        self.toasts.push(toast_msg, ToastSeverity::Info, 5.);
                    }
                    if let Some(files) = msg["files"].as_array() {
                        self.launcher.replays.files = files
                            .iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect();
                    }
                }
                if let Some(bridge) = &self.ui_bridge {
                    bridge.send_json(&msg);
                }
            } else if msg["selection"].is_object() {
                self.replay_action("open_replay_file", &msg["selection"]);
            } else {
                self.replay_reply(msg);
            }
        }
        let mut events = vec![];
        let mut merged_delta: Option<serde_json::Map<String, Value>> = None;
        while let Some(update) = self
            .replay
            .playback
            .as_ref()
            .and_then(|p| p.rx.try_recv().ok())
        {
            match update {
                Update::Error(e) => {
                    self.replay.playback = None;
                    if !self.replay.status.is_null() {
                        self.disconnect();
                    }
                    self.emit_toast(e.clone(), ToastSeverity::Error, 8.0);
                    self.replay_reply(json!({"message":e,"player":null}));
                    merged_delta = None;
                    break;
                }
                Update::Ready(base, title) => {
                    let player = self.replay.playback.take();
                    self.disconnect_inner(false);
                    self.replay.playback = player;
                    self.workspace.reset_for_connection(title.clone());
                    self.camera = CameraFollow::new(self.config.render.smooth_camera);
                    let mut remote_base = None;
                    let locale = crate::ui::i18n::UiLocale::from_code(&self.config.locale);
                    let replay_label = locale.tr("回放", "Replay");
                    if let Ok(ParsedAddress::Dmrun(ep)) = parse_address(&base) {
                        remote_base = Some(ep.http_base.clone());
                        self.assets.attach_endpoint(self.rt.handle(), ep.clone());
                        self.audio.attach_endpoint(self.rt.handle(), ep);
                    } else {
                        self.replay_reply(json!({"message": locale.tr(
                            "回放存档中未包含资源服务器地址，请附带原服务器地址重新打开以加载贴图与音频。",
                            "No asset server in archive. Reopen with the original server address to load sprites and audio.",
                        )}));
                    }
                    self.screen = AppScreen::Workspace;
                    self.workspace.connection_status = replay_label.into();
                    self.workspace.connected = true;
                    self.pending_viewport_config = Some(self.effective_viewport_config());
                    self.swapchain_dirty = true;
                    self.static_present_count = 0;
                    if let Some(bridge) = &self.ui_bridge {
                        bridge.set_remote_server(remote_base);
                        bridge.send_init(
                            &base,
                            &title,
                            replay_label,
                            &self.config.locale,
                            env!("CARGO_PKG_VERSION"),
                        );
                        bridge.send_mode(NativeMode::InGame);
                        bridge.send_json(&json!({"t": "native_session_connected"}));
                    }
                    self.sync_native_webview_visibility();
                }
                Update::Frame(status, ev) => {
                    events.extend(ev);
                    let paused_override = self
                        .replay
                        .playback
                        .as_ref()
                        .is_some_and(|p| p.is_paused_hint());
                    if let Value::Object(mut map) = status {
                        if paused_override && map.get("playing") == Some(&Value::Bool(true)) {
                            map.insert("playing".into(), Value::Bool(false));
                        }
                        if !self.replay.status.is_object() {
                            self.replay.status = Value::Object(serde_json::Map::new());
                        }
                        if let Some(dst) = self.replay.status.as_object_mut() {
                            for (k, v) in &map {
                                dst.insert(k.clone(), v.clone());
                            }
                        }
                        let acc = merged_delta.get_or_insert_with(serde_json::Map::new);
                        for (k, v) in map {
                            acc.insert(k, v);
                        }
                    } else {
                        self.replay.status = status;
                        merged_delta = None;
                        self.replay_reply(json!({"player":self.replay.status}));
                    }
                }
            }
        }
        if let Some(delta) = merged_delta {
            self.replay_reply(json!({"player": Value::Object(delta)}));
        }
        events
    }
}

#[cfg(test)]
#[test]
fn playback_worker_routes_view_chat_clock_and_close_without_ws() {
    use crate::protocol::ViewAppearances;
    let mut app = DmrunApp::new(LaunchOptions::default()).unwrap();
    let mut recorder = recorder::Recorder::default();
    let v = ViewAppearances::new()
        .decode_view_json(&json!({"t":"view","atoms":[],"screen":[],"wt":14.5,"cx":42,"cy":18}))
        .unwrap();
    recorder
        .push(10, &SessionEvent::View(std::sync::Arc::new(v)))
        .unwrap();
    recorder
        .push(
            11,
            &SessionEvent::ChatOutput {
                control: None,
                text: "Round start".into(),
            },
        )
        .unwrap();
    let path = std::env::temp_dir().join(format!(
        "dmrun-app-{}-{}.dmrec",
        std::process::id(),
        app.start_instant.elapsed().as_nanos()
    ));
    let mut file = std::fs::File::create_new(&path).unwrap();
    std::io::Write::write_all(&mut file, &recorder.encode(20, None).unwrap()).unwrap();
    drop(file);
    app.replay_action("open_replay_file", &json!({"path":path}));
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.current_view.is_none() && Instant::now() < deadline {
        app.drain_network_events(100.);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.ws.is_none());
    assert_eq!(app.current_view.as_ref().unwrap().cx, 42);
    assert_eq!(app.current_time_ds(500., 0.5), 14.5);
    assert!(!app.workspace.chat.is_empty());
    app.replay_action("replay_control", &json!({"action":"close"}));
    assert!(app.current_view.is_none() && app.replay.playback.is_none());
    std::fs::remove_file(path).unwrap();
}

#[cfg(test)]
#[test]
fn resolve_direct_replay_url_handles_share_links_and_rejects_traversal() {
    assert_eq!(
        resolve_direct_replay_url(
            "https://spacestation14cn.com/play/?replay=1797406230551-20261216T073030551Z"
        )
        .as_deref(),
        Some(
            "https://spacestation14cn.com/play/api/replays/1797406230551-20261216T073030551Z/file"
        )
    );
    assert_eq!(
        resolve_direct_replay_url("https://spacestation14cn.com/?replay=round_1.recovered")
            .as_deref(),
        Some("https://spacestation14cn.com/api/replays/round_1.recovered/file")
    );
    assert_eq!(
        resolve_direct_replay_url("https://spacestation14cn.com/play/api/replays/abc/file")
            .as_deref(),
        Some("https://spacestation14cn.com/play/api/replays/abc/file")
    );
    assert_eq!(
        resolve_direct_replay_url("https://spacestation14cn.com/play/?replay=../etc/passwd"),
        None
    );
    assert_eq!(
        resolve_direct_replay_url("https://spacestation14cn.com/play/?replay=1"),
        None
    );
    assert_eq!(
        resolve_direct_replay_url("https://spacestation14cn.com/play/"),
        None
    );
}
