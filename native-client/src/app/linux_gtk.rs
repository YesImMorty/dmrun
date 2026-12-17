use super::*;
use crate::native_webview::StageViewportRect;
use crate::native_webview::linux_gtk::{
    LinuxGtkHostHandle, LinuxGtkOverlayHost, LinuxTickControl, LinuxWakeSchedule,
};
use crate::native_webview::linux_wayland::compute_wayland_physical_stage_rect;

/// Select the optimal Wayland Vulkan swapchain present mode:
/// `Mailbox` -> `Immediate` -> `Fifo` (fallback first available).
///
/// On Wayland, compositor commits are always tear-free and VSync pacing is driven by
/// `wl_surface.frame()` callbacks; `Mailbox` / `Immediate` eliminate the 1000 ms
/// `vkAcquireNextImageKHR` occlusion stall that `Fifo` exhibits on inactive workspaces.
pub(crate) fn select_wayland_present_mode(
    available: &[wgpu::PresentMode],
) -> wgpu::PresentMode {
    if available.contains(&wgpu::PresentMode::Mailbox) {
        wgpu::PresentMode::Mailbox
    } else if available.contains(&wgpu::PresentMode::Immediate) {
        wgpu::PresentMode::Immediate
    } else if available.contains(&wgpu::PresentMode::Fifo) {
        wgpu::PresentMode::Fifo
    } else {
        available
            .first()
            .copied()
            .unwrap_or(wgpu::PresentMode::Fifo)
    }
}

/// Prefer an sRGB surface format (matching `WgpuCompositor`'s linear/sRGB output decode),
/// falling back to the adapter's first advertised format.
pub(crate) fn select_wayland_surface_format(
    formats: &[wgpu::TextureFormat],
) -> Option<wgpu::TextureFormat> {
    formats
        .iter()
        .copied()
        .find(|f| f.is_srgb())
        .or_else(|| formats.first().copied())
}

/// Prefer `PreMultiplied` alpha so areas outside `#stage` clear to transparent (preserving
/// rounded frameless window corners cleanly), falling back to `Auto` -> `Opaque`.
pub(crate) fn select_wayland_alpha_mode(
    modes: &[wgpu::CompositeAlphaMode],
) -> wgpu::CompositeAlphaMode {
    if modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
        wgpu::CompositeAlphaMode::PreMultiplied
    } else if modes.contains(&wgpu::CompositeAlphaMode::Auto) {
        wgpu::CompositeAlphaMode::Auto
    } else if modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
        wgpu::CompositeAlphaMode::Opaque
    } else {
        modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto)
    }
}

#[inline]
pub(crate) fn clear_color_for_alpha_mode(mode: wgpu::CompositeAlphaMode) -> wgpu::Color {
    if mode == wgpu::CompositeAlphaMode::PreMultiplied {
        wgpu::Color::TRANSPARENT
    } else {
        wgpu::Color::BLACK
    }
}

/// Determine whether a Wayland subsurface tick should skip GPU rendering because the
/// window is unfocused and occluded (the compositor has not replied `wl_callback.done`
/// to our last committed `wl_surface.frame()`).
///
/// Unlike unfocused visible windows (where `wl_callback.done` arrives within one refresh
/// so `frame_callback_pending == false` before the 30 FPS deadline fires), an occluded
/// window on an inactive Wayland workspace holds `frame_callback_pending == true`,
/// yielding 0% GPU while keeping network/chat/audio live on the 16 ms housekeeping timer.
#[inline]
pub(crate) fn should_skip_occluded_wayland_render(
    saw_vsync: bool,
    from_vsync: bool,
    window_focused: bool,
    frame_callback_pending: bool,
) -> bool {
    saw_vsync && !from_vsync && !window_focused && frame_callback_pending
}

/// Compute both:
/// 1. The true Wayland fractional-DPI physical `#stage` container bounds `[sx, sy, sw, sh]`
///    (snapped outward, clamped to `[surface_w, surface_h]`) passed to `set_stage_viewport`
///    and `compute_optimal_output_dims`.
/// 2. The exact GTK logical cutout `StageViewportRect` derived from the fitted map present
///    rect `compute_stage_present_rect([sx, sy, sw, sh], logical, cfg)` divided by
///    `effective_scale` (so letterbox bars remain opaque `#101219` and zero transparent
///    1px seams appear at fractional scales).
pub(crate) fn resolve_wayland_stage_and_cutout(
    raw_stage: StageViewportRect,
    gtk_scale: f64,
    alloc_w: f64,
    alloc_h: f64,
    effective_scale: f64,
    surface_w: u32,
    surface_h: u32,
    logical_view: [f32; 2],
    viewport_cfg: &ViewportConfig,
) -> Option<([u32; 4], StageViewportRect)> {
    let logical_rect = raw_stage.logical_rect_for_allocation(gtk_scale, alloc_w, alloc_h)?;
    let stage_phys =
        compute_wayland_physical_stage_rect(logical_rect, effective_scale, surface_w, surface_h);
    let [fit_x, fit_y, fit_w, fit_h] = compute_stage_present_rect(
        stage_phys,
        [logical_view[0].max(1.0), logical_view[1].max(1.0)],
        viewport_cfg,
    );
    let cutout = StageViewportRect::from_physical_and_dpr(
        fit_x as i32,
        fit_y as i32,
        fit_w,
        fit_h,
        effective_scale,
    );
    Some((stage_phys, cutout))
}

enum LinuxPresenter {
    WaylandSwapchain {
        surface: wgpu::Surface<'static>,
        surface_config: wgpu::SurfaceConfiguration,
        present_modes: Vec<wgpu::PresentMode>,
        clear_color: wgpu::Color,
        pending_gpu_frames: Arc<AtomicU32>,
        last_geom: (i32, i32, u64),
        revealed: bool,
        surface_dirty: bool,
    },
    CairoReadback {
        bgra: bool,
        presented_size: Option<(u32, u32)>,
        stage_changed_since_present: bool,
    },
}

/// Owns the active Linux GPU context + presenter and enforces strict teardown order:
/// 1. Drop `LinuxPresenter` (dropping `wgpu::Surface<'static>` FIRST!).
/// 2. Drop `GpuContext` + `WgpuCompositor`.
/// 3. Tear down the Wayland `wl_subsurface` + `child_surface` + `GSource` (idempotent).
struct LinuxGpuSession {
    presenter: Option<LinuxPresenter>,
    gpu_and_comp: Option<(GpuContext, WgpuCompositor)>,
    gtk_handle: LinuxGtkHostHandle,
}

impl LinuxGpuSession {
    fn teardown(&mut self) {
        self.presenter.take();
        self.gpu_and_comp.take();
        self.gtk_handle.teardown_wayland_subsurface();
    }
}

impl Drop for LinuxGpuSession {
    fn drop(&mut self) {
        self.teardown();
    }
}

fn configure_gpu_budgets_and_autotune(
    app: &mut DmrunApp,
    gpu: &GpuContext,
    require_discrete_gpu: bool,
) -> Result<(), String> {
    if require_discrete_gpu {
        gpu.require_discrete_gpu()?;
    }
    app.assets.set_ram_budget_bytes(if gpu.info.is_low_vram() {
        LOW_VRAM_ASSET_RAM_BYTES
    } else {
        DEFAULT_ASSET_RAM_BYTES
    });
    if !app.is_automated_run() && app.config.auto_tune_for_low_vram_v5(gpu.info.memory_tier()) {
        app.camera.smooth_camera = app.config.render.smooth_camera;
        let _ = app.config.save_default();
    }
    app.cached_gpu_info = gpu.info.clone();
    Ok(())
}

impl DmrunApp {
    pub(super) fn run_linux_gtk_overlay(launch_opts: LaunchOptions) -> Result<(), String> {
        let mut app = Self::new(launch_opts.clone())?;
        app.frameless_active = true;
        app.cached_webview_backend = "linux-gtk-webkit".to_string();
        let initial_mode = if launch_opts.is_game_window_mode() {
            NativeMode::InGame
        } else {
            NativeMode::Launcher
        };
        let bridge_url = app.start_ui_bridge_if_needed()?.url_for_mode(initial_mode);
        if !launch_opts.is_game_window_mode() {
            app.init_web_launcher_if_needed();
        }

        let init_w = launch_opts
            .viewport_size
            .map_or(app.config.window_size[0] as u32, |s| s[0])
            .max(640);
        let init_h = launch_opts
            .viewport_size
            .map_or(app.config.window_size[1] as u32, |s| s[1])
            .max(480);

        let window_title = if launch_opts.is_game_window_mode() {
            let t = app.workspace.server_title.trim();
            if t.is_empty() {
                "DMRun — Game Window".to_string()
            } else {
                format!("{t} — DMRun")
            }
        } else {
            let brand = app.config.preset_brand.name.trim();
            if brand.is_empty() || brand.eq_ignore_ascii_case("DMRun") {
                "DMRun Launcher".to_string()
            } else {
                format!("{brand} — DMRun")
            }
        };

        let profile_subdir = if launch_opts.is_game_window_mode() {
            "game"
        } else {
            "launcher"
        };
        let user_data_dir = default_user_data_dir("webkit").join(profile_subdir);
        let is_game_window = launch_opts.is_game_window_mode();

        // Construct GTK host FIRST so on Wayland `wl_display*` + `child_wl_surface*` exist
        // before `wgpu` creates its Vulkan swapchain surface.
        let host = LinuxGtkOverlayHost::new(
            &window_title,
            NativeWebViewConfig {
                initial_url: Some(bridge_url),
                initial_visible: true,
                width: init_w,
                height: init_h,
                scale_factor: 1.0,
                user_data_dir: Some(user_data_dir),
                transparent: is_game_window,
                ..Default::default()
            },
        )?;
        app.window_focused = host.handle().is_focused();

        let mut session = LinuxGpuSession {
            presenter: None,
            gpu_and_comp: None,
            gtk_handle: host.handle(),
        };

        if is_game_window {
            let gpu_pref = gpu_name(app.config.render.gpu_preference);

            // Fast zero-copy path: Wayland `wl_subsurface` + `wgpu::Backends::VULKAN` SwapChain.
            if let Some((wl_display_ptr, wl_surface_ptr)) = host.handle().wayland_raw_handles() {
                let surface_target = wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: raw_window_handle::RawDisplayHandle::Wayland(
                        raw_window_handle::WaylandDisplayHandle::new(wl_display_ptr),
                    ),
                    raw_window_handle: raw_window_handle::RawWindowHandle::Wayland(
                        raw_window_handle::WaylandWindowHandle::new(wl_surface_ptr),
                    ),
                };
                // SAFETY: `wl_display_ptr` belongs to GDK (alive for the GTK main loop) and
                // `wl_surface_ptr` is owned by `WaylandSubsurfaceHost`; `LinuxGpuSession::teardown`
                // guarantees `wgpu::Surface<'static>` is dropped BEFORE `child_surface.destroy()`.
                match unsafe {
                    GpuContext::initialize_for_raw_surface_with_preference(
                        wgpu::Backends::VULKAN,
                        surface_target,
                        gpu_pref,
                    )
                } {
                    Ok((gpu, surface)) => {
                        if let Err(err) = configure_gpu_budgets_and_autotune(
                            &mut app,
                            &gpu,
                            launch_opts.require_discrete_gpu,
                        ) {
                            drop(surface);
                            drop(gpu);
                            host.handle().teardown_wayland_subsurface();
                            return Err(err);
                        }
                        let caps = surface.get_capabilities(&gpu.adapter);
                        if let Some(format) = select_wayland_surface_format(&caps.formats) {
                            let present_mode = select_wayland_present_mode(&caps.present_modes);
                            let alpha_mode = select_wayland_alpha_mode(&caps.alpha_modes);
                            let clear_color = clear_color_for_alpha_mode(alpha_mode);
                            let (alloc_w, alloc_h, _) =
                                host.handle().window_logical_size_and_scale();
                            let eff_scale = host.handle().wayland_effective_scale();
                            let (buf_w, buf_h) = host
                                .handle()
                                .sync_wayland_geometry()
                                .unwrap_or((init_w.max(1), init_h.max(1)));
                            let surface_config = wgpu::SurfaceConfiguration {
                                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                                format,
                                width: buf_w.max(1),
                                height: buf_h.max(1),
                                present_mode,
                                alpha_mode,
                                view_formats: vec![],
                                desired_maximum_frame_latency: desired_frame_latency_for_gpu(
                                    gpu.info.is_software(),
                                ),
                            };
                            surface.configure(&gpu.device, &surface_config);
                            let comp = WgpuCompositor::new_for_gpu(&gpu, 480, 480);
                            app.cached_webview_backend =
                                "linux-wayland-subsurface-webkit".to_string();
                            tracing::info!(
                                "Wayland zero-copy Vulkan SwapChain active (size={}x{}, scale={:.3}, format={:?}, present={:?}, alpha={:?}, latency={})",
                                surface_config.width,
                                surface_config.height,
                                eff_scale,
                                surface_config.format,
                                surface_config.present_mode,
                                surface_config.alpha_mode,
                                surface_config.desired_maximum_frame_latency,
                            );
                            session.gpu_and_comp = Some((gpu, comp));
                            session.presenter = Some(LinuxPresenter::WaylandSwapchain {
                                surface,
                                surface_config,
                                present_modes: caps.present_modes,
                                clear_color,
                                pending_gpu_frames: Arc::new(AtomicU32::new(0)),
                                last_geom: (alloc_w, alloc_h, eff_scale.to_bits()),
                                revealed: false,
                                surface_dirty: true,
                            });
                        } else {
                            tracing::warn!(
                                "Wayland Vulkan surface reported no supported formats; falling back to async Cairo readback"
                            );
                            drop(surface);
                            drop(gpu);
                            host.handle().disable_wayland_subsurface();
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            "Wayland Vulkan subsurface init failed ({err}); falling back to async Cairo readback"
                        );
                        host.handle().disable_wayland_subsurface();
                    }
                }
            }

            // Fallback path (X11, non-Vulkan, or `DMRUN_DISABLE_WAYLAND_SUBSURFACE=1`):
            // headless wgpu + async 3-slot BGRA Cairo readback.
            if session.gpu_and_comp.is_none() {
                let gpu = GpuContext::initialize_headless_with_preference(gpu_pref)?;
                configure_gpu_budgets_and_autotune(
                    &mut app,
                    &gpu,
                    launch_opts.require_discrete_gpu,
                )?;
                let bgra = cfg!(target_endian = "little")
                    && gpu
                        .adapter
                        .get_texture_format_features(wgpu::TextureFormat::Bgra8Unorm)
                        .allowed_usages
                        .contains(
                            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                        );
                let comp = WgpuCompositor::new_for_gpu(&gpu, 480, 480);
                session.gpu_and_comp = Some((gpu, comp));
                session.presenter = Some(LinuxPresenter::CairoReadback {
                    bgra,
                    presented_size: None,
                    stage_changed_since_present: true,
                });
            }
        }

        let gpu_info = app.cached_gpu_info.clone();
        tracing::info!(
            "Linux GTK Frameless Overlay + WebKitGTK 4.1 active (mode={}, presenter={}, gpu={} [{} / {}])",
            if is_game_window {
                "game-window"
            } else {
                "launcher"
            },
            match session.presenter.as_ref() {
                Some(LinuxPresenter::WaylandSwapchain { .. }) => "wayland-vulkan-subsurface",
                Some(LinuxPresenter::CairoReadback { .. }) => "cairo-bgra-readback",
                None => "webview-only",
            },
            gpu_info.adapter_name,
            gpu_info.backend,
            gpu_info.device_type
        );

        let mut last_stage: Option<StageViewportRect> = None;
        let mut saw_vsync = false;
        let mut last_render = Instant::now() - Duration::from_millis(20);
        let mut last_fps_sample = Instant::now();
        let mut last_wayland_perf_log = Instant::now();
        let mut wayland_present_count: u64 = 0;
        let mut wayland_skip_count: u64 = 0;
        let mut wayland_vsync_count: u64 = 0;
        let mut wayland_busy_count: u64 = 0;
        let mut sum_render_us: u64 = 0;
        let mut sum_acquire_us: u64 = 0;
        let mut sum_submit_us: u64 = 0;
        let mut sum_vk_present_us: u64 = 0;
        let mut sum_poll_us: u64 = 0;
        let mut next_present_at: Option<Instant> = None;

        host.run_with_frame_timing(
            is_game_window,
            Duration::from_millis(16),
            move |gtk_handle, timing| {
                let from_vsync = timing.is_some();
                if from_vsync {
                    saw_vsync = true;
                }
                let now = Instant::now();
                let dt = (now - app.last_frame).as_secs_f32().clamp(0.0005, 0.1);
                app.last_frame = now;
                let now_s = (now - app.start_instant).as_secs_f64();
                let now_ms = now_s * 1000.0;
                let time_ds = app.current_time_ds(now_ms, now_s);

                // Pump async readback (Cairo path) or non-blocking device poll (Wayland path) first.
                let mut presented_async = false;
                if let (Some((gpu, compositor)), Some(presenter)) =
                    (session.gpu_and_comp.as_mut(), session.presenter.as_mut())
                {
                    match presenter {
                        LinuxPresenter::CairoReadback { bgra, .. } => {
                            let is_bgra = *bgra;
                            presented_async = compositor.poll_async_readback_with(
                                &gpu.device,
                                |w, h, padded_bpr, rgba| {
                                    gtk_handle.present_mapped(w, h, padded_bpr, rgba, is_bgra);
                                },
                            );
                        }
                        LinuxPresenter::WaylandSwapchain { .. } => {
                            if tracing::enabled!(tracing::Level::DEBUG) {
                                let t0 = Instant::now();
                                gpu.device.poll(wgpu::Maintain::Poll);
                                sum_poll_us =
                                    sum_poll_us.saturating_add(t0.elapsed().as_micros() as u64);
                            } else {
                                gpu.device.poll(wgpu::Maintain::Poll);
                            }
                        }
                    }
                }
                if presented_async {
                    let sample_ms = (now - last_fps_sample).as_secs_f32() * 1000.0;
                    last_fps_sample = now;
                    if sample_ms > 0.25 {
                        app.record_frame_sample(sample_ms);
                    }
                }

                for ev in gtk_handle.poll_events() {
                    match ev {
                        NativeWebViewEvent::WindowStateChanged {
                            maximized,
                            fullscreen,
                            focused,
                        } => {
                            app.window_maximized = maximized;
                            app.window_fullscreen = fullscreen;
                            app.window_focused = focused;
                            app.audio.set_window_focused(focused, &app.config.audio);
                            app.push_window_state();
                        }
                        NativeWebViewEvent::Error(err) => {
                            tracing::warn!("Linux WebKitGTK event error: {err}");
                        }
                        _ => {}
                    }
                }

                app.toasts.step(dt);
                let (alloc_w, alloc_h, gtk_scale_int) = gtk_handle.window_logical_size_and_scale();
                let gtk_scale = gtk_scale_int as f64;
                let width = alloc_w.max(1) as u32;
                let height = alloc_h.max(1) as u32;
                if !app.window_maximized && !app.window_fullscreen && width >= 320 && height >= 240
                {
                    app.config.window_size = [width as f32, height as f32];
                }
                if gtk_handle.take_close_request() {
                    if app.should_confirm_window_exit() {
                        app.exit_confirm_pending = true;
                        if let Some(bridge) = app.ui_bridge.as_ref() {
                            bridge.send_json(&serde_json::json!({"t":"confirm_exit"}));
                        }
                    } else {
                        app.pending_quit = true;
                    }
                }
                if let Some(ws) = app.ws.as_ref() {
                    let (mw, mh) = app.stage_rect.map_or((width, height), |sr| {
                        (sr.w.max(64.) as u32, sr.h.max(64.) as u32)
                    });
                    ws.update_viewport(ViewportMetrics {
                        map_width: mw,
                        map_height: mh,
                        window_width: width,
                        window_height: height,
                    });
                }
                app.drain_network_events(now_ms);
                app.poll_web_launcher_bg();
                app.drain_ui_bridge_events(
                    session.gpu_and_comp.as_mut().map(|(_, c)| c),
                    now_ms,
                    now_s,
                    time_ds,
                );
                app.poll_audio();
                if let Some((_, compositor)) = session.gpu_and_comp.as_mut() {
                    app.flush_pending_animations(compositor, dt as f64, now_s);
                    app.flush_compositor_updates(compositor, now_s, time_ds);
                }
                app.push_status_telemetry(&gpu_info, dt);
                app.push_telemetry_if_enabled(
                    &gpu_info,
                    session.gpu_and_comp.as_ref().map(|(_, c)| &c.telemetry),
                );

                if app.pending_window_drag {
                    app.pending_window_drag = false;
                    gtk_handle.begin_drag();
                }
                if let Some(edge) = app.pending_window_resize.take() {
                    gtk_handle.begin_resize(edge);
                }
                if app.pending_window_minimize {
                    app.pending_window_minimize = false;
                    gtk_handle.minimize();
                }
                if app.pending_window_toggle_maximize {
                    app.pending_window_toggle_maximize = false;
                    gtk_handle.toggle_maximize();
                }
                if app.pending_fullscreen_toggle {
                    app.pending_fullscreen_toggle = false;
                    gtk_handle.set_fullscreen(!gtk_handle.is_fullscreen());
                }
                if app.pending_open_launcher {
                    app.pending_open_launcher = false;
                    // Keep active Game Window connected and open Launcher in its own process!
                    app.spawn_launcher_window();
                }
                if app.pending_quit {
                    app.pending_quit = false;
                    if !app.is_automated_run() {
                        let _ = app.config.save_window_layout_default();
                    }
                    app.studio_bridge.lock().stop();
                    app.disconnect_inner(false);
                    if let Some(bridge) = app.ui_bridge.take() {
                        bridge.shutdown();
                    }
                    app.rt.shutdown_bounded();
                    // CRITICAL ORDER: drop wgpu::Surface -> drop GPU/compositor -> tear down
                    // Wayland subsurface BEFORE gtk::main_quit() hides/destroys the GTK window!
                    session.teardown();
                    return LinuxTickControl {
                        keep_running: false,
                        wants_high_rate_poll: false,
                    };
                }

                if let (Some((gpu, compositor)), Some(presenter)) =
                    (session.gpu_and_comp.as_mut(), session.presenter.as_mut())
                {
                    match presenter {
                        LinuxPresenter::WaylandSwapchain {
                            surface,
                            surface_config,
                            present_modes,
                            clear_color,
                            pending_gpu_frames,
                            last_geom,
                            revealed,
                            surface_dirty,
                        } => {
                            if !gtk_handle.has_wayland_subsurface() {
                                return LinuxTickControl {
                                    keep_running: true,
                                    wants_high_rate_poll: false,
                                };
                            }

                            let effective_scale = gtk_handle.wayland_effective_scale();
                            let geom_key = (alloc_w, alloc_h, effective_scale.to_bits());
                            if *last_geom != geom_key || app.pending_vsync_reconfigure {
                                *last_geom = geom_key;
                                app.pending_vsync_reconfigure = false;
                                if let Some((buf_w, buf_h)) = gtk_handle.sync_wayland_geometry() {
                                    let target_mode = select_wayland_present_mode(present_modes);
                                    if surface_config.width != buf_w.max(1)
                                        || surface_config.height != buf_h.max(1)
                                        || surface_config.present_mode != target_mode
                                    {
                                        surface_config.width = buf_w.max(1);
                                        surface_config.height = buf_h.max(1);
                                        surface_config.present_mode = target_mode;
                                        surface.configure(&gpu.device, surface_config);
                                        *surface_dirty = true;
                                    }
                                }
                            }
                            if app.swapchain_dirty {
                                app.swapchain_dirty = false;
                                *surface_dirty = true;
                            }

                            // Compute true fractional-DPI physical `#stage` viewport AFTER
                            // `drain_ui_bridge_events` (overriding raw WebKit integer-DPR `phys_*`).
                            let logical = app.camera.logical_view_size();
                            let cfg = compositor.viewport_config();
                            let stage_bounds_phys = if let Some(sr) = app.stage_rect {
                                let raw_stage = StageViewportRect::from_physical_dpr_and_viewport(
                                    sr.phys_x, sr.phys_y, sr.phys_w, sr.phys_h, sr.dpr, sr.vw,
                                    sr.vh,
                                );
                                if let Some((stage_phys, cutout_rect)) =
                                    resolve_wayland_stage_and_cutout(
                                        raw_stage,
                                        gtk_scale,
                                        alloc_w as f64,
                                        alloc_h as f64,
                                        effective_scale,
                                        surface_config.width,
                                        surface_config.height,
                                        [logical.x.get().max(1.0), logical.y.get().max(1.0)],
                                        &cfg,
                                    )
                                {
                                    compositor.set_stage_viewport(
                                        stage_phys[0],
                                        stage_phys[1],
                                        stage_phys[2],
                                        stage_phys[3],
                                    );
                                    if last_stage != Some(cutout_rect) {
                                        last_stage = Some(cutout_rect);
                                        *surface_dirty = true;
                                        gtk_handle.set_stage_rect(Some(cutout_rect));
                                    }
                                    Some(stage_phys)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };

                            let memory_tier = gpu.info.memory_tier();
                            let is_low_vram = gpu.info.is_low_vram();
                            let is_software = gpu.info.is_software();
                            let effective_vsync = effective_swapchain_vsync(
                                app.config.render.vsync,
                                app.config.render.max_fps,
                            );
                            let target_interval = compute_target_frame_interval(
                                app.config.render.max_fps,
                                effective_vsync,
                                is_low_vram,
                                app.window_focused,
                            );
                            let max_in_flight = max_in_flight_frames_for_gpu(is_software);
                            let gpu_busy =
                                pending_gpu_frames.load(Ordering::Acquire) >= max_in_flight;
                            if gpu_busy {
                                wayland_busy_count = wayland_busy_count.saturating_add(1);
                            }
                            let callback_pending = gtk_handle.is_wayland_frame_callback_pending();
                            let skip_occluded = should_skip_occluded_wayland_render(
                                saw_vsync || *revealed,
                                from_vsync,
                                app.window_focused,
                                callback_pending,
                            );
                            let edge = timing.map_or(now, |tick| tick.edge);
                            let should_draw = !skip_occluded
                                && app.current_view.is_some()
                                && !gpu_busy
                                && should_render_linux_gtk_frame(
                                    edge,
                                    from_vsync,
                                    effective_vsync,
                                    target_interval,
                                    last_render,
                                    &mut next_present_at,
                                );

                            let mut acquire_retry_needed = false;
                            if should_draw {
                                let render_now_ms = app.frame_clock.at(now_ms);
                                let render_ds =
                                    app.current_time_ds(render_now_ms, render_now_ms / 1000.0);
                                let render_dt = edge
                                    .saturating_duration_since(last_render)
                                    .as_secs_f32()
                                    .min(0.1);
                                last_render = edge;

                                let (target_w, target_h) = compute_optimal_output_dims(
                                    stage_bounds_phys,
                                    [logical.x.get(), logical.y.get()],
                                    &cfg,
                                    app.config.render.resolution_scale,
                                    app.config.render.preset,
                                    memory_tier,
                                );
                                if compositor.resize_output(&gpu.device, target_w, target_h) {
                                    *surface_dirty = true;
                                }

                                let mut live_extras = app
                                    .bench
                                    .as_ref()
                                    .and_then(|b| b.synthetic_extras.clone())
                                    .map(|mut ex| {
                                        ex.dt = render_dt;
                                        ex
                                    })
                                    .unwrap_or(SceneExtras {
                                        dt: render_dt,
                                        ..SceneExtras::default()
                                    });
                                if let Some(ghost) = app
                                    .stage_pointer
                                    .drag_ghost
                                    .as_ref()
                                    .filter(|g| g.is_active())
                                {
                                    let use_group =
                                        app.current_view.as_ref().map_or(true, |v| v.pipeline);
                                    live_extras.extra_overlay_ops = ghost.build_draw_ops(use_group);
                                }

                                let mut encoder = gpu.device.create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("dmrun_linux_wayland_frame"),
                                    },
                                );
                                let perf_debug = tracing::enabled!(tracing::Level::DEBUG);
                                let t_render = perf_debug.then(Instant::now);
                                compositor.notify_view_revision(app.view_rev);
                                compositor.render_scene_with_extras(
                                    &gpu.device,
                                    &gpu.queue,
                                    &mut encoder,
                                    app.current_view.as_ref(),
                                    &app.camera,
                                    &app.assets,
                                    &app.config.render,
                                    DpiScale::new(effective_scale as f32),
                                    render_now_ms,
                                    render_ds,
                                    Some(&live_extras),
                                );
                                if let Some(t0) = t_render {
                                    sum_render_us =
                                        sum_render_us.saturating_add(t0.elapsed().as_micros() as u64);
                                }

                                // Static frame skip: keep the previously committed swapchain image
                                // on screen with 0% GPU while keeping VSync heartbeat alive!
                                if compositor.telemetry.frame_cache_hit
                                    && !*surface_dirty
                                    && *revealed
                                {
                                    drop(encoder);
                                    gtk_handle.commit_wayland_frame_heartbeat();
                                    let sample_ms =
                                        (now - last_fps_sample).as_secs_f32() * 1000.0;
                                    last_fps_sample = now;
                                    wayland_skip_count = wayland_skip_count.saturating_add(1);
                                    if from_vsync {
                                        wayland_vsync_count = wayland_vsync_count.saturating_add(1);
                                    }
                                    if sample_ms > 0.25 {
                                        app.record_frame_sample(sample_ms);
                                    }
                                } else {
                                    let t_acq = perf_debug.then(Instant::now);
                                    let tex_res = surface.get_current_texture();
                                    if let Some(t0) = t_acq {
                                        sum_acquire_us = sum_acquire_us
                                            .saturating_add(t0.elapsed().as_micros() as u64);
                                    }
                                    match tex_res {
                                        Ok(frame) => {
                                            let t_sub = perf_debug.then(Instant::now);
                                            let view = frame.texture.create_view(
                                                &wgpu::TextureViewDescriptor::default(),
                                            );
                                            compositor.present_to_surface_view(
                                                &gpu.device,
                                                &gpu.queue,
                                                &mut encoder,
                                                &view,
                                                surface_config.format,
                                                [surface_config.width, surface_config.height],
                                                *clear_color,
                                                &app.config.render,
                                            );
                                            submit_frame_tracked(
                                                &gpu.queue,
                                                encoder.finish(),
                                                pending_gpu_frames,
                                            );
                                            if let Some(t0) = t_sub {
                                                sum_submit_us = sum_submit_us
                                                    .saturating_add(t0.elapsed().as_micros() as u64);
                                            }
                                            // Arm wl_surface.frame() right before present() so
                                            // vkQueuePresentKHR commits buffer + callback atomically.
                                            let t_vk = perf_debug.then(Instant::now);
                                            gtk_handle.request_wayland_frame_callback();
                                            frame.present();
                                            gtk_handle.flush_wayland();
                                            if let Some(t0) = t_vk {
                                                sum_vk_present_us = sum_vk_present_us
                                                    .saturating_add(t0.elapsed().as_micros() as u64);
                                            }
                                            *surface_dirty = false;

                                            if !*revealed && last_stage.is_some() {
                                                *revealed = true;
                                                gtk_handle.set_wayland_revealed(true);
                                            }
                                            let sample_ms =
                                                (now - last_fps_sample).as_secs_f32() * 1000.0;
                                            last_fps_sample = now;
                                            wayland_present_count =
                                                wayland_present_count.saturating_add(1);
                                            if from_vsync {
                                                wayland_vsync_count =
                                                    wayland_vsync_count.saturating_add(1);
                                            }
                                            if sample_ms > 0.25 {
                                                app.record_frame_sample(sample_ms);
                                            }
                                        }
                                        Err(
                                            wgpu::SurfaceError::Outdated
                                            | wgpu::SurfaceError::Lost,
                                        ) => {
                                            if let Some((w, h)) =
                                                gtk_handle.sync_wayland_geometry()
                                            {
                                                surface_config.width = w.max(1);
                                                surface_config.height = h.max(1);
                                            }
                                            surface.configure(&gpu.device, surface_config);
                                            *surface_dirty = true;
                                            acquire_retry_needed = true;
                                        }
                                        Err(
                                            wgpu::SurfaceError::Timeout
                                            | wgpu::SurfaceError::OutOfMemory,
                                        ) => {
                                            tracing::debug!(
                                                "Wayland swapchain acquire transient skip (timeout/oom)"
                                            );
                                            acquire_retry_needed = app.window_focused;
                                        }
                                        Err(err) => {
                                            tracing::warn!(
                                                "Wayland swapchain acquire error: {err}"
                                            );
                                            acquire_retry_needed = app.window_focused;
                                        }
                                    }
                                }
                            }

                            // Schedule the next wakeup for the Wayland subsurface driver.
                            let next_wake = if skip_occluded || app.current_view.is_none() {
                                LinuxWakeSchedule::VsyncOrFallback
                            } else if gpu_busy {
                                let active_glide = app
                                    .camera
                                    .has_active_client_anim(compositor.anim().world_time());
                                LinuxWakeSchedule::After(compute_backpressure_retry_delay(
                                    target_interval,
                                    effective_vsync,
                                    app.window_focused,
                                    active_glide,
                                ))
                            } else if acquire_retry_needed {
                                LinuxWakeSchedule::After(Duration::from_millis(2))
                            } else if let Some(interval) = target_interval {
                                let now_after = Instant::now();
                                let rem = next_present_at.map_or(interval, |due| {
                                    due.saturating_duration_since(now_after)
                                });
                                LinuxWakeSchedule::After(rem)
                            } else if !effective_vsync {
                                LinuxWakeSchedule::ImmediateIdle
                            } else {
                                // Pure VSync (`vsync = true, max_fps = 0`, focused): driven by
                                // `wl_surface.frame()` callbacks from the Wayland compositor.
                                if !gtk_handle.is_wayland_frame_callback_pending() {
                                    gtk_handle.commit_wayland_frame_heartbeat();
                                }
                                LinuxWakeSchedule::VsyncOrFallback
                            };
                            if tracing::enabled!(tracing::Level::DEBUG)
                                && last_wayland_perf_log.elapsed() >= Duration::from_secs(1)
                            {
                                let elapsed =
                                    last_wayland_perf_log.elapsed().as_secs_f64().max(0.001);
                                let total = wayland_present_count + wayland_skip_count;
                                let mean_ms = if app.frame_history_ms.is_empty() {
                                    0.0
                                } else {
                                    app.frame_history_ms.iter().sum::<f32>()
                                        / (app.frame_history_ms.len() as f32)
                                };
                                let hud_fps = if mean_ms > 0.05 { 1000.0 / mean_ms } else { 0.0 };
                                let n_pres = wayland_present_count.max(1) as f64;
                                tracing::debug!(
                                    "Wayland subsurface telemetry: rate={:.1}Hz (present={} skip={} vsync={} busy={}) hud_fps={:.1} mean={:.2}ms focused={} render={:.2}ms acq={:.2}ms sub={:.2}ms vkpres={:.2}ms poll={:.2}ms size={}x{} out={}x{} draws={}(spr={}) planes={}(t={}) sprites={}",
                                    (total as f64) / elapsed,
                                    wayland_present_count,
                                    wayland_skip_count,
                                    wayland_vsync_count,
                                    wayland_busy_count,
                                    hud_fps,
                                    mean_ms,
                                    app.window_focused,
                                    (sum_render_us as f64) / (n_pres * 1000.0),
                                    (sum_acquire_us as f64) / (n_pres * 1000.0),
                                    (sum_submit_us as f64) / (n_pres * 1000.0),
                                    (sum_vk_present_us as f64) / (n_pres * 1000.0),
                                    (sum_poll_us as f64) / (n_pres * 1000.0),
                                    surface_config.width,
                                    surface_config.height,
                                    compositor.telemetry.physical_size.0,
                                    compositor.telemetry.physical_size.1,
                                    compositor.telemetry.draw_calls,
                                    compositor.telemetry.sprite_draw_calls,
                                    compositor.telemetry.active_planes,
                                    compositor.telemetry.plane_target_count,
                                    compositor.telemetry.sprite_instances,
                                );
                                last_wayland_perf_log = Instant::now();
                                wayland_present_count = 0;
                                wayland_skip_count = 0;
                                wayland_vsync_count = 0;
                                wayland_busy_count = 0;
                                sum_render_us = 0;
                                sum_acquire_us = 0;
                                sum_submit_us = 0;
                                sum_vk_present_us = 0;
                                sum_poll_us = 0;
                            }
                            gtk_handle.set_wayland_wake(next_wake);
                        }

                        LinuxPresenter::CairoReadback {
                            bgra,
                            presented_size,
                            stage_changed_since_present,
                        } => {
                            if let Some(sr) = app.stage_rect {
                                let logical = app.camera.logical_view_size();
                                let cfg = compositor.viewport_config();
                                let [px, py, pw, ph] = compute_stage_present_rect(
                                    [
                                        sr.phys_x.max(0) as u32,
                                        sr.phys_y.max(0) as u32,
                                        sr.phys_w.max(1),
                                        sr.phys_h.max(1),
                                    ],
                                    [logical.x.get().max(1.0), logical.y.get().max(1.0)],
                                    &cfg,
                                );
                                let rect = StageViewportRect::from_physical_dpr_and_viewport(
                                    px as i32, py as i32, pw, ph, sr.dpr, sr.vw, sr.vh,
                                );
                                if last_stage != Some(rect) {
                                    last_stage = Some(rect);
                                    *stage_changed_since_present = true;
                                    gtk_handle.set_stage_rect(Some(rect));
                                }
                            }

                            // Phase-locked pacing aligned to Wayland/X11 VSync frame clock + user `max_fps`.
                            let memory_tier = gpu.info.memory_tier();
                            let is_low_vram = gpu.info.is_low_vram();
                            let effective_vsync = effective_swapchain_vsync(
                                app.config.render.vsync,
                                app.config.render.max_fps,
                            );
                            let target_interval = compute_target_frame_interval(
                                app.config.render.max_fps,
                                effective_vsync,
                                is_low_vram,
                                app.window_focused,
                            );
                            let skip_occluded = should_skip_occluded_linux_gtk_render(
                                saw_vsync,
                                from_vsync,
                                app.window_focused,
                            );
                            let edge = timing.map_or(now, |tick| tick.edge);
                            let should_draw = !skip_occluded
                                && app.current_view.is_some()
                                && compositor.has_idle_readback_slot()
                                && should_render_linux_gtk_frame(
                                    edge,
                                    from_vsync,
                                    effective_vsync,
                                    target_interval,
                                    last_render,
                                    &mut next_present_at,
                                );

                            if should_draw {
                                let sample = timing.map_or(now, |tick| tick.edge + tick.refresh);
                                let sample_s = sample
                                    .saturating_duration_since(app.start_instant)
                                    .as_secs_f64();
                                let sample_ms = sample_s * 1000.0;
                                let sample_ds = app.current_time_ds(sample_ms, sample_s);
                                let render_dt = edge
                                    .saturating_duration_since(last_render)
                                    .as_secs_f32()
                                    .min(0.1);
                                last_render = edge;
                                let logical = app.camera.logical_view_size();
                                let stage_bounds = app.stage_rect.map(|sr| {
                                    [
                                        sr.phys_x.max(0) as u32,
                                        sr.phys_y.max(0) as u32,
                                        sr.phys_w.max(1),
                                        sr.phys_h.max(1),
                                    ]
                                });
                                let cfg = compositor.viewport_config();
                                let (target_w, target_h) = compute_optimal_output_dims(
                                    stage_bounds,
                                    [logical.x.get(), logical.y.get()],
                                    &cfg,
                                    app.config.render.resolution_scale,
                                    app.config.render.preset,
                                    memory_tier,
                                );
                                compositor.resize_output(&gpu.device, target_w, target_h);

                                let mut live_extras = app
                                    .bench
                                    .as_ref()
                                    .and_then(|b| b.synthetic_extras.clone())
                                    .map(|mut ex| {
                                        ex.dt = render_dt;
                                        ex
                                    })
                                    .unwrap_or(SceneExtras {
                                        dt: render_dt,
                                        ..SceneExtras::default()
                                    });
                                if let Some(ghost) = app
                                    .stage_pointer
                                    .drag_ghost
                                    .as_ref()
                                    .filter(|g| g.is_active())
                                {
                                    let use_group =
                                        app.current_view.as_ref().map_or(true, |v| v.pipeline);
                                    live_extras.extra_overlay_ops = ghost.build_draw_ops(use_group);
                                }

                                let mut encoder = gpu.device.create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("dmrun_linux_gtk_frame"),
                                    },
                                );
                                compositor.notify_view_revision(app.view_rev);
                                compositor.render_scene_with_extras(
                                    &gpu.device,
                                    &gpu.queue,
                                    &mut encoder,
                                    app.current_view.as_ref(),
                                    &app.camera,
                                    &app.assets,
                                    &app.config.render,
                                    DpiScale::new(gtk_scale as f32),
                                    sample_ms,
                                    sample_ds,
                                    Some(&live_extras),
                                );

                                let present_size = compute_linux_gtk_present_size(
                                    last_stage.map(|s| [s.phys_w, s.phys_h]),
                                    [target_w, target_h],
                                    &app.config.render,
                                    cfg.zoom_mode,
                                );
                                let need_present = !compositor.telemetry.frame_cache_hit
                                    || *presented_size != Some((present_size[0], present_size[1]))
                                    || *stage_changed_since_present;

                                if need_present {
                                    compositor.present_gtk(
                                        gpu,
                                        &mut encoder,
                                        &app.config.render,
                                        present_size,
                                        *bgra,
                                    );
                                    let slot =
                                        compositor.encode_async_readback(&gpu.device, &mut encoder);
                                    gpu.queue.submit(Some(encoder.finish()));
                                    if let Some(slot_idx) = slot {
                                        compositor.begin_async_readback_map(slot_idx);
                                        *presented_size = Some((present_size[0], present_size[1]));
                                        *stage_changed_since_present = false;
                                    }
                                } else if from_vsync && !presented_async {
                                    let sample_ms =
                                        (now - last_fps_sample).as_secs_f32() * 1000.0;
                                    last_fps_sample = now;
                                    if sample_ms > 0.25 {
                                        app.record_frame_sample(sample_ms);
                                    }
                                }
                            }
                        }
                    }
                }
                LinuxTickControl {
                    keep_running: true,
                    wants_high_rate_poll: false,
                }
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_webview::linux_wayland::snap_wayland_cutout_logical;

    #[test]
    fn wayland_swapchain_capability_selection_prefers_mailbox_srgb_premultiplied() {
        assert_eq!(
            select_wayland_present_mode(&[
                wgpu::PresentMode::Fifo,
                wgpu::PresentMode::Immediate,
                wgpu::PresentMode::Mailbox,
            ]),
            wgpu::PresentMode::Mailbox
        );
        assert_eq!(
            select_wayland_present_mode(&[
                wgpu::PresentMode::Fifo,
                wgpu::PresentMode::Immediate,
            ]),
            wgpu::PresentMode::Immediate
        );
        assert_eq!(
            select_wayland_present_mode(&[wgpu::PresentMode::Fifo]),
            wgpu::PresentMode::Fifo
        );

        assert_eq!(
            select_wayland_surface_format(&[
                wgpu::TextureFormat::Bgra8Unorm,
                wgpu::TextureFormat::Bgra8UnormSrgb,
            ]),
            Some(wgpu::TextureFormat::Bgra8UnormSrgb)
        );
        assert_eq!(
            select_wayland_surface_format(&[wgpu::TextureFormat::Rgba8Unorm]),
            Some(wgpu::TextureFormat::Rgba8Unorm)
        );
        assert_eq!(select_wayland_surface_format(&[]), None);

        assert_eq!(
            select_wayland_alpha_mode(&[
                wgpu::CompositeAlphaMode::Opaque,
                wgpu::CompositeAlphaMode::PreMultiplied,
            ]),
            wgpu::CompositeAlphaMode::PreMultiplied
        );
        assert_eq!(
            clear_color_for_alpha_mode(wgpu::CompositeAlphaMode::PreMultiplied),
            wgpu::Color::TRANSPARENT
        );
        assert_eq!(
            select_wayland_alpha_mode(&[
                wgpu::CompositeAlphaMode::Opaque,
                wgpu::CompositeAlphaMode::Auto,
            ]),
            wgpu::CompositeAlphaMode::Auto
        );
        assert_eq!(
            clear_color_for_alpha_mode(wgpu::CompositeAlphaMode::Opaque),
            wgpu::Color::BLACK
        );
    }

    #[test]
    fn wayland_occlusion_detection_distinguishes_unfocused_visible_vs_inactive_workspace() {
        // Unfocused window on inactive workspace: compositor withholds wl_callback.done -> skip!
        assert!(should_skip_occluded_wayland_render(true, false, false, true));
        // Unfocused visible window (30 FPS timer): previous wl_callback.done arrived -> render!
        assert!(!should_skip_occluded_wayland_render(true, false, false, false));
        // Compositor just delivered wl_callback.done (returning to workspace) -> render!
        assert!(!should_skip_occluded_wayland_render(true, true, false, false));
        // Focused window always renders (e.g. max_fps > refresh rate).
        assert!(!should_skip_occluded_wayland_render(true, false, true, true));
        // Before first VSync observed, never skip.
        assert!(!should_skip_occluded_wayland_render(false, false, false, true));
    }

    #[test]
    fn wayland_stage_and_cutout_align_cleanly_with_fractional_scale_and_text_scaling() {
        // Niri 2560x1600 @ 1.25x fractional scale with GNOME text-scaling-factor = 1.2:
        // GTK logical allocation = 2032x1230, swapchain = 2540x1538, WebKit CSS = 1/1.2 of GTK.
        // `#stage` in WebKit CSS is (0, 30, 1395, 995) with dpr=2 -> GTK logical (0, 36, 1674, 1194).
        let raw_stage = StageViewportRect::from_physical_dpr_and_viewport(
            0,
            60,
            2790,
            1990,
            2.0,
            2032.0 / 1.2,
            1230.0 / 1.2,
        );
        let cfg = ViewportConfig::default(); // 1:1 square SS13 map with letterboxing enabled
        let (stage_phys, cutout) = resolve_wayland_stage_and_cutout(
            raw_stage,
            2.0,
            2032.0,
            1230.0,
            1.25,
            2540,
            1538,
            [480.0, 480.0],
            &cfg,
        )
        .unwrap();

        // Raw physical stage container: 0..2093, 45..1538 (exact 1.25x of (0, 36, 1674, 1194)).
        assert_eq!(stage_phys, [0, 45, 2093, 1493]);

        // Fitted 1:1 map present rect inside [0, 45, 2093, 1493] is 1493x1493 centered at x=300.
        let [fit_x, fit_y, fit_w, fit_h] =
            compute_stage_present_rect(stage_phys, [480.0, 480.0], &cfg);
        assert_eq!([fit_x, fit_y, fit_w, fit_h], [300, 45, 1493, 1493]);

        // Inward-snapped GTK logical cutout stays strictly inside the painted Vulkan square!
        let (lx, ly, lw, lh) = cutout
            .logical_rect_for_allocation(2.0, 2032.0, 1230.0)
            .unwrap();
        let (cx, cy, cw, ch) = snap_wayland_cutout_logical(lx, ly, lw, lh).unwrap();
        assert!(cx * 1.25 >= fit_x as f64);
        assert!(cy * 1.25 >= fit_y as f64);
        assert!((cx + cw) * 1.25 <= (fit_x + fit_w) as f64);
        assert!((cy + ch) * 1.25 <= (fit_y + fit_h) as f64);
    }
}
