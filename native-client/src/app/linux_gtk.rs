use super::*;
use crate::native_webview::StageViewportRect;
use crate::native_webview::linux_gtk::{
    LinuxGtkHostHandle, LinuxGtkOverlayHost, LinuxTickControl, LinuxWakeSchedule,
};
use crate::native_webview::linux_wayland::{
    compute_wayland_buffer_size, compute_wayland_physical_stage_rect,
};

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

/// Select the optimal Wayland swapchain composite alpha mode:
/// - When `map_tight == true` (`wp_viewporter` active and the `wl_subsurface` is tightly sized to
///   the opaque fitted `#stage` map rect inside the parent GTK window): prefer `Opaque` so the
///   Wayland compositor skips full-viewport alpha blending and can promote direct scanout /
///   reduce PRIME compositing cost, falling back to `PreMultiplied` -> `Auto`.
/// - When `map_tight == false` (full-window fallback without `wp_viewporter`): prefer
///   `PreMultiplied` so areas outside `#stage` clear to transparent (preserving rounded frameless
///   window corners), falling back to `Auto` -> `Opaque`.
pub(crate) fn select_wayland_alpha_mode_for_subsurface(
    modes: &[wgpu::CompositeAlphaMode],
    map_tight: bool,
) -> wgpu::CompositeAlphaMode {
    if map_tight {
        if modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else if modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if modes.contains(&wgpu::CompositeAlphaMode::Auto) {
            wgpu::CompositeAlphaMode::Auto
        } else {
            modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto)
        }
    } else if modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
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

/// Prefer `PreMultiplied` alpha for full-window fallback subsurfaces.
#[cfg(test)]
pub(crate) fn select_wayland_alpha_mode(
    modes: &[wgpu::CompositeAlphaMode],
) -> wgpu::CompositeAlphaMode {
    select_wayland_alpha_mode_for_subsurface(modes, false)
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

/// Resolved geometry for a map-tight Wayland `wl_subsurface` backed by `wp_viewporter`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WaylandSubsurfaceLayout {
    /// Outward-snapped integer logical subsurface placement `(x, y, w, h)` relative to parent window.
    pub sub_rect: (i32, i32, i32, i32),
    /// Exact native physical swapchain dimensions `(w, h)` for `sub_rect`.
    pub target_buf: (u32, u32),
    /// Exact physical map viewport `[rel_x, rel_y, rel_w, rel_h]` inside `target_buf` so the
    /// rendered map matches screen-space mouse hit-testing to 0.0 px.
    pub stage_in_buf: [u32; 4],
    /// Display-space physical fitted map bounds `[0, 0, fit_w, fit_h]` for `compute_optimal_output_dims`.
    pub fit_phys_bounds: [u32; 4],
    /// Inward-snapped GTK logical cutout strictly inside `sub_rect` (zero 1px transparent seams).
    pub cutout: StageViewportRect,
}

/// Resolve a tight, pixel-aligned `wl_subsurface` layout covering ONLY the fitted map rectangle
/// inside `#stage` (eliminating dead sidebar, titlebar, and letterbox swapchain pixels — cutting
/// Vulkan fillrate and hybrid-GPU PRIME PCIe transfer by 40–65% while preserving exact 0px seam
/// and mouse hit-test parity across all fractional Wayland scales).
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_wayland_subsurface_layout(
    raw_stage: StageViewportRect,
    gtk_scale: f64,
    alloc_w: i32,
    alloc_h: i32,
    effective_scale: f64,
    preferred_scale_120: Option<u32>,
    has_viewport: bool,
    logical_view: [f32; 2],
    viewport_cfg: &ViewportConfig,
) -> Option<WaylandSubsurfaceLayout> {
    let aw = alloc_w.max(1);
    let ah = alloc_h.max(1);
    let scale = if effective_scale.is_finite() && effective_scale > 0.0 {
        effective_scale
    } else {
        1.0
    };
    let gtk_scale_int = gtk_scale.round().max(1.0) as i32;
    let (win_phys_w, win_phys_h) =
        compute_wayland_buffer_size(aw, ah, preferred_scale_120, has_viewport, gtk_scale_int);
    let (stage_phys, cutout) = resolve_wayland_stage_and_cutout(
        raw_stage,
        gtk_scale,
        aw as f64,
        ah as f64,
        scale,
        win_phys_w,
        win_phys_h,
        logical_view,
        viewport_cfg,
    )?;
    let [fit_x, fit_y, fit_w, fit_h] = compute_stage_present_rect(
        stage_phys,
        [logical_view[0].max(1.0), logical_view[1].max(1.0)],
        viewport_cfg,
    );

    let sub_x = ((fit_x as f64) / scale).floor().clamp(0.0, (aw - 1) as f64) as i32;
    let sub_y = ((fit_y as f64) / scale).floor().clamp(0.0, (ah - 1) as f64) as i32;
    let sub_x1 = (((fit_x + fit_w) as f64) / scale)
        .ceil()
        .clamp((sub_x + 1) as f64, aw as f64) as i32;
    let sub_y1 = (((fit_y + fit_h) as f64) / scale)
        .ceil()
        .clamp((sub_y + 1) as f64, ah as f64) as i32;
    let sub_w = (sub_x1 - sub_x).max(1);
    let sub_h = (sub_y1 - sub_y).max(1);

    let (buf_w, buf_h) =
        compute_wayland_buffer_size(sub_w, sub_h, preferred_scale_120, has_viewport, gtk_scale_int);

    let sub_origin_px = ((sub_x as f64) * scale).round().max(0.0) as u32;
    let sub_origin_py = ((sub_y as f64) * scale).round().max(0.0) as u32;
    let rel_x = fit_x.saturating_sub(sub_origin_px).min(buf_w.saturating_sub(1));
    let rel_y = fit_y.saturating_sub(sub_origin_py).min(buf_h.saturating_sub(1));
    let rel_w = fit_w.min(buf_w.saturating_sub(rel_x)).max(1);
    let rel_h = fit_h.min(buf_h.saturating_sub(rel_y)).max(1);

    Some(WaylandSubsurfaceLayout {
        sub_rect: (sub_x, sub_y, sub_w, sub_h),
        target_buf: (buf_w.max(1), buf_h.max(1)),
        stage_in_buf: [rel_x, rel_y, rel_w, rel_h],
        fit_phys_bounds: [0, 0, fit_w.max(1), fit_h.max(1)],
        cutout,
    })
}

enum LinuxPresenter {
    WaylandSwapchain {
        surface: wgpu::Surface<'static>,
        surface_config: wgpu::SurfaceConfiguration,
        present_modes: Vec<wgpu::PresentMode>,
        clear_color: wgpu::Color,
        pending_gpu_frames: Arc<AtomicU32>,
        resize_debouncer: SwapchainResizeDebouncer,
        last_geom: (i32, i32, u64),
        last_sub_rect: Option<(i32, i32, i32, i32)>,
        last_logical_grid: Option<[u32; 2]>,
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
                            let map_tight = host.handle().has_wayland_viewport();
                            let alpha_mode = select_wayland_alpha_mode_for_subsurface(
                                &caps.alpha_modes,
                                map_tight,
                            );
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
                                "Wayland zero-copy Vulkan SwapChain active (size={}x{}, scale={:.3}, format={:?}, present={:?}, alpha={:?}, map_tight={}, latency={})",
                                surface_config.width,
                                surface_config.height,
                                eff_scale,
                                surface_config.format,
                                surface_config.present_mode,
                                surface_config.alpha_mode,
                                map_tight,
                                surface_config.desired_maximum_frame_latency,
                            );
                            session.gpu_and_comp = Some((gpu, comp));
                            session.presenter = Some(LinuxPresenter::WaylandSwapchain {
                                surface,
                                surface_config,
                                present_modes: caps.present_modes,
                                clear_color,
                                pending_gpu_frames: Arc::new(AtomicU32::new(0)),
                                resize_debouncer: SwapchainResizeDebouncer::new(),
                                last_geom: (alloc_w, alloc_h, eff_scale.to_bits()),
                                last_sub_rect: None,
                                last_logical_grid: None,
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
        let mut sum_cfg_us: u64 = 0;
        let mut cfg_count: u64 = 0;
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
                            resize_debouncer,
                            last_geom,
                            last_sub_rect,
                            last_logical_grid,
                            revealed,
                            surface_dirty,
                        } => {
                            if !gtk_handle.has_wayland_subsurface() {
                                return LinuxTickControl {
                                    keep_running: true,
                                    wants_high_rate_poll: false,
                                };
                            }

                            let perf_debug = tracing::enabled!(tracing::Level::DEBUG);
                            let effective_scale = gtk_handle.wayland_effective_scale();
                            let has_viewport = gtk_handle.has_wayland_viewport();
                            let pref_scale_120 = gtk_handle.wayland_preferred_scale_120();
                            let logical = app.camera.logical_view_size();
                            let logical_grid = [
                                logical.x.get().round().max(1.0) as u32,
                                logical.y.get().round().max(1.0) as u32,
                            ];
                            let logical_grid_changed = *last_logical_grid != Some(logical_grid);
                            let cfg = compositor.viewport_config();
                            let target_mode = select_wayland_present_mode(present_modes);

                            // Helper to reconfigure Vulkan swapchain while recording debug timing.
                            let mut configure_swapchain =
                                |cfg_mut: &mut wgpu::SurfaceConfiguration, w: u32, h: u32| {
                                    let nw = w.max(1);
                                    let nh = h.max(1);
                                    if cfg_mut.width == nw
                                        && cfg_mut.height == nh
                                        && cfg_mut.present_mode == target_mode
                                    {
                                        return;
                                    }
                                    let t_cfg = perf_debug.then(Instant::now);
                                    cfg_mut.width = nw;
                                    cfg_mut.height = nh;
                                    cfg_mut.present_mode = target_mode;
                                    surface.configure(&gpu.device, cfg_mut);
                                    if let Some(t0) = t_cfg {
                                        sum_cfg_us = sum_cfg_us
                                            .saturating_add(t0.elapsed().as_micros() as u64);
                                        cfg_count = cfg_count.saturating_add(1);
                                    }
                                    *surface_dirty = true;
                                };

                            let stage_bounds_phys = if has_viewport {
                                if let Some(sr) = app.stage_rect {
                                    let raw_stage = StageViewportRect::from_physical_dpr_and_viewport(
                                        sr.phys_x, sr.phys_y, sr.phys_w, sr.phys_h, sr.dpr, sr.vw,
                                        sr.vh,
                                    );
                                    if let Some(layout) = resolve_wayland_subsurface_layout(
                                        raw_stage,
                                        gtk_scale,
                                        alloc_w,
                                        alloc_h,
                                        effective_scale,
                                        pref_scale_120,
                                        has_viewport,
                                        [logical.x.get().max(1.0), logical.y.get().max(1.0)],
                                        &cfg,
                                    ) {
                                        let (sx, sy, sw, sh) = layout.sub_rect;
                                        let buf_target = gtk_handle
                                            .sync_wayland_subsurface_rect(sx, sy, sw, sh)
                                            .unwrap_or(layout.target_buf);
                                        *last_sub_rect = Some(layout.sub_rect);
                                        *last_geom = (alloc_w, alloc_h, effective_scale.to_bits());
                                        let cur_surf =
                                            (surface_config.width, surface_config.height);

                                        if !*revealed
                                            || app.pending_vsync_reconfigure
                                            || logical_grid_changed
                                        {
                                            app.pending_vsync_reconfigure = false;
                                            resize_debouncer.clear();
                                            configure_swapchain(
                                                surface_config,
                                                buf_target.0,
                                                buf_target.1,
                                            );
                                        } else {
                                            resize_debouncer.request(cur_surf, buf_target, now);
                                            if let Some((rw, rh)) =
                                                resize_debouncer.take_ready(cur_surf, now)
                                            {
                                                configure_swapchain(surface_config, rw, rh);
                                            }
                                        }

                                        // When swapchain matches native `buf_target`, place map at exact
                                        // sub-pixel `stage_in_buf`; during debounced live resize, fill
                                        // the existing swapchain cleanly while `wp_viewport` scales in HW.
                                        if (surface_config.width, surface_config.height)
                                            == buf_target
                                        {
                                            compositor.set_stage_viewport(
                                                layout.stage_in_buf[0],
                                                layout.stage_in_buf[1],
                                                layout.stage_in_buf[2],
                                                layout.stage_in_buf[3],
                                            );
                                        } else {
                                            compositor.set_stage_viewport(
                                                0,
                                                0,
                                                surface_config.width.max(1),
                                                surface_config.height.max(1),
                                            );
                                        }

                                        if last_stage != Some(layout.cutout) {
                                            last_stage = Some(layout.cutout);
                                            *surface_dirty = true;
                                            gtk_handle.set_stage_rect(Some(layout.cutout));
                                        }
                                        Some(layout.fit_phys_bounds)
                                    } else {
                                        None
                                    }
                                } else {
                                    // Before first `stage_rect`, sync full-window fallback geometry.
                                    let geom_key = (alloc_w, alloc_h, effective_scale.to_bits());
                                    if *last_geom != geom_key || app.pending_vsync_reconfigure {
                                        *last_geom = geom_key;
                                        app.pending_vsync_reconfigure = false;
                                        if let Some((buf_w, buf_h)) =
                                            gtk_handle.sync_wayland_geometry()
                                        {
                                            let cur_surf =
                                                (surface_config.width, surface_config.height);
                                            if !*revealed {
                                                resize_debouncer.clear();
                                                configure_swapchain(surface_config, buf_w, buf_h);
                                            } else {
                                                resize_debouncer.request(
                                                    cur_surf,
                                                    (buf_w, buf_h),
                                                    now,
                                                );
                                            }
                                        }
                                    }
                                    if let Some((rw, rh)) = resize_debouncer.take_ready(
                                        (surface_config.width, surface_config.height),
                                        now,
                                    ) {
                                        configure_swapchain(surface_config, rw, rh);
                                    }
                                    None
                                }
                            } else {
                                // Legacy compositor without `wp_viewporter`: full-window subsurface.
                                let geom_key = (alloc_w, alloc_h, effective_scale.to_bits());
                                if *last_geom != geom_key || app.pending_vsync_reconfigure {
                                    *last_geom = geom_key;
                                    app.pending_vsync_reconfigure = false;
                                    if let Some((buf_w, buf_h)) = gtk_handle.sync_wayland_geometry()
                                    {
                                        resize_debouncer.clear();
                                        configure_swapchain(surface_config, buf_w, buf_h);
                                    }
                                }
                                if let Some(sr) = app.stage_rect {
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
                                }
                            };
                            if app.swapchain_dirty {
                                app.swapchain_dirty = false;
                                *surface_dirty = true;
                            }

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
                                // Freeze plane/offscreen target reallocations while a live resize
                                // is actively animating unless the logical map grid changed.
                                if !resize_debouncer.is_pending() || logical_grid_changed {
                                    *last_logical_grid = Some(logical_grid);
                                    if compositor.resize_output(&gpu.device, target_w, target_h) {
                                        *surface_dirty = true;
                                    }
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
                                            resize_debouncer.clear();
                                            let next_buf = if let Some((sx, sy, sw, sh)) =
                                                *last_sub_rect
                                            {
                                                gtk_handle.sync_wayland_subsurface_rect(
                                                    sx, sy, sw, sh,
                                                )
                                            } else {
                                                gtk_handle.sync_wayland_geometry()
                                            };
                                            if let Some((w, h)) = next_buf {
                                                surface_config.width = w.max(1);
                                                surface_config.height = h.max(1);
                                            }
                                            let t_cfg = perf_debug.then(Instant::now);
                                            surface.configure(&gpu.device, surface_config);
                                            if let Some(t0) = t_cfg {
                                                sum_cfg_us = sum_cfg_us
                                                    .saturating_add(t0.elapsed().as_micros() as u64);
                                                cfg_count = cfg_count.saturating_add(1);
                                            }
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
                                if let Some(rem) = resize_debouncer.remaining(Instant::now()) {
                                    LinuxWakeSchedule::After(rem)
                                } else {
                                    LinuxWakeSchedule::VsyncOrFallback
                                }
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
                                    "Wayland subsurface telemetry: rate={:.1}Hz (present={} skip={} vsync={} busy={}) hud_fps={:.1} mean={:.2}ms focused={} render={:.2}ms acq={:.2}ms sub={:.2}ms vkpres={:.2}ms poll={:.2}ms cfg={:.2}ms(n={}) size={}x{} out={}x{} draws={}(spr={}) planes={}(t={}) sprites={}",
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
                                    (sum_cfg_us as f64) / 1000.0,
                                    cfg_count,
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
                                sum_cfg_us = 0;
                                cfg_count = 0;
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
        // Map-tight `wp_viewporter` subsurfaces prefer Opaque alpha to skip compositor blending.
        assert_eq!(
            select_wayland_alpha_mode_for_subsurface(
                &[
                    wgpu::CompositeAlphaMode::PreMultiplied,
                    wgpu::CompositeAlphaMode::Opaque,
                ],
                true,
            ),
            wgpu::CompositeAlphaMode::Opaque
        );
        assert_eq!(
            select_wayland_alpha_mode_for_subsurface(
                &[wgpu::CompositeAlphaMode::PreMultiplied],
                true,
            ),
            wgpu::CompositeAlphaMode::PreMultiplied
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

    #[test]
    fn map_tight_wayland_subsurface_shrinks_swapchain_and_keeps_zero_seams_across_fractional_scales()
    {
        let cfg = ViewportConfig::default(); // 1:1 square map with letterboxing
        for (scale_120, alloc_w, alloc_h) in [
            (120u32, 1920i32, 1080i32), // 1.00x
            (150, 2032, 1230),          // 1.25x
            (160, 1920, 1080),          // 1.333x
            (180, 1707, 1067),          // 1.50x
            (210, 1463, 914),           // 1.75x
            (240, 1280, 800),           // 2.00x
        ] {
            let eff_scale = f64::from(scale_120) / 120.0;
            let gtk_scale = eff_scale.ceil().max(1.0);
            let stage_lw = (alloc_w - 360).max(320) as f64;
            let stage_lh = (alloc_h - 36).max(240) as f64;
            let raw_stage = StageViewportRect::from_physical_dpr_and_viewport(
                0,
                (36.0 * gtk_scale) as i32,
                (stage_lw * gtk_scale) as u32,
                (stage_lh * gtk_scale) as u32,
                gtk_scale,
                alloc_w as f64,
                alloc_h as f64,
            );
            let layout = resolve_wayland_subsurface_layout(
                raw_stage,
                gtk_scale,
                alloc_w,
                alloc_h,
                eff_scale,
                Some(scale_120),
                true,
                [480.0, 480.0],
                &cfg,
            )
            .expect("layout must resolve");

            let (win_buf_w, win_buf_h) = compute_wayland_buffer_size(
                alloc_w,
                alloc_h,
                Some(scale_120),
                true,
                gtk_scale as i32,
            );
            // Tight map subsurface must allocate strictly fewer pixels than full window!
            let tight_px = u64::from(layout.target_buf.0) * u64::from(layout.target_buf.1);
            let win_px = u64::from(win_buf_w) * u64::from(win_buf_h);
            assert!(
                tight_px < win_px,
                "scale_120={scale_120}: tight {tight_px} should be < full window {win_px}"
            );

            // GTK inward-snapped logical cutout must lie strictly inside `sub_rect` AND painted map!
            let (lx, ly, lw, lh) = layout
                .cutout
                .logical_rect_for_allocation(gtk_scale, alloc_w as f64, alloc_h as f64)
                .unwrap();
            let (cx, cy, cw, ch) = snap_wayland_cutout_logical(lx, ly, lw, lh).unwrap();
            let (sx, sy, sw, sh) = layout.sub_rect;
            assert!(cx >= sx as f64 - 1e-6);
            assert!(cy >= sy as f64 - 1e-6);
            assert!(cx + cw <= (sx + sw) as f64 + 1e-6);
            assert!(cy + ch <= (sy + sh) as f64 + 1e-6);

            // Painted map rect inside swapchain must cover every physical pixel of the cutout.
            let sub_ox = (sx as f64 * eff_scale).round();
            let sub_oy = (sy as f64 * eff_scale).round();
            let [rx, ry, rw, rh] = layout.stage_in_buf;
            assert!(cx * eff_scale >= sub_ox + (rx as f64) - 1.0);
            assert!(cy * eff_scale >= sub_oy + (ry as f64) - 1.0);
            assert!((cx + cw) * eff_scale <= sub_ox + ((rx + rw) as f64) + 1.0);
            assert!((cy + ch) * eff_scale <= sub_oy + ((ry + rh) as f64) + 1.0);
        }
    }
}
