//! Dedicated out-of-process OS WebView host (`dmrun-webview-host`).
//!
//! Communicates with `dmrun-client` using newline-delimited JSON-RPC over stdin/stdout
//! (`dmrun_client::webview_ipc::{HostCommand, HostEvent}`).
//!
//! On Linux, runs GTK3 + WebKitGTK (`wry::WebViewBuilderExtUnix::build_gtk`) in its own
//! process so `dmrun-client`'s `winit` Wayland/X11 + `wgpu` loop never conflicts with GTK3.

use dmrun_client::webview::DMRUN_RSC_SCHEME;
use dmrun_client::webview_ipc::{HostCapabilities, HostEvent, encode_json_line};
use std::io::{self, Write};

fn main() {
    let mut args = std::env::args().skip(1);
    if let Some(arg) = args.next() {
        match arg.as_str() {
            "--check" => {
                let caps = current_capabilities();
                if let Ok(line) = encode_json_line(&caps) {
                    println!("{line}");
                }
                return;
            }
            "-V" | "--version" => {
                println!("dmrun-webview-host {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "-h" | "--help" => {
                println!(
                    "dmrun-webview-host {}\n\
                     Dedicated native OS WebView companion process for dmrun-client.\n\n\
                     USAGE:\n\
                       dmrun-webview-host [--check | --version | --help]\n\n\
                     Without flags, reads newline-delimited HostCommand JSON from stdin\n\
                     and emits HostEvent JSON lines to stdout.",
                    env!("CARGO_PKG_VERSION")
                );
                return;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    run_host();
}

fn current_capabilities() -> HostCapabilities {
    #[cfg(all(feature = "webview", target_os = "linux"))]
    let (webview_compiled, backend) = (true, "WebKitGTK (wry + GTK3)");
    #[cfg(all(feature = "webview", target_os = "windows"))]
    let (webview_compiled, backend) = (true, "WebView2 (wry)");
    #[cfg(all(feature = "webview", target_os = "macos"))]
    let (webview_compiled, backend) = (true, "WKWebView (wry)");
    #[cfg(all(
        feature = "webview",
        not(any(target_os = "linux", target_os = "windows", target_os = "macos"))
    ))]
    let (webview_compiled, backend) = (true, "wry");
    #[cfg(not(feature = "webview"))]
    let (webview_compiled, backend) = (false, "disabled (compiled without webview feature)");

    HostCapabilities {
        binary: "dmrun-webview-host".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        webview_compiled,
        backend: backend.to_string(),
        platform: std::env::consts::OS.to_string(),
        custom_protocol: DMRUN_RSC_SCHEME.to_string(),
        supported_commands: vec![
            "set_origin".into(),
            "register_rsc".into(),
            "open_window".into(),
            "open_url".into(),
            "set_visible".into(),
            "resize_window".into(),
            "focus_window".into(),
            "close_window".into(),
            "eval_js".into(),
            "shutdown".into(),
        ],
    }
}

fn write_event_stdout(ev: &HostEvent) {
    if let Ok(line) = encode_json_line(ev) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

#[cfg(not(feature = "webview"))]
fn run_host() {
    write_event_stdout(&HostEvent::Error {
        message: "compiled without webview feature".to_string(),
    });
}

#[cfg(all(feature = "webview", not(target_os = "linux")))]
fn run_host() {
    write_event_stdout(&HostEvent::Error {
        message: format!(
            "out-of-process GTK WebView host is currently implemented for Linux (running on {})",
            std::env::consts::OS
        ),
    });
}

#[cfg(all(feature = "webview", target_os = "linux"))]
fn run_host() {
    linux_host::run();
}

#[cfg(any(test, all(feature = "webview", target_os = "linux")))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum NavDecision {
    Allow,
    Intercept(String),
    Block,
}

#[cfg(any(test, all(feature = "webview", target_os = "linux")))]
fn classify_navigation_url(
    url: &str,
    http_origin: Option<&str>,
    cache_scope: Option<&str>,
) -> NavDecision {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return NavDecision::Allow;
    }

    let lower = trimmed.to_ascii_lowercase();

    // Direct BYOND pseudo-protocol or bare query string (`byond://?...`, `byond://winset?...`, `?src=...`).
    if lower.starts_with("byond://") || trimmed.starts_with('?') {
        return NavDecision::Intercept(trimmed.to_string());
    }

    // Check relative `?src=...` / `?tgui=...` links resolved by the WebView against `<base href>` or `about:blank`.
    if let Some((base_part, query_part)) = trimmed.split_once('?') {
        let q_lower = query_part.to_ascii_lowercase();
        let looks_like_byond_query = q_lower.starts_with("src=")
            || q_lower.starts_with("_src_=")
            || q_lower.starts_with("action=")
            || q_lower.starts_with("tgui=")
            || q_lower.starts_with("asset_cache_preload_data=")
            || q_lower.starts_with("asset_cache_confirm_arrival=");

        let base_lower = base_part.to_ascii_lowercase();
        let is_doc_base = base_lower == "about:blank"
            || base_lower == "about:srcdoc"
            || base_lower == "dmrun://rsc"
            || base_lower == "dmrun://rsc/"
            || http_origin.is_some_and(|origin| {
                let o = origin.trim_end_matches('/').to_ascii_lowercase();
                if let Some(scope) = cache_scope.filter(|s| !s.trim().is_empty()) {
                    let expected = format!("{o}/cache/{}", scope.to_ascii_lowercase());
                    base_lower == expected || base_lower == format!("{expected}/")
                } else {
                    base_lower == format!("{o}/cache") || base_lower == format!("{o}/cache/")
                }
            });

        if (is_doc_base && !query_part.is_empty()) || (looks_like_byond_query && is_doc_base) {
            return NavDecision::Intercept(format!("?{query_part}"));
        }
    }

    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("dmrun://")
        || lower.starts_with("about:blank")
        || lower.starts_with("about:srcdoc")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
    {
        NavDecision::Allow
    } else {
        NavDecision::Block
    }
}

#[cfg(any(test, all(feature = "webview", target_os = "linux")))]
fn is_safe_studio_navigation_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("about:blank")
        || lower.starts_with("about:srcdoc")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
}

#[cfg(all(feature = "webview", target_os = "linux"))]
mod linux_host {
    use super::{
        NavDecision, classify_navigation_url, is_safe_studio_navigation_url, write_event_stdout,
    };
    use dmrun_client::webview::{
        CachedResource, CustomProtocolResponse, DMRUN_RSC_SCHEME, infer_mime_type,
        resolve_custom_protocol_from_map,
    };
    use dmrun_client::webview_ipc::{HostCommand, HostEvent, decode_base64, decode_json_line, encode_json_line};
    use gtk::prelude::*;
    use parking_lot::RwLock;
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::{self, BufRead, Read, Write};
    use std::rc::Rc;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;
    use wry::{WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

    #[derive(Clone)]
    struct EventWriter {
        stdout: Arc<Mutex<io::Stdout>>,
    }

    impl EventWriter {
        fn new() -> Self {
            Self {
                stdout: Arc::new(Mutex::new(io::stdout())),
            }
        }

        fn emit(&self, ev: &HostEvent) {
            if let Ok(line) = encode_json_line(ev) {
                if let Ok(mut guard) = self.stdout.lock() {
                    let _ = writeln!(guard, "{line}");
                    let _ = guard.flush();
                }
            }
        }
    }

    struct ProtocolState {
        http_origin: Option<String>,
        cache_scope: Option<String>,
        cache: HashMap<String, CachedResource>,
    }

    struct HostedWindow {
        window: gtk::Window,
        webview: WebView,
        full_size_lobby: bool,
    }

    pub fn run() {
        // Prefer Wayland with clean X11 fallback when the user hasn't forced GDK_BACKEND.
        if std::env::var_os("GDK_BACKEND").is_none() {
            // SAFETY: Single-threaded process startup before gtk::init() or any worker thread spawn.
            unsafe {
                std::env::set_var("GDK_BACKEND", "wayland,x11");
            }
        }

        if let Err(err) = gtk::init() {
            write_event_stdout(&HostEvent::Error {
                message: format!("GTK initialization failed: {err}"),
            });
            return;
        }

        let writer = EventWriter::new();
        let (cmd_tx, cmd_rx) = mpsc::channel::<HostCommand>();

        // Background stdin JSON-RPC reader; always emits Shutdown on EOF so zero orphan processes survive.
        let reader_writer = writer.clone();
        let reader_tx = cmd_tx.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("dmrun-wv-stdin".to_string())
            .spawn(move || {
                let stdin = io::stdin();
                for line_res in stdin.lock().lines() {
                    let Ok(line) = line_res else {
                        break;
                    };
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    match decode_json_line::<HostCommand>(trimmed) {
                        Ok(cmd) => {
                            let is_shutdown = matches!(cmd, HostCommand::Shutdown);
                            if reader_tx.send(cmd).is_err() || is_shutdown {
                                return;
                            }
                        }
                        Err(e) => {
                            reader_writer.emit(&HostEvent::Error {
                                message: format!("invalid host command JSON: {e}"),
                            });
                        }
                    }
                }
                let _ = reader_tx.send(HostCommand::Shutdown);
            })
        {
            writer.emit(&HostEvent::Error {
                message: format!("failed to spawn stdin reader thread: {err}"),
            });
            return;
        }
        drop(cmd_tx);

        let protocol_state = Arc::new(RwLock::new(ProtocolState {
            http_origin: None,
            cache_scope: None,
            cache: HashMap::new(),
        }));
        let http_agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(5))
            .build();

        let windows: Rc<RefCell<HashMap<String, HostedWindow>>> =
            Rc::new(RefCell::new(HashMap::new()));

        writer.emit(&HostEvent::Ready {
            backend: "WebKitGTK (wry + GTK3)".to_string(),
        });

        let poll_writer = writer.clone();
        let poll_proto = Arc::clone(&protocol_state);
        let poll_windows = Rc::clone(&windows);
        let poll_agent = http_agent.clone();

        gtk::glib::timeout_add_local(Duration::from_millis(16), move || {
            loop {
                match cmd_rx.try_recv() {
                    Ok(cmd) => {
                        if !handle_command(
                            cmd,
                            &poll_windows,
                            &poll_proto,
                            &poll_agent,
                            &poll_writer,
                        ) {
                            gtk::main_quit();
                            return gtk::glib::ControlFlow::Break;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        return gtk::glib::ControlFlow::Continue;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        close_all_windows(&poll_windows);
                        gtk::main_quit();
                        return gtk::glib::ControlFlow::Break;
                    }
                }
            }
        });

        gtk::main();
    }

    fn close_all_windows(windows: &Rc<RefCell<HashMap<String, HostedWindow>>>) {
        let drained: Vec<(String, HostedWindow)> = windows.borrow_mut().drain().collect();
        for (_, hosted) in drained {
            hosted.window.close();
        }
    }

    fn handle_command(
        cmd: HostCommand,
        windows: &Rc<RefCell<HashMap<String, HostedWindow>>>,
        protocol_state: &Arc<RwLock<ProtocolState>>,
        http_agent: &ureq::Agent,
        writer: &EventWriter,
    ) -> bool {
        match cmd {
            HostCommand::SetOrigin {
                http_origin,
                cache_scope,
            } => {
                let mut st = protocol_state.write();
                st.http_origin = http_origin.map(|s| s.trim_end_matches('/').to_string());
                st.cache_scope = cache_scope.filter(|s| !s.trim().is_empty());
            }
            HostCommand::RegisterRsc {
                name,
                content_type,
                base64_bytes,
            } => {
                let norm = normalize_key(&name);
                if norm.is_empty() {
                    return true;
                }
                match decode_base64(&base64_bytes) {
                    Ok(bytes) => {
                        let mime = if content_type.trim().is_empty() {
                            infer_mime_type(&norm).to_string()
                        } else {
                            content_type
                        };
                        protocol_state.write().cache.insert(
                            norm.clone(),
                            CachedResource {
                                name: norm,
                                content_type: mime,
                                bytes,
                            },
                        );
                    }
                    Err(e) => {
                        writer.emit(&HostEvent::Log {
                            id: "_host".to_string(),
                            level: "warn".to_string(),
                            message: format!("failed to decode register_rsc '{name}': {e}"),
                        });
                    }
                }
            }
            HostCommand::OpenWindow {
                id,
                title,
                html,
                width,
                height,
                can_close,
                can_resize,
                full_size_lobby,
            } => {
                let eff_w = if full_size_lobby {
                    width.max(1180)
                } else {
                    width.max(240)
                };
                let eff_h = if full_size_lobby {
                    height.max(780)
                } else {
                    height.max(160)
                };

                {
                    let mut map = windows.borrow_mut();
                    if let Some(existing) = map.get_mut(&id) {
                        existing.full_size_lobby = full_size_lobby;
                        existing.window.set_title(&title);
                        existing.window.set_resizable(can_resize);
                        existing.window.set_deletable(can_close);
                        existing.window.resize(eff_w as i32, eff_h as i32);
                        if let Err(err) = existing.webview.load_html(&html) {
                            writer.emit(&HostEvent::Log {
                                id: id.clone(),
                                level: "error".to_string(),
                                message: format!("load_html failed: {err}"),
                            });
                        }
                        existing.window.show_all();
                        existing.window.present();
                        return true;
                    }
                }

                let window = gtk::Window::new(gtk::WindowType::Toplevel);
                window.set_title(&title);
                window.set_default_size(eff_w as i32, eff_h as i32);
                if full_size_lobby {
                    window.set_position(gtk::WindowPosition::Center);
                }
                window.set_resizable(can_resize);
                window.set_deletable(can_close);

                let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
                window.add(&vbox);

                let del_windows = Rc::clone(windows);
                let del_writer = writer.clone();
                let del_id = id.clone();
                window.connect_delete_event(move |_win, _ev| {
                    if del_windows.borrow_mut().remove(&del_id).is_some() {
                        del_writer.emit(&HostEvent::WindowClosed { id: del_id.clone() });
                    }
                    gtk::glib::Propagation::Proceed
                });

                let proto_for_scheme = Arc::clone(protocol_state);
                let agent_for_scheme = http_agent.clone();

                let proto_for_nav = Arc::clone(protocol_state);
                let writer_for_nav = writer.clone();
                let id_for_nav = id.clone();

                let writer_for_ipc = writer.clone();
                let id_for_ipc = id.clone();

                let built = WebViewBuilder::new()
                    .with_html(&html)
                    .with_hotkeys_zoom(false)
                    .with_back_forward_navigation_gestures(false)
                    .with_new_window_req_handler(|_| false)
                    .with_custom_protocol(DMRUN_RSC_SCHEME.into(), move |_wv_id, request| {
                        let uri = request.uri().to_string();
                        let resp =
                            serve_dmrun_protocol(&proto_for_scheme, &agent_for_scheme, &uri);
                        wry::http::Response::builder()
                            .status(resp.status)
                            .header("Content-Type", resp.content_type)
                            .header("Access-Control-Allow-Origin", "*")
                            .body(Cow::Owned(resp.body))
                            .unwrap_or_else(|_| {
                                wry::http::Response::builder()
                                    .status(500)
                                    .body(Cow::Borrowed(&b"internal error"[..]))
                                    .unwrap()
                            })
                    })
                    .with_navigation_handler(move |url| {
                        let (origin, scope) = {
                            let st = proto_for_nav.read();
                            (st.http_origin.clone(), st.cache_scope.clone())
                        };
                        match classify_navigation_url(&url, origin.as_deref(), scope.as_deref()) {
                            NavDecision::Allow => true,
                            NavDecision::Intercept(payload) => {
                                writer_for_nav.emit(&HostEvent::IpcMessage {
                                    id: id_for_nav.clone(),
                                    payload,
                                });
                                false
                            }
                            NavDecision::Block => false,
                        }
                    })
                    .with_ipc_handler(move |request| {
                        let body = request.body();
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(body) {
                            if val.get("type").and_then(|v| v.as_str()) == Some("log") {
                                let level = val
                                    .get("level")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("info")
                                    .to_string();
                                let message = val
                                    .get("message")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                writer_for_ipc.emit(&HostEvent::Log {
                                    id: id_for_ipc.clone(),
                                    level,
                                    message,
                                });
                                return;
                            }
                        }
                        writer_for_ipc.emit(&HostEvent::IpcMessage {
                            id: id_for_ipc.clone(),
                            payload: body.clone(),
                        });
                    })
                    .with_devtools(cfg!(debug_assertions))
                    .build_gtk(&vbox);

                match built {
                    Ok(webview) => {
                        let wk = webview.webview();
                        dmrun_client::native_webview::linux_gtk::apply_webkit_hw_accel_settings(
                            &wk, false,
                        );
                        dmrun_client::native_webview::linux_gtk::harden_webkit_webview(
                            &wk,
                            cfg!(debug_assertions),
                        );
                        window.show_all();
                        window.present();
                        windows.borrow_mut().insert(
                            id,
                            HostedWindow {
                                window,
                                webview,
                                full_size_lobby,
                            },
                        );
                    }
                    Err(err) => {
                        window.close();
                        writer.emit(&HostEvent::Error {
                            message: format!("failed to create WebView '{id}': {err}"),
                        });
                    }
                }
            }
            HostCommand::OpenUrl {
                id,
                title,
                url,
                width,
                height,
                can_resize,
            } => {
                if !is_safe_studio_navigation_url(&url) {
                    writer.emit(&HostEvent::Error {
                        message: format!("blocked unsafe OpenUrl target for '{id}': {url}"),
                    });
                    return true;
                }
                let eff_w = width.max(640);
                let eff_h = height.max(480);

                {
                    let mut map = windows.borrow_mut();
                    if let Some(existing) = map.get_mut(&id) {
                        existing.full_size_lobby = false;
                        existing.window.set_title(&title);
                        existing.window.set_resizable(can_resize);
                        existing.window.set_deletable(true);
                        existing.window.resize(eff_w as i32, eff_h as i32);
                        if let Err(err) = existing.webview.load_url(&url) {
                            writer.emit(&HostEvent::Log {
                                id: id.clone(),
                                level: "error".to_string(),
                                message: format!("load_url failed: {err}"),
                            });
                        }
                        existing.window.show_all();
                        existing.window.present();
                        return true;
                    }
                }

                let window = gtk::Window::new(gtk::WindowType::Toplevel);
                window.set_title(&title);
                window.set_default_size(eff_w as i32, eff_h as i32);
                window.set_position(gtk::WindowPosition::Center);
                window.set_resizable(can_resize);
                window.set_deletable(true);

                let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
                window.add(&vbox);

                let del_windows = Rc::clone(windows);
                let del_writer = writer.clone();
                let del_id = id.clone();
                window.connect_delete_event(move |_win, _ev| {
                    if del_windows.borrow_mut().remove(&del_id).is_some() {
                        del_writer.emit(&HostEvent::WindowClosed { id: del_id.clone() });
                    }
                    gtk::glib::Propagation::Proceed
                });

                let built = WebViewBuilder::new()
                    .with_url(&url)
                    .with_hotkeys_zoom(false)
                    .with_back_forward_navigation_gestures(false)
                    .with_new_window_req_handler(|_| false)
                    .with_navigation_handler(|nav_url| is_safe_studio_navigation_url(&nav_url))
                    .with_devtools(cfg!(debug_assertions))
                    .build_gtk(&vbox);

                match built {
                    Ok(webview) => {
                        let wk = webview.webview();
                        dmrun_client::native_webview::linux_gtk::apply_webkit_hw_accel_settings(
                            &wk, false,
                        );
                        dmrun_client::native_webview::linux_gtk::harden_webkit_webview(
                            &wk,
                            cfg!(debug_assertions),
                        );
                        window.show_all();
                        window.present();
                        windows.borrow_mut().insert(
                            id,
                            HostedWindow {
                                window,
                                webview,
                                full_size_lobby: false,
                            },
                        );
                    }
                    Err(err) => {
                        window.close();
                        writer.emit(&HostEvent::Error {
                            message: format!("failed to create Studio WebView '{id}': {err}"),
                        });
                    }
                }
            }
            HostCommand::SetVisible { id, visible } => {
                if let Some(hosted) = windows.borrow().get(&id) {
                    if visible {
                        hosted.window.show_all();
                        hosted.window.present();
                    } else {
                        hosted.window.hide();
                    }
                }
            }
            HostCommand::ResizeWindow { id, width, height } => {
                if let Some(hosted) = windows.borrow().get(&id) {
                    let eff_w = if hosted.full_size_lobby {
                        width.max(1180)
                    } else {
                        width.max(240)
                    };
                    let eff_h = if hosted.full_size_lobby {
                        height.max(780)
                    } else {
                        height.max(160)
                    };
                    hosted.window.resize(eff_w as i32, eff_h as i32);
                }
            }
            HostCommand::FocusWindow { id } => {
                if let Some(hosted) = windows.borrow().get(&id) {
                    hosted.window.show_all();
                    hosted.window.present();
                }
            }
            HostCommand::CloseWindow { id } => {
                if let Some(hosted) = windows.borrow_mut().remove(&id) {
                    hosted.window.close();
                }
            }
            HostCommand::EvalJs { id, script } => {
                if let Some(hosted) = windows.borrow().get(&id) {
                    if let Err(err) = hosted.webview.evaluate_script(&script) {
                        writer.emit(&HostEvent::Log {
                            id,
                            level: "warn".to_string(),
                            message: format!("evaluate_script failed: {err}"),
                        });
                    }
                }
            }
            HostCommand::Shutdown => {
                close_all_windows(windows);
                return false;
            }
        }
        true
    }

    fn normalize_key(raw: &str) -> String {
        raw.trim()
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_string()
    }

    fn serve_dmrun_protocol(
        protocol_state: &Arc<RwLock<ProtocolState>>,
        agent: &ureq::Agent,
        uri: &str,
    ) -> CustomProtocolResponse {
        let (local_resp, origin, scope) = {
            let st = protocol_state.read();
            let resp = resolve_custom_protocol_from_map(&st.cache, uri);
            (resp, st.http_origin.clone(), st.cache_scope.clone())
        };
        if local_resp.status != 404 {
            return local_resp;
        }
        let Some(origin) = origin else {
            return local_resp;
        };

        let path_part = uri
            .strip_prefix("dmrun://rsc/")
            .or_else(|| uri.strip_prefix("DMRUN://rsc/"))
            .or_else(|| uri.strip_prefix("dmrun://"))
            .unwrap_or(uri);
        let without_query = path_part.split(['?', '#']).next().unwrap_or("");
        let norm = normalize_key(without_query);
        if norm.is_empty() || norm.split('/').any(|seg| seg == "..") {
            return local_resp;
        }

        let mut candidates = Vec::new();
        if let Some(sc) = scope.as_deref() {
            candidates.push(format!("{origin}/cache/{sc}/{norm}"));
        }
        candidates.push(format!("{origin}/rsc/{norm}"));
        candidates.push(format!("{origin}/cache/{norm}"));

        for url in candidates {
            if let Ok(resp) = agent.get(&url).call() {
                if resp.status() == 200 {
                    let content_type = resp
                        .header("content-type")
                        .map(str::to_string)
                        .unwrap_or_else(|| infer_mime_type(&norm).to_string());
                    let mut bytes = Vec::new();
                    if resp
                        .into_reader()
                        .take(32 * 1024 * 1024)
                        .read_to_end(&mut bytes)
                        .is_ok()
                    {
                        protocol_state.write().cache.insert(
                            norm.clone(),
                            CachedResource {
                                name: norm,
                                content_type: content_type.clone(),
                                bytes: bytes.clone(),
                            },
                        );
                        return CustomProtocolResponse {
                            status: 200,
                            content_type,
                            body: bytes,
                        };
                    }
                }
            }
        }

        local_resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_classifier_intercepts_byond_and_allows_safe_schemes() {
        assert_eq!(
            classify_navigation_url("byond://?src=0x1;act=join", None, None),
            NavDecision::Intercept("byond://?src=0x1;act=join".into())
        );
        assert_eq!(
            classify_navigation_url("BYOND://winset?command=.observe", None, None),
            NavDecision::Intercept("BYOND://winset?command=.observe".into())
        );
        assert_eq!(
            classify_navigation_url("?tgui=1&window_id=tgui-window-1&type=ready", None, None),
            NavDecision::Intercept("?tgui=1&window_id=tgui-window-1&type=ready".into())
        );
        assert_eq!(
            classify_navigation_url(
                "https://station.example.org/play/cache/abc/?_src_=prefs;act=ready",
                Some("https://station.example.org/play"),
                Some("abc")
            ),
            NavDecision::Intercept("?_src_=prefs;act=ready".into())
        );
        assert_eq!(
            classify_navigation_url("about:blank", None, None),
            NavDecision::Allow
        );
        assert_eq!(
            classify_navigation_url("https://station.example.org/play/cache/abc/tgui.bundle.js", None, None),
            NavDecision::Allow
        );
        assert_eq!(
            classify_navigation_url("dmrun://rsc/lobby.png", None, None),
            NavDecision::Allow
        );
        assert_eq!(
            classify_navigation_url("data:text/html,hi", None, None),
            NavDecision::Allow
        );
        assert_eq!(
            classify_navigation_url("file:///etc/passwd", None, None),
            NavDecision::Block
        );
    }

    #[test]
    fn capabilities_advertise_open_url_and_studio_nav_is_safe() {
        let caps = current_capabilities();
        assert!(caps.supported_commands.iter().any(|c| c == "open_url"));
        assert!(is_safe_studio_navigation_url("http://127.0.0.1:8400/?token=abc#atelier"));
        assert!(is_safe_studio_navigation_url("http://localhost:8400/#operator"));
        assert!(is_safe_studio_navigation_url("https://ops.example.com/studio/#operator"));
        assert!(is_safe_studio_navigation_url("blob:http://127.0.0.1:8400/abc"));
        assert!(!is_safe_studio_navigation_url("file:///etc/passwd"));
        assert!(!is_safe_studio_navigation_url("javascript:alert(1)"));
    }
}
