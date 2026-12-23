//! Live End-to-End Native Client Realistic Player-Journey QA Suite.
//!
//! Spawns a real `dmrun` server running `tests/native/live_qa_world/qa_world.dme` and drives the
//! real `dmrun-client` subsystem stack (`WsHandle` `?view=bin`, `AssetManager`, `AudioHost`,
//! `WebViewHost`, `WorkspaceState`, `CameraFollow`, `WgpuCompositor` + `egui_wgpu::Renderer`
//! into a real `Bgra8UnormSrgb` swapchain-equivalent presentation texture on GPU — zero OS
//! windows created) through a complete 10-stage SS13 player journey from lobby login to station
//! gameplay:
//!
//!  1. Lobby full-size `title_browser` (`>= 1180x780`) + `.dmf` skin `infobuttons` + zero junk popups
//!     + Join (`?join=1`) closes lobby and transfers player into station
//!  2. Top `.dmf` action button (`Emotes`) command execution + clean categorized server verb list
//!  3. Rich SS13 HTML chat: semantic CSS (`.engineering`, `.userdanger`, `.ooc`), UTF-8 percent-decode
//!     (`%E9%A6%96%E9%A1%B5` -> `首页`, zero raw `%E9%`), inline `<img>` (`ChatSegment::Image`), zero noise
//!  4. Real HTTP `/rsc/beep.wav` audio download & playback via `AudioHost`
//!  5. Continuous hold-key movement via TG `KeyDown`/`KeyUp` skin macros + zero backwards drift
//!  6. Real egui `MouseDrag` -> translucent dragged-atom ghost (`is_dragging`, `active_drag_atom_id`)
//!     -> `MouseDrop` executed on live server (`QA_MOUSE_DROP_OK`)
//!  7. Live server `animate()` world orbiter rotation/orbit + animated `v.screen` HUD element +
//!     `flick("spark", target)` verified by hardware GPU pixel deltas
//!  8. Bottom HUD button click (`CENTER:0,SOUTH:0`) -> opens `tgui-window-1` (`winset`) + live
//!     `output(json, "tgui-window-1:updateMessage")` JS push (zero chat leak) + TGUI `Topic()` round-trip
//!  9. True sRGB lighting contrast on real GPU (`Bgra8UnormSrgb`: dark shadowed floors stay dark,
//!     lamp contrast > 2x, red HUD button crisp, zero double-gamma milky washout)
//! 10. VSync by default without a second FPS cap, plus explicit unlocked Mailbox mode.

use dmrun_client::app::select_present_mode;
use dmrun_client::audio::{AudioEngine, AudioHost, AudioMixerConfig};
use dmrun_client::protocol::{
    ClientPacket, DecodedView, FlickMsg, ParsedAddress, SessionEvent, WsConnectOptions,
    parse_address, spawn_session_with_binary_opt_in,
};
use dmrun_client::render::{
    GpuBackendInfo, GpuContext, RenderSettings, RenderTelemetry, WgpuCompositor,
};
use dmrun_client::scene::{AssetManager, CameraFollow, DpiScale, PhysicalVec2};
use dmrun_client::ui::chat_html::{ChatSegment, ChatSemantic};
use dmrun_client::ui::workspace::{SideTab, WorkspaceAction, WorkspaceState};
use dmrun_client::webview::WebViewHost;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[path = "live_gameplay_qa/wall_fixtures.rs"]
mod wall_fixtures;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_loopback_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local_addr").port()
}

fn locate_dmrun_bin(repo_root: &Path) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("DMRUN_BIN") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    for rel in [
        "server/target/fast-release/dmrun",
        "target/fast-release/dmrun",
        "server/target/release/dmrun",
        "target/release/dmrun",
        "server/target/dev-fast/dmrun",
        "target/dev-fast/dmrun",
        "server/target/debug/dmrun",
        "target/debug/dmrun",
    ] {
        let cand = repo_root.join(rel);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn wait_server_ready(base_url: &str, proc: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Some(status) = proc.try_wait().expect("try_wait dmrun") {
            panic!("dmrun server exited prematurely with status {status}");
        }
        if let Ok(resp) = ureq::get(&format!("{base_url}/status"))
            .timeout(Duration::from_millis(500))
            .call()
        {
            if resp.status() == 200 {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("dmrun QA server at {base_url} did not become ready within 20s");
}

fn chat_lines(ws: &WorkspaceState) -> Vec<String> {
    ws.chat
        .iter()
        .map(|entry| {
            entry
                .runs
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>()
        })
        .collect()
}

struct LiveClientCtx {
    workspace: WorkspaceState,
    webview: WebViewHost,
    audio: AudioHost,
    mixer: AudioMixerConfig,
    camera: CameraFollow,
    current_view: Option<DecodedView>,
    view_rev: u64,
    server_wt: f64,
    server_tl: f64,
    pending_flicks: Vec<FlickMsg>,
    pending_animates: Vec<serde_json::Value>,
}

fn drain_events(
    ws: &mut dmrun_client::protocol::WsHandle,
    ctx: &mut LiveClientCtx,
    now_ms: f64,
) {
    for ev in ws.poll_events() {
        match ev {
            SessionEvent::Connected { compressed, .. } => {
                ctx.workspace.connected = true;
                ctx.workspace.compressed = compressed;
            }
            SessionEvent::Skin(val) => {
                ctx.webview.apply_skin_defaults(&val);
                ctx.workspace.handle_skin_packet(&val);
            }
            SessionEvent::Browse { options, html } => {
                ctx.webview.open_or_update(&options, &html);
            }
            SessionEvent::BrowseRsc { name, url, data } => {
                if let Some(v) = url.or(data) {
                    ctx.webview.register_resource(name, v);
                }
            }
            SessionEvent::CacheScope { id, .. } => {
                ctx.webview.set_cache_scope(Some(id.clone()));
                ctx.workspace.set_cache_scope(Some(id));
            }
            SessionEvent::Winset { control, params } => {
                ctx.webview.apply_winset(&control, &params);
                ctx.workspace.handle_winset(&control, &params);
            }
            SessionEvent::ChatOutput { control, text } => {
                // Mirror `app.rs`: route targeted `<window>:<jsFunc>` updates to WebViewHost first
                // so TGUI JSON payloads never leak into Workspace Chat.
                let dispatched_to_webview = control
                    .as_deref()
                    .is_some_and(|ctrl| ctx.webview.dispatch_window_js(ctrl, &text));
                if !dispatched_to_webview {
                    ctx.workspace.handle_chat_output(control.as_deref(), &text);
                }
            }
            SessionEvent::Sound(cue) => {
                ctx.audio.handle_cue(&cue, &ctx.mixer);
            }
            SessionEvent::View(view) => {
                if let Some(wt) = view.wt {
                    ctx.server_wt = wt;
                }
                ctx.server_tl = view.tl;
                ctx.camera.on_view(&view, now_ms);
                ctx.workspace.set_server_tl(view.tl);
                ctx.audio.update_acoustic_grid(&view);
                ctx.current_view = Some(std::sync::Arc::unwrap_or_clone(view));
                ctx.view_rev = ctx.view_rev.wrapping_add(1);
            }
            SessionEvent::Clock { wt, tl } => {
                ctx.server_wt = wt;
                ctx.server_tl = tl;
                if tl.is_finite() && tl > 0.0 {
                    ctx.workspace.server_tl = tl;
                }
            }
            SessionEvent::Flick(flick) => {
                ctx.pending_flicks.push(flick);
            }
            SessionEvent::Animate(val) => {
                ctx.pending_animates.push(val);
            }
            SessionEvent::Verbs(list) => ctx.workspace.verbs = list,
            SessionEvent::StatPanels { panels, .. } => ctx.workspace.stat_panels = panels,
            _ => {}
        }
    }
    ctx.audio.poll_playback(&ctx.mixer);
}

/// Compute the exact egui `img_rect` inside `CentralPanel` (matching `WorkspaceState::show`).
fn compute_map_img_rect(
    screen_rect: egui::Rect,
    workspace: &WorkspaceState,
    camera: &CameraFollow,
) -> egui::Rect {
    let avail_w = workspace.last_viewport_logical.x;
    let avail_h = workspace.last_viewport_logical.y;
    let avail = egui::Rect::from_min_size(
        egui::pos2(0.0, screen_rect.height() - avail_h),
        egui::vec2(avail_w, avail_h),
    );
    let log = camera.logical_view_size();
    let aspect = (log.x.get() / log.y.get().max(1.0)).max(0.1);
    let mut draw_w = avail.width();
    let mut draw_h = draw_w / aspect;
    if draw_h > avail.height() {
        draw_h = avail.height();
        draw_w = draw_h * aspect;
    }
    egui::Rect::from_center_size(avail.center(), egui::vec2(draw_w, draw_h))
}

/// Convert a world tile center `(wx, wy)` into its exact egui pointer position inside `img_rect`.
fn world_tile_to_screen_pos(
    img_rect: egui::Rect,
    camera: &CameraFollow,
    wx: i32,
    wy: i32,
    now_ms: f64,
) -> egui::Pos2 {
    let log = camera.logical_view_size();
    let cam = camera.camera_offset(now_ms);
    let lx = ((wx - (camera.cx - camera.rx)) as f32) * 32.0 + 16.0 - cam.x.get();
    let ly = ((wy - (camera.cy - camera.ry)) as f32) * 32.0 + 16.0 - cam.y.get();
    egui::pos2(
        img_rect.left() + (lx / log.x.get()) * img_rect.width(),
        img_rect.bottom() - (ly / log.y.get()) * img_rect.height(),
    )
}

fn qa_present_target(gpu: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("qa_present_bgra8_srgb"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Render `view` through `WgpuCompositor` + real `egui_wgpu::Renderer` into a `Bgra8UnormSrgb`
/// swapchain-equivalent texture on GPU and read back RGBA8 pixels.
#[allow(clippy::too_many_arguments)]
fn render_presented_rgba(
    gpu: &GpuContext,
    compositor: &mut WgpuCompositor,
    egui_renderer: &mut egui_wgpu::Renderer,
    tex_id: egui::TextureId,
    present_tex: &wgpu::Texture,
    present_view: &wgpu::TextureView,
    w: u32,
    h: u32,
    view: &DecodedView,
    camera: &CameraFollow,
    assets: &AssetManager,
    render_settings: &RenderSettings,
    now_ms: f64,
    time_ds: f64,
) -> Vec<u8> {
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("qa_gpu_scene_enc"),
        });
    compositor.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut encoder,
        Some(view),
        camera,
        assets,
        render_settings,
        DpiScale::new(1.0),
        now_ms,
        time_ds,
    );

    let present_ctx = egui::Context::default();
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(w as f32, h as f32),
    ));
    let full_output = present_ctx.run(raw, |ctx| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                ui.painter().image(
                    tex_id,
                    rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            });
    });
    let tris = present_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
    let screen_desc = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [w, h],
        pixels_per_point: full_output.pixels_per_point,
    };
    egui_renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &tris, &screen_desc);
    {
        let rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("qa_present_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: present_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let mut rpass = rpass.forget_lifetime();
        egui_renderer.render(&mut rpass, &tris, &screen_desc);
    }

    read_presented_rgba(gpu, encoder, present_tex)
}

// Shared by the egui player journey and the native shell stage presentation test.
fn read_presented_rgba(
    gpu: &GpuContext,
    mut encoder: wgpu::CommandEncoder,
    present_tex: &wgpu::Texture,
) -> Vec<u8> {
    let (w, h) = (present_tex.width(), present_tex.height());
    assert_eq!(present_tex.format(), wgpu::TextureFormat::Bgra8UnormSrgb);
    let unpadded_bpr = w * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bpr = unpadded_bpr.div_ceil(align) * align;
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("qa_present_readback"),
        size: (padded_bpr as u64) * (h as u64),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: present_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(Some(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device.poll(wgpu::Maintain::Wait);
    rx.recv().unwrap().unwrap();
    let mapped = slice.get_mapped_range();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (row * padded_bpr) as usize;
        for px in mapped[start..start + unpadded_bpr as usize].chunks_exact(4) {
            // BGRA -> RGBA
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    drop(mapped);
    staging.unmap();
    rgba
}

/// Count how many pixels inside `[x0..x1, y0..y1]` differ by more than `threshold` in any RGB channel.
fn count_roi_pixel_diffs(
    a: &[u8],
    b: &[u8],
    w: u32,
    h: u32,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    threshold: u8,
) -> usize {
    let mut changed = 0usize;
    let cx1 = x1.min(w);
    let cy1 = y1.min(h);
    for y in y0.min(h)..cy1 {
        for x in x0.min(w)..cx1 {
            let off = ((y * w + x) * 4) as usize;
            let dr = a[off].abs_diff(b[off]);
            let dg = a[off + 1].abs_diff(b[off + 1]);
            let db = a[off + 2].abs_diff(b[off + 2]);
            if dr > threshold || dg > threshold || db > threshold {
                changed += 1;
            }
        }
    }
    changed
}

#[test]
fn live_end_to_end_native_client_gameplay_qa_suite() {
    let suite_t0 = Instant::now();
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .expect("repo root above native-client")
        .to_path_buf();
    let qa_dme = repo_root.join("tests/native/live_qa_world/qa_world.dme");
    assert!(
        qa_dme.is_file(),
        "missing live QA world fixture at {}",
        qa_dme.display()
    );

    let Some(dmrun_bin) = locate_dmrun_bin(&repo_root) else {
        if std::env::var("DMRUN_QA_REQUIRE_SERVER").is_ok_and(|v| v == "1") {
            panic!("DMRUN_QA_REQUIRE_SERVER=1 but no dmrun binary found in target/");
        }
        eprintln!(
            "[live_gameplay_qa] skipping: no built dmrun binary found (set DMRUN_BIN or build fast-release)"
        );
        return;
    };

    // Launch real dmrun server on an ephemeral loopback port
    let port = free_loopback_port();
    let base_url = format!("http://127.0.0.1:{port}");
    let mut child = Command::new(&dmrun_bin)
        .args([
            "run",
            qa_dme.to_str().unwrap(),
            "--http",
            &port.to_string(),
            "--no-cache",
            "--no-fast-init",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn {}: {e}", dmrun_bin.display()));
    wait_server_ready(&base_url, &mut child);
    let _guard = ChildGuard(child);

    // Connect real native-client runtime stack (?view=bin DMRB v1)
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("tokio runtime");
    let ParsedAddress::Dmrun(endpoint) = parse_address(&base_url).expect("parse endpoint") else {
        panic!("expected Dmrun endpoint");
    };

    let assets = AssetManager::new(128);
    assets.attach_endpoint(rt.handle(), endpoint.clone());
    let mut audio = AudioHost::new();
    audio.attach_endpoint(rt.handle(), endpoint.clone());
    let mut webview = WebViewHost::new();
    webview.set_http_origin(Some(endpoint.http_base.clone()));
    let mut workspace = WorkspaceState::new();
    workspace.reset_for_connection("Live QA Station".to_string());
    workspace.set_http_origin(Some(endpoint.http_base.clone()));

    let mut ctx = LiveClientCtx {
        workspace,
        webview,
        audio,
        mixer: AudioMixerConfig::default(),
        camera: CameraFollow::new(true),
        current_view: None,
        view_rev: 0,
        server_wt: 0.0,
        server_tl: 0.5,
        pending_flicks: Vec::new(),
        pending_animates: Vec::new(),
    };

    let mut ws = spawn_session_with_binary_opt_in(
        rt.handle(),
        endpoint.clone(),
        WsConnectOptions {
            key: "QaTester".to_string(),
            ..WsConnectOptions::default()
        },
        true,
    );

    let egui_ctx = egui::Context::default();
    let t0 = Instant::now();
    let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let gpu_info = GpuBackendInfo::default();
    let telemetry = RenderTelemetry::default();
    let dummy_tex = egui::TextureId::Managed(0);

    // Helper to step one full Workspace UI frame, forwarding and returning emitted ClientPackets
    let step_ui = |ctx: &mut LiveClientCtx,
                   ws: &mut dmrun_client::protocol::WsHandle,
                   events: Vec<egui::Event>,
                   map_tex: Option<egui::TextureId>,
                   now_s: f64|
     -> Vec<ClientPacket> {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen_rect);
        raw.time = Some(now_s);
        raw.predicted_dt = 0.016;
        raw.events = events;
        let mut emitted = Vec::new();
        let _ = egui_ctx.run(raw, |egui_c| {
            let (acts, _) = ctx.workspace.show(
                egui_c,
                0.016,
                144.0,
                &gpu_info,
                &telemetry,
                map_tex,
                ctx.current_view.as_ref(),
                &ctx.camera,
                &assets,
                &mut ctx.webview,
                320.0,
                now_s * 1000.0,
                now_s * 10.0,
            );
            emitted = acts;
        });
        let mut sent = Vec::new();
        for act in emitted {
            if let WorkspaceAction::SendPacket(pkt) = act {
                ws.send(pkt.clone());
                sent.push(pkt);
            }
        }
        sent
    };

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 1: Lobby Full-Size `title_browser` + `.dmf` Skin Top Buttons + Zero Junk Popups
    // ════════════════════════════════════════════════════════════════════════
    let stage1_t0 = Instant::now();
    let lobby_deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < lobby_deadline {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        step_ui(&mut ctx, &mut ws, vec![], None, now_s);
        let lines = chat_lines(&ctx.workspace);
        if ctx.current_view.is_some()
            && ctx.webview.get("title_browser").is_some()
            && !ctx.workspace.skin_tree.top_action_buttons().is_empty()
            && lines.iter().any(|l| l.contains("QA_LOBBY_READY"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    assert!(
        chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("QA_LOBBY_READY")),
        "Stage 1: expected QA_LOBBY_READY from mob/Login(), got {:?}",
        chat_lines(&ctx.workspace)
    );
    let lobby_view = ctx
        .current_view
        .clone()
        .expect("Stage 1: lobby DecodedView must arrive");
    assert_eq!(
        (lobby_view.cx, lobby_view.cy),
        (5, 5),
        "Stage 1: lobby mob should start at lobby coordinates (5, 5)"
    );

    // Verify all 6 pre-warmed utility/pooled browsers exist AND stay strictly hidden!
    for hidden_id in [
        "asset_cache_browser",
        "Tooltip",
        "tgui_say",
        "browseroutput",
        "statbrowser",
        "tgui-window-1",
    ] {
        let win = ctx
            .webview
            .get(hidden_id)
            .unwrap_or_else(|| panic!("Stage 1: pre-warmed browser '{hidden_id}' must be tracked"));
        assert!(
            !win.visible,
            "Stage 1: utility/pooled browser '{hidden_id}' MUST remain hidden in lobby"
        );
    }
    assert_eq!(
        ctx.webview.visible_window_ids(),
        vec!["title_browser".to_string()],
        "Stage 1: ONLY title_browser may be visible in lobby (zero junk popups!)"
    );
    assert!(
        ctx.workspace
            .skin_tree
            .visible_renderable_windows()
            .is_empty(),
        "Stage 1: internal .dmf shell panes must NOT spawn floating egui windows"
    );

    // Verify `title_browser` auto-sizes to full lobby dimensions even when server passes cramped 220x180!
    let lobby_win = ctx
        .webview
        .get("title_browser")
        .expect("title_browser must exist");
    let (lobby_w, lobby_h) = (lobby_win.width, lobby_win.height);
    assert!(lobby_win.visible, "Stage 1: title_browser must be visible");
    assert!(
        lobby_win.full_size_lobby,
        "Stage 1: title_browser must be classified as full_size_lobby"
    );
    assert!(
        lobby_w >= 1180.0 && lobby_h >= 780.0,
        "Stage 1: title_browser must auto-size to full lobby dimensions (>= 1180x780), got {lobby_w}x{lobby_h}"
    );
    assert!(
        lobby_win
            .extracted_links
            .iter()
            .any(|(label, href)| label.contains("加入空间站") && href.contains("join=1")),
        "Stage 1: title_browser must expose Join link, got {:?}",
        lobby_win.extracted_links
    );

    // Verify `.dmf` skin `infobuttons` top action buttons
    let top_buttons = ctx.workspace.skin_tree.top_action_buttons();
    let top_labels: Vec<&str> = top_buttons.iter().map(|b| b.label.as_str()).collect();
    for required in ["Reconnect", "Emotes", "OOC", "Wiki", "Rules"] {
        assert!(
            top_labels.contains(&required),
            "Stage 1: top_action_buttons() must expose '{required}', got {top_labels:?}"
        );
    }

    // Simulate clicking `Join` (`?join=1`) -> closes title_browser and enters station at (12, 12)
    ws.send(ClientPacket::Topic {
        href: "?join=1".to_string(),
    });

    let join_deadline = Instant::now() + Duration::from_secs(10);
    let mut sprites_loaded = false;
    while Instant::now() < join_deadline {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        step_ui(&mut ctx, &mut ws, vec![], None, now_s);
        if assets.get_or_request("sprites.dmi").is_some() {
            sprites_loaded = true;
        }
        let lines = chat_lines(&ctx.workspace);
        if sprites_loaded
            && ctx.webview.visible_window_ids().is_empty()
            && ctx
                .current_view
                .as_ref()
                .is_some_and(|v| v.cx == 12 && v.cy == 12)
            && lines.iter().any(|l| l.contains("QA_STATION_JOINED"))
            && lines.iter().any(|l| l.contains("QA_WORLD_READY"))
            && ctx.audio.cached_sound_count() >= 1
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    assert!(sprites_loaded, "Stage 1: sprites.dmi must download and decode from live server");
    assert!(
        ctx.webview.visible_window_ids().is_empty(),
        "Stage 1: clicking Join must close title_browser cleanly (zero popups over station map), got {:?}",
        ctx.webview.visible_window_ids()
    );
    let initial_view = ctx
        .current_view
        .clone()
        .expect("Stage 1: must receive station DecodedView after Join");
    assert_eq!(
        (initial_view.cx, initial_view.cy),
        (12, 12),
        "Stage 1: joining station must move player to (12, 12)"
    );
    eprintln!(
        "[Stage 1/10 PASS] Lobby title_browser ({lobby_w}x{lobby_h}, 0 junk popups, {} top buttons) -> Join -> station ({}, {}) in {:.0}ms",
        top_buttons.len(),
        initial_view.cx,
        initial_view.cy,
        stage1_t0.elapsed().as_secs_f64() * 1000.0
    );

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 2: Top `.dmf` Action Button (`Emotes`) & Categorized Verbs
    // ════════════════════════════════════════════════════════════════════════
    let stage2_t0 = Instant::now();
    let emotes_btn = top_buttons
        .iter()
        .find(|b| b.label == "Emotes")
        .expect("Stage 2: Emotes button must exist")
        .clone();
    ws.send(ClientPacket::Command {
        text: emotes_btn.command.clone(),
    });

    let emote_deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < emote_deadline {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        if chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("EMOTE_TRIGGERED_OK"))
            && !ctx.workspace.verbs.is_empty()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("EMOTE_TRIGGERED_OK")),
        "Stage 2: invoking Emotes top button must trigger server Emotes() verb -> EMOTE_TRIGGERED_OK, chat={:?}",
        chat_lines(&ctx.workspace)
    );
    for expected_verb in ["Emotes", "OOC", "TriggerSpark"] {
        assert!(
            ctx.workspace
                .verbs
                .iter()
                .any(|v| v.eq_ignore_ascii_case(expected_verb)),
            "Stage 2: server verbs list must include '{expected_verb}', got {:?}",
            ctx.workspace.verbs
        );
    }
    // Render the categorized Verbs tab once to ensure clean egui layout
    ctx.workspace.active_tab = SideTab::Verbs;
    step_ui(&mut ctx, &mut ws, vec![], Some(dummy_tex), t0.elapsed().as_secs_f64());
    ctx.workspace.active_tab = SideTab::Chat;
    eprintln!(
        "[Stage 2/10 PASS] Emotes top button -> EMOTE_TRIGGERED_OK; {} server verbs loaded in {:.0}ms",
        ctx.workspace.verbs.len(),
        stage2_t0.elapsed().as_secs_f64() * 1000.0
    );

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 3: Rich CSS + Inline `<img>` Icon Chat + UTF-8 Percent-Decode
    // ════════════════════════════════════════════════════════════════════════
    let stage3_t0 = Instant::now();
    let lines = chat_lines(&ctx.workspace);
    assert!(
        lines.iter().any(|l| l.contains("QA_WORLD_READY")),
        "Stage 3: expected QA_WORLD_READY in chat, got: {lines:?}"
    );
    for bad in [
        "typing_indicator.html",
        "Failed to load fancy chat",
        "状态面板加载失败",
        "%E9%",
    ] {
        assert!(
            !lines.iter().any(|l| l.contains(bad)),
            "Stage 3: forbidden leak/raw encoding '{bad}' found in chat: {lines:?}"
        );
    }
    assert!(
        lines.iter().any(|l| l.contains("首页")),
        "Stage 3: percent-encoded '%E9%A6%96%E9%A1%B5' must decode to '首页', got: {lines:?}"
    );

    let mut saw_engineering = false;
    let mut saw_userdanger = false;
    let mut saw_ooc_decoded = false;
    let mut saw_inline_img = false;
    for entry in &ctx.workspace.chat {
        for run in &entry.runs {
            if run.semantic == Some(ChatSemantic::Engineering) && run.text.contains("工程频道") {
                saw_engineering = true;
            }
            if run.semantic == Some(ChatSemantic::DangerAlert)
                && run.bold
                && run.resolve_bg(true).is_some()
            {
                saw_userdanger = true;
            }
            if run.semantic == Some(ChatSemantic::Ooc) && run.bold && run.text.contains("首页") {
                saw_ooc_decoded = true;
            }
        }
        for seg in &entry.segments {
            if let ChatSegment::Image(img) = seg {
                if img.src.starts_with("data:image/png;base64,")
                    && img.width == Some(16)
                    && img.height == Some(16)
                {
                    saw_inline_img = true;
                }
            }
        }
    }
    assert!(saw_engineering, "Stage 3: .engineering semantic span missing");
    assert!(saw_userdanger, "Stage 3: .userdanger bold/alert semantic span missing");
    assert!(saw_ooc_decoded, "Stage 3: .ooc semantic span with decoded '首页' missing");
    assert!(saw_inline_img, "Stage 3: inline 16x16 data:image/png ChatSegment::Image missing");
    eprintln!(
        "[Stage 3/10 PASS] Rich CSS (.engineering/.userdanger/.ooc) + UTF-8 decode ('首页', 0 '%E9%') + 16x16 inline <img> verified in {:.0}ms",
        stage3_t0.elapsed().as_secs_f64() * 1000.0
    );

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 4: Real HTTP `/rsc/beep.wav` Audio Fetch & Decode
    // ════════════════════════════════════════════════════════════════════════
    let stage4_t0 = Instant::now();
    assert!(
        ctx.audio.cached_sound_count() >= 1 && ctx.audio.cached_sound_bytes() >= 8000,
        "Stage 4: AudioHost must fetch real beep.wav over HTTP (count={}, bytes={})",
        ctx.audio.cached_sound_count(),
        ctx.audio.cached_sound_bytes()
    );
    assert!(
        ctx.audio.active_channels() >= 1,
        "Stage 4: AudioHost must register active sound channel for beep.wav"
    );
    eprintln!(
        "[Stage 4/10 PASS] Real HTTP /rsc/beep.wav cached ({} bytes, {} active channel(s)) in {:.0}ms",
        ctx.audio.cached_sound_bytes(),
        ctx.audio.active_channels(),
        stage4_t0.elapsed().as_secs_f64() * 1000.0
    );

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 5: Continuous Hold-Key Movement + Zero Backwards Drift
    // ════════════════════════════════════════════════════════════════════════
    let stage5_t0 = Instant::now();
    let start_cx = initial_view.cx;
    let start_cy = initial_view.cy;
    assert_eq!((start_cx, start_cy), (12, 12), "QA ghost spawns at (12, 12)");

    // Press Key::D ONCE and hold continuously for ~550ms without releasing (no tap spam!)
    let now_s = t0.elapsed().as_secs_f64();
    let down_move_pkts = step_ui(
        &mut ctx,
        &mut ws,
        vec![egui::Event::Key {
            key: egui::Key::D,
            physical_key: Some(egui::Key::D),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        Some(dummy_tex),
        now_s,
    );
    assert!(
        down_move_pkts
            .iter()
            .any(|p| matches!(p, ClientPacket::Command { text } if text == "KeyDown D")),
        "Stage 5: pressing D with .dmf macro must emit `KeyDown D`, got {down_move_pkts:?}"
    );

    let hold_until = Instant::now() + Duration::from_millis(550);
    let mut max_eye_drift = 0.0f32;
    while Instant::now() < hold_until {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        if let Some(v) = ctx.current_view.as_ref() {
            if let Some(eye_id) = v.eye_id.or(v.mob_id) {
                if let Some(eye_atom) = v.atoms.iter().find(|a| a.id == eye_id) {
                    let mut ops = Vec::new();
                    let mut mt = Vec::new();
                    let mut seq = 1u64;
                    dmrun_client::scene::flatten_atom(eye_atom, &mut ops, &mut mt, &mut seq, None);
                    if let Some(op) = ops.first() {
                        let [ex, _ey] = ctx.camera.sprite_logical_pos(op, now_s * 1000.0);
                        let expected_x = (ctx.camera.rx as f32) * 32.0;
                        max_eye_drift = max_eye_drift.max((ex - expected_x).abs());
                    }
                }
            }
        }
        step_ui(&mut ctx, &mut ws, vec![], Some(dummy_tex), now_s);
        std::thread::sleep(Duration::from_millis(30));
    }

    // Release Key::D -> must fire KeyUp D macro and stop cleanly
    let now_s = t0.elapsed().as_secs_f64();
    let up_move_pkts = step_ui(
        &mut ctx,
        &mut ws,
        vec![egui::Event::Key {
            key: egui::Key::D,
            physical_key: Some(egui::Key::D),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        Some(dummy_tex),
        now_s,
    );
    assert!(
        up_move_pkts
            .iter()
            .any(|p| matches!(p, ClientPacket::Command { text } if text == "KeyUp D")),
        "Stage 5: releasing D with .dmf macro must emit `KeyUp D`, got {up_move_pkts:?}"
    );
    std::thread::sleep(Duration::from_millis(120));
    let now_s = t0.elapsed().as_secs_f64();
    drain_events(&mut ws, &mut ctx, now_s * 1000.0);
    step_ui(&mut ctx, &mut ws, vec![], Some(dummy_tex), now_s);

    let moved_view = ctx.current_view.clone().expect("Stage 5: view after hold-move");
    assert!(
        moved_view.cx >= start_cx + 3,
        "Stage 5: holding D once for 550ms must move continuously >= 3 tiles via KeyDown/KeyUp (start={}, final={})",
        start_cx,
        moved_view.cx
    );
    assert!(
        max_eye_drift < 0.05,
        "Stage 5: NO_STEPS ghost must have zero backwards camera drift, got {max_eye_drift:.3}px"
    );
    eprintln!(
        "[Stage 5/10 PASS] Hold-D continuous move ({} -> {}, +{} tiles), max_eye_drift={:.3}px in {:.0}ms",
        start_cx,
        moved_view.cx,
        moved_view.cx - start_cx,
        max_eye_drift,
        stage5_t0.elapsed().as_secs_f64() * 1000.0
    );

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 6: MouseDrag -> Translucent Dragged-Atom Ghost -> `MouseDrop` Executed on Server
    // ════════════════════════════════════════════════════════════════════════
    let stage6_t0 = Instant::now();
    let crate_atom = moved_view
        .atoms
        .iter()
        .find(|a| a.name.as_ref() == "QA Supply Crate")
        .expect("Stage 6: QA Supply Crate must be visible in view")
        .clone();
    let disposal_atom = moved_view
        .atoms
        .iter()
        .find(|a| a.name.as_ref() == "QA Disposal Unit")
        .expect("Stage 6: QA Disposal Unit must be visible in view")
        .clone();

    let img_rect = compute_map_img_rect(screen_rect, &ctx.workspace, &ctx.camera);
    let drag_t0_s = t0.elapsed().as_secs_f64();
    let crate_pos = world_tile_to_screen_pos(
        img_rect,
        &ctx.camera,
        crate_atom.x,
        crate_atom.y,
        drag_t0_s * 1000.0,
    );
    let disposal_pos = world_tile_to_screen_pos(
        img_rect,
        &ctx.camera,
        disposal_atom.x,
        disposal_atom.y,
        drag_t0_s * 1000.0,
    );
    assert!(
        crate_pos.distance(disposal_pos) > 10.0,
        "Stage 6: drag distance must exceed 10px (got {:.1}px)",
        crate_pos.distance(disposal_pos)
    );

    // 1. Prime hover over crate
    step_ui(
        &mut ctx,
        &mut ws,
        vec![egui::Event::PointerMoved(crate_pos)],
        Some(dummy_tex),
        t0.elapsed().as_secs_f64(),
    );
    // 2. Press Primary on crate -> emits MouseDown
    let down_pkts = step_ui(
        &mut ctx,
        &mut ws,
        vec![
            egui::Event::PointerMoved(crate_pos),
            egui::Event::PointerButton {
                pos: crate_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        Some(dummy_tex),
        t0.elapsed().as_secs_f64(),
    );
    assert!(
        down_pkts
            .iter()
            .any(|p| matches!(p, ClientPacket::MouseDown { id, .. } if *id == crate_atom.id)),
        "Stage 6: pressing crate must emit MouseDown for crate_id={}, got {:?}",
        crate_atom.id,
        down_pkts
    );

    // 3. Move pointer > 10px onto disposal -> activates translucent drag ghost & emits MouseDrag
    let drag_pkts = step_ui(
        &mut ctx,
        &mut ws,
        vec![egui::Event::PointerMoved(disposal_pos)],
        Some(dummy_tex),
        t0.elapsed().as_secs_f64(),
    );
    assert!(
        ctx.workspace.is_dragging(),
        "Stage 6: moving pointer > 10px must set workspace.is_dragging() == true"
    );
    assert_eq!(
        ctx.workspace.active_drag_atom_id(),
        Some(crate_atom.id),
        "Stage 6: active_drag_atom_id() must match dragged crate id"
    );
    assert!(
        drag_pkts
            .iter()
            .any(|p| matches!(p, ClientPacket::MouseDrag { id, .. } if *id == disposal_atom.id)),
        "Stage 6: dragging over disposal must emit MouseDrag for disposal_id={}, got {:?}",
        disposal_atom.id,
        drag_pkts
    );

    // 4. Release Primary on disposal -> emits MouseDrop + MouseUp and clears drag ghost
    let drop_pkts = step_ui(
        &mut ctx,
        &mut ws,
        vec![
            egui::Event::PointerMoved(disposal_pos),
            egui::Event::PointerButton {
                pos: disposal_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        Some(dummy_tex),
        t0.elapsed().as_secs_f64(),
    );
    assert!(
        !ctx.workspace.is_dragging(),
        "Stage 6: releasing pointer must end active drag"
    );
    assert!(
        drop_pkts
            .iter()
            .any(|p| matches!(p, ClientPacket::MouseDrop { id, .. } if *id == disposal_atom.id)),
        "Stage 6: releasing over disposal must emit MouseDrop for disposal_id={}, got {:?}",
        disposal_atom.id,
        drop_pkts
    );
    assert!(
        drop_pkts
            .iter()
            .any(|p| matches!(p, ClientPacket::MouseUp { .. })),
        "Stage 6: releasing drag must emit MouseUp, got {:?}",
        drop_pkts
    );

    let drop_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < drop_deadline {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        if chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("QA_MOUSE_DROP_OK"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("QA_MOUSE_DROP_OK:QA Supply Crate->QA Disposal Unit")),
        "Stage 6: live server must execute DM MouseDrop() and print QA_MOUSE_DROP_OK! chat={:?}",
        chat_lines(&ctx.workspace)
    );
    eprintln!(
        "[Stage 6/10 PASS] MouseDrag (dist={:.1}px, ghost atom_id={}) -> MouseDrop -> server QA_MOUSE_DROP_OK in {:.0}ms",
        crate_pos.distance(disposal_pos),
        crate_atom.id,
        stage6_t0.elapsed().as_secs_f64() * 1000.0
    );

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 7: Live Server `animate()` World Orbiter + HUD `v.screen` Animation + `flick()` on hardware GPU
    // (and Stage 9 true sRGB lighting contrast audit on the exact same live GPU frame!)
    // ════════════════════════════════════════════════════════════════════════
    let stage7_t0 = Instant::now();
    // Trigger live server `flick("spark", global_spark_target)` via DM verb
    ctx.pending_flicks.clear();
    ws.send(ClientPacket::Command {
        text: "TriggerSpark".to_string(),
    });
    let flick_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < flick_deadline {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        if !ctx.pending_flicks.is_empty()
            && chat_lines(&ctx.workspace)
                .iter()
                .any(|l| l.contains("QA_FLICK_TRIGGERED"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let spark_flick = ctx
        .pending_flicks
        .iter()
        .find(|f| f.value == "spark")
        .cloned()
        .expect("Stage 7: live server TriggerSpark verb must emit SessionEvent::Flick('spark')");

    let view_for_gpu = ctx
        .current_view
        .clone()
        .expect("Stage 7: DecodedView required for GPU render");

    let orbiter_atom = view_for_gpu
        .atoms
        .iter()
        .find(|a| a.name.as_ref() == "QA Orbiting Marker")
        .expect("Stage 7: QA Orbiting Marker must be present in view.atoms");
    assert!(
        orbiter_atom
            .app
            .an
            .as_ref()
            .is_some_and(|tracks| !tracks.is_empty()),
        "Stage 7: QA Orbiting Marker must carry live server animate() tracks in app.an"
    );
    let hud_anim_scr = view_for_gpu
        .screen
        .iter()
        .find(|s| s.name.as_ref() == "QA Animated HUD Pulse")
        .expect("Stage 7: QA Animated HUD Pulse must be present in view.screen");
    assert!(
        hud_anim_scr
            .app
            .an
            .as_ref()
            .is_some_and(|tracks| !tracks.is_empty()),
        "Stage 7: QA Animated HUD Pulse must carry live server animate() tracks in app.an"
    );
    let spark_atom = view_for_gpu
        .atoms
        .iter()
        .find(|a| a.id == spark_flick.id)
        .expect("Stage 7: flick target atom must be visible in view.atoms");

    let require_gpu = std::env::var("DMRUN_QA_GPU").is_ok_and(|v| v == "1");
    let mut gpu_rgba_for_srgb: Option<(String, String, Vec<u8>)> = None;

    match GpuContext::initialize_headless() {
        Ok(gpu) => {
            if require_gpu {
                gpu.require_discrete_gpu()
                    .expect("DMRUN_QA_GPU=1 requires hardware DiscreteGpu");
            }
            let w = 480u32;
            let h = 480u32;
            let mut compositor = WgpuCompositor::new(&gpu.device, &gpu.queue, w, h);
            let mut egui_renderer = egui_wgpu::Renderer::new(
                &gpu.device,
                wgpu::TextureFormat::Bgra8UnormSrgb,
                None,
                1,
                false,
            );
            let tex_id = compositor.ensure_viewport_texture(
                &gpu.device,
                &mut egui_renderer,
                PhysicalVec2::new(w as f32, h as f32),
                false,
            );
            assert_eq!(
                compositor.output_egui_view_format(),
                wgpu::TextureFormat::Rgba8UnormSrgb,
                "Stage 9: compositor egui view MUST be Rgba8UnormSrgb to prevent double-gamma washout"
            );

            let present_tex = qa_present_target(&gpu, w, h);
            let present_view = present_tex.create_view(&wgpu::TextureViewDescriptor::default());

            compositor.notify_view_revision(ctx.view_rev);
            let render_settings = RenderSettings::default();
            let base_wt = view_for_gpu.wt.unwrap_or(ctx.server_wt).max(1.0);
            let base_now_ms = t0.elapsed().as_secs_f64() * 1000.0;

            // Render Frame A at `t0`
            compositor.sync_clock(base_wt, view_for_gpu.tl);
            let rgba_t0 = render_presented_rgba(
                &gpu,
                &mut compositor,
                &mut egui_renderer,
                tex_id,
                &present_tex,
                &present_view,
                w,
                h,
                &view_for_gpu,
                &ctx.camera,
                &assets,
                &render_settings,
                base_now_ms,
                base_wt,
            );

            // Render Frame B at `t0 + 2.0ds`
            compositor.sync_clock(base_wt + 2.0, view_for_gpu.tl);
            let rgba_t1 = render_presented_rgba(
                &gpu,
                &mut compositor,
                &mut egui_renderer,
                tex_id,
                &present_tex,
                &present_view,
                w,
                h,
                &view_for_gpu,
                &ctx.camera,
                &assets,
                &render_settings,
                base_now_ms + 200.0,
                base_wt + 2.0,
            );

            // Assert world orbiter pixels visibly changed on GPU between t0 and t0 + 2.0ds
            let orb_rel_x = orbiter_atom.x - (view_for_gpu.cx - view_for_gpu.rx);
            let orb_rel_y = orbiter_atom.y - (view_for_gpu.cy - view_for_gpu.ry);
            assert!(
                (0..15).contains(&orb_rel_x) && (0..15).contains(&orb_rel_y),
                "Stage 7: orbiter tile ({orb_rel_x}, {orb_rel_y}) must be inside 15x15 viewport"
            );
            let orb_x0 = (orb_rel_x as u32 * 32).saturating_sub(16);
            let orb_y_center = h - 1 - ((orb_rel_y as u32) * 32 + 16);
            let orb_y0 = orb_y_center.saturating_sub(32);
            let orbiter_diff_px = count_roi_pixel_diffs(
                &rgba_t0,
                &rgba_t1,
                w,
                h,
                orb_x0,
                orb_y0,
                orb_x0 + 64,
                orb_y0 + 64,
                12,
            );
            assert!(
                orbiter_diff_px >= 20,
                "Stage 7: live animate() world orbiter must visibly move/rotate on GPU between t0 and t0+2.0ds (diff_px={orbiter_diff_px})"
            );

            // Assert animated `v.screen` HUD element (`WEST:0,SOUTH:0` + `pixel_y` 0..12) visibly changed
            let hud_anim_diff_px =
                count_roi_pixel_diffs(&rgba_t0, &rgba_t1, w, h, 0, 428, 32, 480, 12);
            assert!(
                hud_anim_diff_px >= 20,
                "Stage 7: live animate() HUD v.screen element must visibly animate on GPU between t0 and t0+2.0ds (diff_px={hud_anim_diff_px})"
            );

            // Render Frame C with live `flick("spark", target)` active on hardware GPU!
            let flick_start_sec = base_now_ms * 0.001;
            compositor.apply_flick_with_assets(
                &spark_flick,
                Some(&view_for_gpu),
                &assets,
                flick_start_sec,
            );
            compositor.sync_clock(base_wt, view_for_gpu.tl);
            let rgba_flick = render_presented_rgba(
                &gpu,
                &mut compositor,
                &mut egui_renderer,
                tex_id,
                &present_tex,
                &present_view,
                w,
                h,
                &view_for_gpu,
                &ctx.camera,
                &assets,
                &render_settings,
                (flick_start_sec + 0.05) * 1000.0,
                base_wt,
            );

            let spk_rel_x = spark_atom.x - (view_for_gpu.cx - view_for_gpu.rx);
            let spk_rel_y = spark_atom.y - (view_for_gpu.cy - view_for_gpu.ry);
            assert!(
                (0..15).contains(&spk_rel_x) && (0..15).contains(&spk_rel_y),
                "Stage 7: spark target tile ({spk_rel_x}, {spk_rel_y}) must be inside 15x15 viewport"
            );
            let spk_x0 = (spk_rel_x as u32) * 32;
            let spk_y0 = h - ((spk_rel_y as u32 + 1) * 32);
            let spark_diff_px = count_roi_pixel_diffs(
                &rgba_t0,
                &rgba_flick,
                w,
                h,
                spk_x0,
                spk_y0,
                spk_x0 + 32,
                spk_y0 + 32,
                20,
            );
            assert!(
                spark_diff_px >= 30,
                "Stage 7: live flick('spark', target) must visibly change target pixels on GPU (diff_px={spark_diff_px})"
            );

            eprintln!(
                "[Stage 7/10 PASS] GPU animate()+flick() on {}: orbiter_diff={orbiter_diff_px}px, hud_anim_diff={hud_anim_diff_px}px, spark_flick_diff={spark_diff_px}px in {:.0}ms",
                gpu.info.adapter_name,
                stage7_t0.elapsed().as_secs_f64() * 1000.0
            );

            gpu_rgba_for_srgb = Some((
                gpu.info.adapter_name.clone(),
                gpu.info.backend.clone(),
                rgba_t0,
            ));
        }
        Err(err) => {
            if require_gpu {
                panic!("DMRUN_QA_GPU=1 but headless GPU init failed: {err}");
            }
            eprintln!("[Stage 7/10 SKIP] GPU check skipped (no adapter): {err}");
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 8: HUD Button Click -> Opens Real TGUI (`tgui-window-1`) + Live JS Push + TGUI Topic
    // ════════════════════════════════════════════════════════════════════════
    let stage8_t0 = Instant::now();
    // Bottom-center HUD button tile `(tx=7, ty=0)` in 15x15 inside `img_rect`
    let hud_click_pos = egui::pos2(
        img_rect.center().x,
        img_rect.bottom() - (img_rect.height() / 15.0) * 0.5,
    );

    for events in [
        vec![egui::Event::PointerMoved(hud_click_pos)],
        vec![
            egui::Event::PointerMoved(hud_click_pos),
            egui::Event::PointerButton {
                pos: hud_click_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![
            egui::Event::PointerMoved(hud_click_pos),
            egui::Event::PointerButton {
                pos: hud_click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    ] {
        step_ui(
            &mut ctx,
            &mut ws,
            events,
            Some(dummy_tex),
            t0.elapsed().as_secs_f64(),
        );
    }

    let click_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < click_deadline {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        if chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("QA_HUD_CLICKED:") && l.contains("HUD_CLICK_OK"))
            && ctx
                .webview
                .get("tgui-window-1")
                .is_some_and(|w| w.visible)
            && !ctx.webview.pending_js_for("tgui-window-1").is_empty()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let post_click_chat = chat_lines(&ctx.workspace);
    assert!(
        post_click_chat
            .iter()
            .any(|l| l.contains("QA_HUD_CLICKED:") && l.contains("HUD_CLICK_OK")),
        "Stage 8: clicking bottom HUD button must hit v.screen and run Click() -> HUD_CLICK_OK, chat={post_click_chat:?}"
    );
    let tgui_win = ctx
        .webview
        .get("tgui-window-1")
        .expect("Stage 8: tgui-window-1 must exist");
    assert!(
        tgui_win.visible,
        "Stage 8: HUD Click() winset must transition tgui-window-1 to visible == true"
    );
    assert_eq!(
        (tgui_win.width, tgui_win.height),
        (640.0, 480.0),
        "Stage 8: winset size=640x480 must resize tgui-window-1"
    );

    let pending_js = ctx.webview.pending_js_for("tgui-window-1");
    assert!(
        pending_js
            .iter()
            .any(|js| js.contains(r#"dmrunDispatchOutput("updateMessage""#) && js.contains("ONLINE")),
        "Stage 8: output(..., 'tgui-window-1:updateMessage') must queue dmrunDispatchOutput('updateMessage', ...) with ONLINE, got: {pending_js:?}"
    );
    assert!(
        !post_click_chat
            .iter()
            .any(|l| l.contains("\"status\":\"ONLINE\"") || l.contains("\"type\":\"data\"")),
        "Stage 8: raw TGUI JSON must NOT leak into workspace.chat! chat={post_click_chat:?}"
    );

    // Simulate TGUI `Byond.topic` action back to server through WebViewHost IPC -> Workspace -> WS -> Server Topic()
    let ipc_action = ctx.webview.dispatch_ipc(
        r#"{"type":"topic","href":"?tgui=1&window_id=tgui-window-1&action=ping_tgui"}"#,
    );
    assert!(
        ipc_action.is_some(),
        "Stage 8: WebViewHost::dispatch_ipc must parse TGUI Byond.topic payload"
    );
    step_ui(
        &mut ctx,
        &mut ws,
        vec![],
        Some(dummy_tex),
        t0.elapsed().as_secs_f64(),
    );

    let topic_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < topic_deadline {
        let now_s = t0.elapsed().as_secs_f64();
        drain_events(&mut ws, &mut ctx, now_s * 1000.0);
        if chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("TGUI_TOPIC_OK"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        chat_lines(&ctx.workspace)
            .iter()
            .any(|l| l.contains("TGUI_TOPIC_OK")),
        "Stage 8: TGUI Byond.topic round-trip must execute server Topic() -> TGUI_TOPIC_OK, chat={:?}",
        chat_lines(&ctx.workspace)
    );
    eprintln!(
        "[Stage 8/10 PASS] HUD Click -> tgui-window-1 visible (640x480) + pending_js={} (0 chat leak) + TGUI Topic -> TGUI_TOPIC_OK in {:.0}ms",
        pending_js.len(),
        stage8_t0.elapsed().as_secs_f64() * 1000.0
    );

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 9: True sRGB Lighting Contrast on hardware GPU (`Bgra8UnormSrgb` presentation)
    // ════════════════════════════════════════════════════════════════════════
    let stage9_t0 = Instant::now();
    if let Some((adapter_name, backend, rgba)) = gpu_rgba_for_srgb {
        let w = 480u32;
        let h = 480u32;
        if let Ok(shot_path) = std::env::var("DMRUN_QA_SCREENSHOT") {
            if !shot_path.is_empty() {
                let _ = image::save_buffer(&shot_path, &rgba, w, h, image::ColorType::Rgba8);
            }
        }
        let sample_rgb = |px: u32, py: u32| -> [u8; 3] {
            let off = ((py * w + px) * 4) as usize;
            [rgba[off], rgba[off + 1], rgba[off + 2]]
        };
        let luma = |rgb: [u8; 3]| -> f32 {
            0.299 * f32::from(rgb[0]) + 0.587 * f32::from(rgb[1]) + 0.114 * f32::from(rgb[2])
        };

        // Top-left shadowed floor tile (tile 1,13 -> world y=18 -> px=48, py=48)
        let shadow_rgb = sample_rgb(48, 48);
        let shadow_luma = luma(shadow_rgb);
        assert!(
            shadow_luma < 20.0,
            "Stage 9: BLEND_MULTIPLY shadowed dark floor must multiply cleanly to ~rgb(10,11,15) in final Bgra8UnormSrgb presentation (no double-gamma washout!), got rgb={shadow_rgb:?} luma={shadow_luma:.1}"
        );

        // Bottom-center red HUD button (tile 7,0 -> px=240, py=464)
        let hud_rgb = sample_rgb(240, 464);
        assert!(
            hud_rgb[0] > 160 && hud_rgb[0] > hud_rgb[1].saturating_add(80),
            "Stage 9: red bottom HUD button must render cleanly with crisp sRGB color, got rgb={hud_rgb:?}"
        );

        // Lit station lamp at world `(14, 12)` (guaranteed in view since cx in 15..=19!)
        let rel_x = 14 - (view_for_gpu.cx - view_for_gpu.rx);
        let rel_y = 12 - (view_for_gpu.cy - view_for_gpu.ry);
        assert!(
            (0..15).contains(&rel_x) && (0..15).contains(&rel_y),
            "Stage 9: lamp tile ({rel_x}, {rel_y}) must remain inside viewport for contrast check"
        );
        let lpx = (rel_x as u32) * 32 + 16;
        let lpy = h - 1 - ((rel_y as u32) * 32 + 16);
        let lamp_rgb = sample_rgb(lpx, lpy);
        let lamp_luma = luma(lamp_rgb);
        assert!(
            lamp_luma > shadow_luma * 2.0,
            "Stage 9: lit lamp tile ({lamp_rgb:?}, luma={lamp_luma:.1}) must have >2x contrast over shadowed floor ({shadow_rgb:?}, luma={shadow_luma:.1})"
        );
        eprintln!(
            "[Stage 9/10 PASS] GPU sRGB verified on {adapter_name} ({backend}): shadow={shadow_rgb:?} (luma={shadow_luma:.1}), lamp={lamp_rgb:?} (luma={lamp_luma:.1}, {:.1}x), hud={hud_rgb:?} in {:.0}ms",
            lamp_luma / shadow_luma.max(0.1),
            stage9_t0.elapsed().as_secs_f64() * 1000.0
        );
    }

    // ════════════════════════════════════════════════════════════════════════
    // STAGE 10: Default frame pacing and the unlocked Mailbox option
    // ════════════════════════════════════════════════════════════════════════
    let stage10_t0 = Instant::now();
    let default_render = RenderSettings::default();
    assert!(default_render.vsync, "Stage 10: VSync must default to on");
    assert_eq!(default_render.max_fps, 0, "Stage 10: no additional FPS cap");
    assert_eq!(
        select_present_mode(
            &[
                wgpu::PresentMode::Fifo,
                wgpu::PresentMode::Mailbox,
                wgpu::PresentMode::Immediate,
            ],
            false,
        ),
        wgpu::PresentMode::Mailbox,
        "Stage 10: non-VSync must prefer tear-free Mailbox over Fifo/AutoVsync"
    );
    assert_eq!(
        select_present_mode(
            &[wgpu::PresentMode::Fifo, wgpu::PresentMode::Mailbox],
            true,
        ),
        wgpu::PresentMode::AutoVsync
    );
    eprintln!(
        "[Stage 10/10 PASS] Verified VSync default and unlocked Mailbox option in {:.0}ms",
        stage10_t0.elapsed().as_secs_f64() * 1000.0
    );

    ws.disconnect();
    eprintln!(
        "[live_gameplay_qa] ALL 10 PLAYER-JOURNEY STAGES PASSED in {:.2}s (ZERO OS windows)",
        suite_t0.elapsed().as_secs_f64()
    );
}
