use super::linux_wayland_render::{
    WaylandCompositorCmd, WaylandRenderHandle, WaylandRenderMail, desired_wayland_frame_latency,
};
use super::*;
use crate::native_webview::StageViewportRect;
use crate::native_webview::linux_gtk::{
    LinuxFrameTiming, LinuxGtkHostHandle, LinuxGtkOverlayHost, LinuxTickControl, fallback_due,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    static LINUX_GTK_WAKE_CALLBACK: RefCell<Option<Box<dyn FnMut()>>> = RefCell::new(None);
}

struct LinuxGtkWakeGuard;

impl Drop for LinuxGtkWakeGuard {
    fn drop(&mut self) {
        LINUX_GTK_WAKE_CALLBACK.with(|slot| {
            *slot.borrow_mut() = None;
        });
    }
}
use crate::native_webview::linux_wayland::{
    WaylandWakeFd, compute_wayland_buffer_size, compute_wayland_physical_stage_rect,
};
use crate::render::RenderSettings;
use crate::scene::{AnimationState, FlattenAnimCtx, extract_submap_batches_from_view};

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

/// Resolve the GLib fallback poll interval for the Linux GTK main loop:
/// - Launcher (`!is_game_window`): `250 ms` (woken immediately by `gtk_wake_cb` on bridge/bg events)
/// - Threaded Wayland Game Window: `33 ms` (woken in <0.2 ms by `gtk_wake_cb` on input/view events)
/// - CairoReadback Game Window: `16 ms` (fallback when GDK frame clock stalls)
#[inline]
pub(crate) const fn linux_gtk_poll_interval(
    is_game_window: bool,
    is_wayland_threaded: bool,
) -> Duration {
    if !is_game_window {
        Duration::from_millis(250)
    } else if is_wayland_threaded {
        Duration::from_millis(33)
    } else {
        Duration::from_millis(16)
    }
}

enum LinuxPresenter {
    WaylandThreaded {
        handle: WaylandRenderHandle,
        local_anim: AnimationState,
        last_sent_view_rev: u64,
        last_sent_view_some: bool,
        last_sent_smooth_camera: bool,
        last_sent_render: RenderSettings,
        last_sent_focused: bool,
        last_sent_alloc: (i32, i32, u64),
        last_sent_stage: Option<StageRectInfo>,
        last_sent_drag_active: bool,
        last_sent_bench_some: bool,
        last_sent_map_format: Option<i32>,
        last_sent_telemetry_enabled: bool,
        last_telemetry: RenderTelemetry,
        revealed: bool,
    },
    CairoReadback {
        gpu_and_comp: (GpuContext, WgpuCompositor),
        bgra: bool,
        presented_size: Option<(u32, u32)>,
        current_output_size: (u32, u32),
        last_logical_grid: Option<[u32; 2]>,
        resize_debouncer: SwapchainResizeDebouncer,
        present_resize_debouncer: SwapchainResizeDebouncer,
        stage_changed_since_present: bool,
    },
}

/// Owns the active Linux GPU presenter and enforces strict teardown order:
/// 1. Drop `LinuxPresenter` (joining the Wayland render thread so it drops `wgpu::Surface<'static>`,
///    `WgpuCompositor`, and `GpuContext` FIRST!).
/// 2. Tear down the Wayland `wl_subsurface` + `child_surface` + `GSource` (idempotent).
struct LinuxGpuSession {
    presenter: Option<LinuxPresenter>,
    gtk_handle: LinuxGtkHostHandle,
}

impl LinuxGpuSession {
    fn teardown(&mut self) {
        if let Some(mut presenter) = self.presenter.take() {
            if let LinuxPresenter::WaylandThreaded { handle, .. } = &mut presenter {
                handle.shutdown();
            }
            drop(presenter);
        }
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
        let mut last_synced_dark = app
            .launch_opts
            .theme
            .unwrap_or(app.config.theme_mode)
            .is_dark(app.last_os_theme != Some(winit::window::Theme::Light));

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
                standalone_game_windows: app.config.standalone_game_windows,
                dark_theme: last_synced_dark,
                ad_frame_active: app.current_ad_frame_active(),
                ..Default::default()
            },
        )?;
        app.window_focused = host.handle().is_focused();

        let mut session = LinuxGpuSession {
            presenter: None,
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
                            let (alloc_w, alloc_h, gtk_scale_int) =
                                host.handle().window_logical_size_and_scale();
                            let eff_scale = host.handle().wayland_effective_scale();
                            let (buf_w, buf_h) = host
                                .handle()
                                .sync_wayland_geometry()
                                .unwrap_or((init_w.max(1), init_h.max(1)));
                            let init_eff_max_fps = effective_max_fps(
                                app.config.render.max_fps,
                                gpu.info.is_software(),
                            );
                            let init_effective_vsync = effective_swapchain_vsync(
                                app.config.render.vsync,
                                init_eff_max_fps,
                            );
                            let init_latency = desired_wayland_frame_latency(
                                gpu.info.is_software(),
                                init_effective_vsync,
                            );
                            let surface_config = wgpu::SurfaceConfiguration {
                                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                                format,
                                width: buf_w.max(1),
                                height: buf_h.max(1),
                                present_mode,
                                alpha_mode,
                                view_formats: vec![],
                                desired_maximum_frame_latency: init_latency,
                            };
                            surface.configure(&gpu.device, &surface_config);
                            let mut comp = WgpuCompositor::new_for_gpu(&gpu, 480, 480);
                            comp.set_viewport_config(app.effective_viewport_config());
                            comp.set_map_format(app.map_format);

                            let init_mail = WaylandRenderMail {
                                render_settings: app.config.render.clone(),
                                window_focused: app.window_focused,
                                alloc_w,
                                alloc_h,
                                gtk_scale: gtk_scale_int as f64,
                                stage_rect: app.stage_rect,
                                drag_ghost_ops: None,
                                drag_ghost_ops_dirty: true,
                                bench_extras: app
                                    .bench
                                    .as_ref()
                                    .and_then(|b| b.synthetic_extras.clone()),
                                bench_extras_dirty: true,
                                server_wt_anchor: app.server_wt_anchor,
                                replay_time_ds: None,
                                telemetry_stream_enabled: app.telemetry_stream_enabled
                                    || app.workspace.show_perf_hud,
                                pending_vsync_reconfigure: false,
                                swapchain_dirty: true,
                                cmds: Vec::new(),
                            };

                            match WaylandWakeFd::new().map(Arc::new).and_then(|wake| {
                                let clock = host
                                    .handle()
                                    .take_wayland_render_clock(Arc::clone(&wake))
                                    .ok_or_else(|| {
                                        "Failed to detach Wayland render clock".to_string()
                                    })?;
                                let surface_w = surface_config.width;
                                let surface_h = surface_config.height;
                                let surface_fmt = surface_config.format;
                                let surface_pm = surface_config.present_mode;
                                let surface_alpha = surface_config.alpha_mode;
                                let surface_lat = surface_config.desired_maximum_frame_latency;
                                let handle = WaylandRenderHandle::spawn(
                                    gpu,
                                    surface,
                                    surface_config,
                                    caps.present_modes,
                                    clear_color,
                                    comp,
                                    clock,
                                    app.assets.clone(),
                                    wake,
                                    app.start_instant,
                                    init_mail,
                                )?;
                                Ok((
                                    handle,
                                    surface_w,
                                    surface_h,
                                    surface_fmt,
                                    surface_pm,
                                    surface_alpha,
                                    surface_lat,
                                ))
                            }) {
                                Ok((
                                    handle,
                                    surface_w,
                                    surface_h,
                                    surface_fmt,
                                    surface_pm,
                                    surface_alpha,
                                    surface_lat,
                                )) => {
                                    app.cached_webview_backend =
                                        "linux-wayland-subsurface-webkit".to_string();
                                    tracing::info!(
                                        "Wayland zero-copy Vulkan SwapChain active (threaded, size={}x{}, scale={:.3}, format={:?}, present={:?}, alpha={:?}, map_tight={}, latency={})",
                                        surface_w,
                                        surface_h,
                                        eff_scale,
                                        surface_fmt,
                                        surface_pm,
                                        surface_alpha,
                                        map_tight,
                                        surface_lat,
                                    );
                                    session.presenter = Some(LinuxPresenter::WaylandThreaded {
                                        handle,
                                        local_anim: AnimationState::default(),
                                        last_sent_view_rev: u64::MAX,
                                        last_sent_view_some: false,
                                        last_sent_smooth_camera: app.camera.smooth_camera,
                                        last_sent_render: app.config.render.clone(),
                                        last_sent_focused: app.window_focused,
                                        last_sent_alloc: (alloc_w, alloc_h, eff_scale.to_bits()),
                                        last_sent_stage: app.stage_rect,
                                        last_sent_drag_active: false,
                                        last_sent_bench_some: app
                                            .bench
                                            .as_ref()
                                            .and_then(|b| b.synthetic_extras.as_ref())
                                            .is_some(),
                                        last_sent_map_format: app.map_format,
                                        last_sent_telemetry_enabled: app.telemetry_stream_enabled
                                            || app.workspace.show_perf_hud,
                                        last_telemetry: RenderTelemetry::default(),
                                        revealed: false,
                                    });
                                }
                                Err(err) => {
                                    tracing::warn!(
                                        "Wayland render thread startup failed ({err}); falling back to async Cairo readback"
                                    );
                                    host.handle().disable_wayland_subsurface();
                                }
                            }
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
            if session.presenter.is_none() {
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
                session.presenter = Some(LinuxPresenter::CairoReadback {
                    gpu_and_comp: (gpu, comp),
                    bgra,
                    presented_size: None,
                    current_output_size: (480, 480),
                    last_logical_grid: None,
                    resize_debouncer: SwapchainResizeDebouncer::new(),
                    present_resize_debouncer: SwapchainResizeDebouncer::new(),
                    stage_changed_since_present: true,
                });
            }
        }

        let gpu_info = app.cached_gpu_info.clone();
        let is_wayland_threaded = matches!(
            session.presenter.as_ref(),
            Some(LinuxPresenter::WaylandThreaded { .. })
        );
        tracing::info!(
            "Linux GTK Frameless Overlay + WebKitGTK 4.1 active (mode={}, presenter={}, gpu={} [{} / {}])",
            if is_game_window {
                "game-window"
            } else {
                "launcher"
            },
            match session.presenter.as_ref() {
                Some(LinuxPresenter::WaylandThreaded { .. }) => "wayland-vulkan-subsurface-threaded",
                Some(LinuxPresenter::CairoReadback { .. }) => "cairo-bgra-readback",
                None => "webview-only",
            },
            gpu_info.adapter_name,
            gpu_info.backend,
            gpu_info.device_type
        );

        let mut last_stage: Option<StageViewportRect> = None;
        let mut last_sent_replay_time_ds: Option<f64> = None;
        let mut saw_vsync = false;
        let mut last_vsync: Option<Instant> = None;
        let mut last_sample: Option<Instant> = None;
        let mut last_render = Instant::now() - Duration::from_millis(20);
        let mut cairo_frame_tracker = FrameTimeTracker::new();
        let mut last_cairo_submit: Option<Instant> = None;
        let mut next_present_at: Option<Instant> = None;
        let mut feedback_samples: Vec<f32> = Vec::with_capacity(64);
        let poll_interval = linux_gtk_poll_interval(is_game_window, is_wayland_threaded);

        // Coalesced cross-thread GLib main-loop wakeup so incoming `UiBridge` events
        // (`MapKey`/`MapPointer`), `SessionEvent::View` frames, and launcher background probes
        // drain in <0.2 ms without high-frequency idle polling.
        let wake_pending = Arc::new(AtomicBool::new(false));
        let wake_pending_cb = Arc::clone(&wake_pending);
        let gtk_wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if !wake_pending_cb.swap(true, Ordering::AcqRel) {
                let flag = Arc::clone(&wake_pending_cb);
                gtk::glib::MainContext::default().invoke_with_priority(
                    gtk::glib::Priority::HIGH_IDLE,
                    move || {
                        flag.store(false, Ordering::Release);
                        LINUX_GTK_WAKE_CALLBACK.with(|slot| {
                            if let Ok(mut guard) = slot.try_borrow_mut() {
                                if let Some(cb) = guard.as_mut() {
                                    cb();
                                }
                            }
                        });
                    },
                );
            }
        });
        app.set_wake_callbacks(
            Some(Arc::clone(&gtk_wake_cb)),
            Some(Arc::clone(&gtk_wake_cb)),
        );
        app.set_launcher_bg_wake_callback(Some(gtk_wake_cb));

        let stopped = Rc::new(Cell::new(false));
        let tick_runner: Rc<
            RefCell<
                Box<dyn FnMut(&LinuxGtkHostHandle, Option<LinuxFrameTiming>) -> LinuxTickControl>,
            >,
        > = Rc::new(RefCell::new(Box::new(
            move |gtk_handle: &LinuxGtkHostHandle, timing: Option<LinuxFrameTiming>| {
                let from_vsync = timing.is_some();
                let now = Instant::now();
                if from_vsync {
                    saw_vsync = true;
                    last_vsync = Some(now);
                }
                let cairo_vsync_ok = !saw_vsync || from_vsync || fallback_due(last_vsync, now);
                let dt = (now - app.last_frame).as_secs_f32().clamp(0.0005, 0.1);
                app.last_frame = now;
                let now_s = (now - app.start_instant).as_secs_f64();
                let now_ms = now_s * 1000.0;
                let time_ds = app.current_time_ds(now_ms, now_s);

                // Pump async readback (Cairo fallback path only; Wayland Vulkan runs on its own thread),
                // gated to VSync/fallback ticks so `gtk_wake_cb` input bursts never spin readbacks.
                let mut presented_async = false;
                if cairo_vsync_ok {
                    if let Some(LinuxPresenter::CairoReadback {
                        gpu_and_comp: (gpu, compositor),
                        bgra,
                        ..
                    }) = session.presenter.as_mut()
                    {
                        let is_bgra = *bgra;
                        presented_async = compositor.poll_async_readback_with(
                            &gpu.device,
                            |w, h, padded_bpr, rgba| {
                                gtk_handle.present_mapped(w, h, padded_bpr, rgba, is_bgra);
                            },
                        );
                    }
                }
                if presented_async {
                    let is_sw = app.cached_gpu_info.is_software();
                    let eff_max = effective_max_fps(app.config.render.max_fps, is_sw);
                    let eff_vsync = effective_swapchain_vsync(app.config.render.vsync, eff_max);
                    let tgt_iv = compute_target_frame_interval(
                        eff_max,
                        eff_vsync,
                        app.cached_gpu_info.is_low_vram(),
                        app.window_focused,
                    );
                    let work_ms = last_cairo_submit
                        .map_or(dt * 1000.0, |t0| now.saturating_duration_since(t0).as_secs_f32() * 1000.0);
                    cairo_frame_tracker.sync_pacing_state(now, eff_vsync, tgt_iv, app.window_focused);
                    if let Some(sample_ms) = cairo_frame_tracker.on_frame_presented(
                        now,
                        work_ms,
                        from_vsync,
                        eff_vsync,
                        tgt_iv,
                    ) {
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
                            let was_focused = app.window_focused;
                            app.window_maximized = maximized;
                            app.window_fullscreen = fullscreen;
                            app.window_focused = focused;
                            app.audio.set_window_focused(focused, &app.config.audio);
                            if was_focused && !focused {
                                let mut acts = Vec::new();
                                app.release_input_on_focus_loss(&mut acts);
                                for act in acts {
                                    if let WorkspaceAction::SendPacket(pkt) = act {
                                        if let Some(ws) = app.ws.as_ref() {
                                            ws.send(pkt);
                                        }
                                    }
                                }
                            }
                            app.push_window_state();
                        }
                        NativeWebViewEvent::PopoutCloseRequested { slot_id } => {
                            if let Some(bridge) = app.ui_bridge.as_ref() {
                                bridge.send_popout_close_requested(&slot_id);
                            }
                        }
                        NativeWebViewEvent::ProcessFailed { kind, recreated } => {
                            tracing::error!(
                                "Linux WebKitGTK process failed (kind={kind}, recreated={recreated}); releasing held keys"
                            );
                            let mut acts = Vec::new();
                            app.workspace.release_all_keys(&mut acts);
                            app.stage_pointer.cancel_active_button(&mut acts);
                            for act in acts {
                                if let WorkspaceAction::SendPacket(pkt) = act {
                                    if let Some(ws) = app.ws.as_ref() {
                                        ws.send(pkt);
                                    }
                                }
                            }
                            app.shell_rehydrate_needed = true;
                        }
                        NativeWebViewEvent::Error(err) => {
                            if err.contains("WebKitWebProcess terminated") {
                                let mut acts = Vec::new();
                                app.workspace.release_all_keys(&mut acts);
                                app.stage_pointer.cancel_active_button(&mut acts);
                                for act in acts {
                                    if let WorkspaceAction::SendPacket(pkt) = act {
                                        if let Some(ws) = app.ws.as_ref() {
                                            ws.send(pkt);
                                        }
                                    }
                                }
                                app.shell_rehydrate_needed = true;
                            }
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
                    let ws_vp_key = (mw, mh, width, height);
                    if app.last_ws_viewport != Some(ws_vp_key) {
                        app.last_ws_viewport = Some(ws_vp_key);
                        ws.update_viewport(ViewportMetrics {
                            map_width: mw,
                            map_height: mh,
                            window_width: width,
                            window_height: height,
                        });
                    }
                }
                app.drain_network_events(now_ms);
                app.poll_web_launcher_bg();
                match session.presenter.as_mut() {
                    Some(LinuxPresenter::WaylandThreaded { local_anim, .. }) => {
                        let vcfg = app.effective_viewport_config();
                        app.drain_ui_bridge_events_with_anim(vcfg, local_anim, now_ms, now_s, time_ds);
                    }
                    Some(LinuxPresenter::CairoReadback {
                        gpu_and_comp: (_, compositor),
                        ..
                    }) => {
                        app.drain_ui_bridge_events(Some(compositor), now_ms, now_s, time_ds);
                    }
                    None => {
                        app.drain_ui_bridge_events(None, now_ms, now_s, time_ds);
                    }
                }
                let effective_dark = app
                    .launch_opts
                    .theme
                    .unwrap_or(app.config.theme_mode)
                    .is_dark(app.last_os_theme != Some(winit::window::Theme::Light));
                if effective_dark != last_synced_dark {
                    last_synced_dark = effective_dark;
                    gtk_handle.set_theme_dark(effective_dark);
                }
                app.pending_ime_action = None;
                app.poll_audio();

                if let Some(LinuxPresenter::CairoReadback {
                    gpu_and_comp: (_, compositor),
                    ..
                }) = session.presenter.as_mut()
                {
                    app.flush_pending_animations(compositor, dt as f64, now_s);
                    app.flush_compositor_updates(compositor, now_s, time_ds);
                }

                if app.pending_window_drag {
                    app.pending_window_drag = false;
                    gtk_handle.begin_drag();
                }
                if let Some(edge) = app.pending_window_resize.take() {
                    gtk_handle.begin_resize(edge);
                }
                while let Some(cmd) = app.pending_popout_commands.pop_front() {
                    gtk_handle.execute_popout_command(cmd);
                }
                if let Some(ad_flag) = app.take_pending_ad_frame_active() {
                    gtk_handle.set_ad_frame_active(ad_flag);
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
                    // CRITICAL ORDER: join Wayland render thread (dropping wgpu::Surface + GPU)
                    // -> tear down Wayland subsurface BEFORE gtk::main_quit() destroys the window!
                    session.teardown();
                    return LinuxTickControl {
                        keep_running: false,
                        wants_high_rate_poll: false,
                    };
                }

                match session.presenter.as_mut() {
                    Some(LinuxPresenter::WaylandThreaded {
                        handle,
                        local_anim,
                        last_sent_view_rev,
                        last_sent_view_some,
                        last_sent_smooth_camera,
                        last_sent_render,
                        last_sent_focused,
                        last_sent_alloc,
                        last_sent_stage,
                        last_sent_drag_active,
                        last_sent_bench_some,
                        last_sent_map_format,
                        last_sent_telemetry_enabled,
                        last_telemetry,
                        revealed,
                    }) => {
                        // 1. Drain frame samples, reveal flag, and (only when dirty + HUD/Settings
                        //    open) RenderTelemetry from the dedicated Wayland render thread.
                        let want_tel =
                            app.telemetry_stream_enabled || app.workspace.show_perf_hud;
                        feedback_samples.clear();
                        let (fb_revealed, fb_tel, fb_cutout) =
                            handle.drain_feedback(&mut feedback_samples, want_tel);
                        for sample_ms in feedback_samples.drain(..) {
                            app.record_frame_sample(sample_ms);
                        }
                        if let Some(tel) = fb_tel {
                            *last_telemetry = tel;
                        }
                        if fb_revealed && !*revealed {
                            *revealed = true;
                            gtk_handle.set_wayland_revealed(true);
                        }

                        // 2. Keep parent `wl_subsurface.set_position(sx, sy)` and GTK cutout synced.
                        let effective_scale = gtk_handle.wayland_effective_scale();
                        let has_viewport = gtk_handle.has_wayland_viewport();
                        let pref_scale_120 = gtk_handle.wayland_preferred_scale_120();
                        if !has_viewport && fb_cutout.is_some() && last_stage != fb_cutout {
                            last_stage = fb_cutout;
                            gtk_handle.set_stage_rect(fb_cutout);
                        }
                        let logical = app.camera.logical_view_size();
                        let vcfg = app.effective_viewport_config();
                        if has_viewport {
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
                                    &vcfg,
                                ) {
                                    gtk_handle.sync_wayland_subsurface_position(
                                        layout.sub_rect.0,
                                        layout.sub_rect.1,
                                    );
                                    if last_stage != Some(layout.cutout) {
                                        last_stage = Some(layout.cutout);
                                        gtk_handle.set_stage_rect(Some(layout.cutout));
                                    }
                                }
                            }
                        }

                        // 3. Collect ordered compositor commands + mirror CPU `local_anim` for hit-test.
                        let mut cmds: Vec<WaylandCompositorCmd> = Vec::new();
                        if std::mem::take(&mut app.pending_round_reset) {
                            *local_anim = AnimationState::default();
                            cmds.push(WaylandCompositorCmd::ResetRound);
                        }
                        let replay_time_ds = if !app.replay.status.is_null() {
                            app.pending_clock_sync = None;
                            let r_ds = app.current_time_ds(now_ms, now_s);
                            local_anim.sync_clock(r_ds, app.server_tl);
                            if last_sent_replay_time_ds != Some(r_ds) {
                                last_sent_replay_time_ds = Some(r_ds);
                                cmds.push(WaylandCompositorCmd::SyncReplayClock {
                                    time_ds: r_ds,
                                    tl: app.server_tl,
                                });
                            }
                            Some(r_ds)
                        } else {
                            last_sent_replay_time_ds = None;
                            None
                        };
                        if let Some((wt, tl, anchored_ms)) = app.pending_clock_sync.take() {
                            local_anim.sync_clock_at(wt, tl, anchored_ms);
                            cmds.push(WaylandCompositorCmd::SyncClock {
                                wt,
                                tl,
                                anchored_ms,
                            });
                        }
                        for flick in app.pending_flicks.drain(..) {
                            local_anim.apply_flick_with_assets(
                                &flick,
                                app.current_view.as_deref(),
                                &app.assets,
                                now_s,
                            );
                            cmds.push(WaylandCompositorCmd::ApplyFlick { flick, now_s });
                        }
                        for anim_pkt in app.pending_animates.drain(..) {
                            local_anim.apply_animate_packet(&anim_pkt);
                            cmds.push(WaylandCompositorCmd::ApplyAnimate(anim_pkt));
                        }
                        if replay_time_ds.is_none() && !local_anim.is_wall_clock_anchored() {
                            local_anim.advance(dt as f64);
                        }
                        while let Ok((name, bytes)) = app.pending_font_rx.try_recv() {
                            cmds.push(WaylandCompositorCmd::RegisterFont {
                                name,
                                aliases: Vec::new(),
                                bytes,
                            });
                        }
                        for font in app.assets.take_loaded_fonts() {
                            cmds.push(WaylandCompositorCmd::RegisterFont {
                                name: font.name,
                                aliases: font.aliases,
                                bytes: font.bytes,
                            });
                        }
                        if let Some(css) = app.pending_skin_maptext_style.take() {
                            cmds.push(WaylandCompositorCmd::SetSkinMaptextStyle(css));
                        }
                        if let Some(cfg_upd) = app.pending_viewport_config.take() {
                            cmds.push(WaylandCompositorCmd::SetViewportConfig(cfg_upd));
                        }
                        if *last_sent_map_format != app.map_format {
                            *last_sent_map_format = app.map_format;
                            cmds.push(WaylandCompositorCmd::SetMapFormat(app.map_format));
                        }
                        if app.pending_compositor_invalidate_assets {
                            app.pending_compositor_invalidate_assets = false;
                            app.pending_invalidate_paths.clear();
                            cmds.push(WaylandCompositorCmd::InvalidateAssets);
                        } else if !app.pending_invalidate_paths.is_empty() {
                            let paths = std::mem::take(&mut app.pending_invalidate_paths);
                            app.assets.invalidate_paths(&paths);
                            cmds.push(WaylandCompositorCmd::InvalidateAssetPaths(paths));
                        }
                        if app.submaps_dirty {
                            app.submaps_dirty = false;
                            if let Some(bridge) = app.ui_bridge.as_ref() {
                                if let Some(view) = app.current_view.as_ref() {
                                    let ctx = FlattenAnimCtx {
                                        world_time: time_ds,
                                        now_sec: now_s,
                                        anim: local_anim,
                                    };
                                    let batches = extract_submap_batches_from_view(view, Some(ctx));
                                    if !batches.is_empty() || app.had_submaps {
                                        app.had_submaps = !batches.is_empty();
                                        bridge.send_submap_ops(&batches);
                                    }
                                } else if app.had_submaps {
                                    app.had_submaps = false;
                                    let empty: HashMap<String, crate::scene::SubmapBatch> =
                                        HashMap::new();
                                    bridge.send_submap_ops(&empty);
                                }
                            }
                        }

                        // Publish new 20 Hz view/camera snapshot ONLY when view_rev or presence changed.
                        let view_some = app.current_view.is_some();
                        if *last_sent_view_rev != app.view_rev
                            || *last_sent_view_some != view_some
                        {
                            *last_sent_view_rev = app.view_rev;
                            *last_sent_view_some = view_some;
                            *last_sent_smooth_camera = app.camera.smooth_camera;
                            cmds.push(WaylandCompositorCmd::SetView {
                                view_rev: app.view_rev,
                                view: app.current_view.as_ref().map(Arc::clone),
                                camera: app.camera.clone_for_render(),
                            });
                        } else if *last_sent_smooth_camera != app.camera.smooth_camera {
                            *last_sent_smooth_camera = app.camera.smooth_camera;
                            cmds.push(WaylandCompositorCmd::UpdateCamera(
                                app.camera.clone_for_render(),
                            ));
                        }

                        let drag_ops = app
                            .stage_pointer
                            .drag_ghost
                            .as_ref()
                            .filter(|g| g.is_active())
                            .map(|ghost| {
                                let use_group =
                                    app.current_view.as_ref().map_or(true, |v| v.pipeline);
                                ghost.build_draw_ops(use_group)
                            });
                        let drag_active = drag_ops.is_some();
                        let bench_extras = app
                            .bench
                            .as_ref()
                            .and_then(|b| b.synthetic_extras.clone());
                        let bench_some = bench_extras.is_some();
                        let alloc_key = (alloc_w, alloc_h, effective_scale.to_bits());
                        let vsync_reconf = std::mem::take(&mut app.pending_vsync_reconfigure);
                        let swap_dirty = std::mem::take(&mut app.swapchain_dirty);

                        let state_changed = *last_sent_render != app.config.render
                            || *last_sent_focused != app.window_focused
                            || *last_sent_alloc != alloc_key
                            || *last_sent_stage != app.stage_rect
                            || *last_sent_drag_active != drag_active
                            || drag_active
                            || *last_sent_bench_some != bench_some
                            || *last_sent_telemetry_enabled != want_tel
                            || vsync_reconf
                            || swap_dirty
                            || !cmds.is_empty();

                        let drag_changed = *last_sent_drag_active != drag_active || drag_active;
                        let bench_changed = *last_sent_bench_some != bench_some || bench_some;
                        if state_changed || replay_time_ds.is_some() {
                            *last_sent_render = app.config.render.clone();
                            *last_sent_focused = app.window_focused;
                            *last_sent_alloc = alloc_key;
                            *last_sent_stage = app.stage_rect;
                            *last_sent_drag_active = drag_active;
                            *last_sent_bench_some = bench_some;
                            *last_sent_telemetry_enabled = want_tel;
                            let wt_anchor = app.server_wt_anchor;
                            let render_clone = app.config.render.clone();
                            handle.update_mail(state_changed, |m| {
                                m.render_settings = render_clone;
                                m.window_focused = app.window_focused;
                                m.alloc_w = alloc_w;
                                m.alloc_h = alloc_h;
                                m.gtk_scale = gtk_scale;
                                m.stage_rect = app.stage_rect;
                                if drag_changed {
                                    m.drag_ghost_ops = drag_ops;
                                    m.drag_ghost_ops_dirty = true;
                                }
                                if bench_changed {
                                    m.bench_extras = bench_extras;
                                    m.bench_extras_dirty = true;
                                }
                                m.server_wt_anchor = wt_anchor;
                                m.replay_time_ds = replay_time_ds;
                                m.telemetry_stream_enabled = want_tel;
                                if vsync_reconf {
                                    m.pending_vsync_reconfigure = true;
                                }
                                if swap_dirty {
                                    m.swapchain_dirty = true;
                                }
                                m.cmds.extend(cmds);
                            });
                        }

                        let mut hover_acts = Vec::new();
                        let glides_active = app.camera.has_active_glides(now_ms)
                            || app.camera.has_active_client_anim(local_anim.world_time());
                        if app.repick_stationary_hover_with_anim(
                            app.effective_viewport_config(),
                            local_anim,
                            glides_active || state_changed,
                            now_ms,
                            now_s,
                            time_ds,
                            &mut hover_acts,
                        ) {
                            app.dispatch_workspace_packet_actions(hover_acts);
                        }

                        app.push_status_telemetry(&gpu_info, dt);
                        app.push_telemetry_if_enabled(&gpu_info, Some(last_telemetry));
                    }

                    Some(LinuxPresenter::CairoReadback {
                        gpu_and_comp: (gpu, compositor),
                        bgra,
                        presented_size,
                        current_output_size,
                        last_logical_grid,
                        resize_debouncer,
                        present_resize_debouncer,
                        stage_changed_since_present,
                    }) => {
                        app.push_status_telemetry(&gpu_info, dt);
                        app.push_telemetry_if_enabled(&gpu_info, Some(&compositor.telemetry));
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
                        let is_software = gpu.info.is_software();
                        let eff_max_fps =
                            effective_max_fps(app.config.render.max_fps, is_software);
                        let effective_vsync = effective_swapchain_vsync(
                            app.config.render.vsync,
                            eff_max_fps,
                        );
                        let target_interval = compute_target_frame_interval(
                            eff_max_fps,
                            effective_vsync,
                            is_low_vram,
                            app.window_focused,
                        );
                        let skip_occluded = should_skip_occluded_linux_gtk_render(
                            saw_vsync,
                            from_vsync,
                            app.window_focused,
                        );
                        cairo_frame_tracker.sync_pacing_state(
                            now,
                            effective_vsync,
                            target_interval,
                            app.window_focused,
                        );
                        if skip_occluded {
                            cairo_frame_tracker.on_idle_or_occlusion(now);
                        }
                        let edge = timing.map_or(now, |tick| tick.edge);
                        let should_draw = cairo_vsync_ok
                            && !skip_occluded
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
                            let raw_sample = timing.map_or(now, |tick| tick.edge + tick.refresh);
                            let sample = last_sample.map_or(raw_sample, |prev| raw_sample.max(prev));
                            last_sample = Some(sample);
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
                            let logical_grid = [
                                logical.x.get().round().max(1.0) as u32,
                                logical.y.get().round().max(1.0) as u32,
                            ];
                            let logical_grid_changed = *last_logical_grid != Some(logical_grid);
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
                            let resized = if presented_size.is_none() || logical_grid_changed {
                                *last_logical_grid = Some(logical_grid);
                                resize_debouncer.clear();
                                let did = compositor.resize_output(&gpu.device, target_w, target_h);
                                *current_output_size = (target_w.max(1), target_h.max(1));
                                did
                            } else {
                                resize_debouncer.request(
                                    *current_output_size,
                                    (target_w, target_h),
                                    now,
                                );
                                if let Some((rw, rh)) =
                                    resize_debouncer.take_ready(*current_output_size, now)
                                {
                                    let did = compositor.resize_output(&gpu.device, rw, rh);
                                    *current_output_size = (rw, rh);
                                    did
                                } else {
                                    false
                                }
                            };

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

                            let desired_present_size = compute_linux_gtk_present_size(
                                last_stage.map(|s| [s.phys_w, s.phys_h]),
                                [current_output_size.0, current_output_size.1],
                                &app.config.render,
                                cfg.zoom_mode,
                            );
                            let present_size = match *presented_size {
                                Some(cur_pres) if !logical_grid_changed => {
                                    present_resize_debouncer.request(
                                        cur_pres,
                                        (desired_present_size[0], desired_present_size[1]),
                                        now,
                                    );
                                    if let Some((pw, ph)) =
                                        present_resize_debouncer.take_ready(cur_pres, now)
                                    {
                                        [pw, ph]
                                    } else {
                                        [cur_pres.0, cur_pres.1]
                                    }
                                }
                                _ => {
                                    present_resize_debouncer.clear();
                                    desired_present_size
                                }
                            };
                            compositor.notify_view_revision(app.view_rev);
                            let size_and_stage_unchanged = !resized
                                && *presented_size == Some((present_size[0], present_size[1]))
                                && !*stage_changed_since_present;

                            // Preflight static-frame skip BEFORE allocating a `CommandEncoder`
                            // when output dimensions and `#stage` rect are unchanged.
                            if size_and_stage_unchanged
                                && compositor.can_skip_present(
                                    &app.camera,
                                    &app.assets,
                                    &app.config.render,
                                    &live_extras,
                                    sample_ms,
                                    sample_ds,
                                    DpiScale::new(gtk_scale as f32),
                                )
                            {
                                if !presented_async {
                                    if let Some(sample_ms) = cairo_frame_tracker.on_static_skip(
                                        now,
                                        from_vsync,
                                        effective_vsync,
                                        target_interval,
                                    ) {
                                        app.record_frame_sample(sample_ms);
                                    }
                                }
                            } else {
                                let mut encoder = gpu.device.create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("dmrun_linux_gtk_frame"),
                                    },
                                );
                                compositor.render_scene_with_extras(
                                    &gpu.device,
                                    &gpu.queue,
                                    &mut encoder,
                                    app.current_view.as_deref(),
                                    &app.camera,
                                    &app.assets,
                                    &app.config.render,
                                    DpiScale::new(gtk_scale as f32),
                                    sample_ms,
                                    sample_ds,
                                    Some(&live_extras),
                                );

                                let need_present = !compositor.telemetry.frame_cache_hit
                                    || !size_and_stage_unchanged;

                                let mut hover_acts = Vec::new();
                                if app.repick_stationary_hover_with_anim(
                                    compositor.viewport_config(),
                                    compositor.anim(),
                                    !compositor.telemetry.frame_cache_hit,
                                    sample_ms,
                                    sample_ms * 0.001,
                                    sample_ds,
                                    &mut hover_acts,
                                ) {
                                    app.dispatch_workspace_packet_actions(hover_acts);
                                }

                                if need_present {
                                    compositor.present_gtk(
                                        gpu,
                                        &mut encoder,
                                        &app.config.render,
                                        present_size,
                                        *bgra,
                                    );
                                    let slot = compositor
                                        .encode_async_readback(&gpu.device, &mut encoder);
                                    gpu.queue.submit(Some(encoder.finish()));
                                    if let Some(slot_idx) = slot {
                                        last_cairo_submit = Some(now);
                                        compositor.begin_async_readback_map(slot_idx);
                                        *presented_size = Some((present_size[0], present_size[1]));
                                        *stage_changed_since_present = false;
                                    }
                                } else if !presented_async {
                                    if let Some(sample_ms) = cairo_frame_tracker.on_static_skip(
                                        now,
                                        from_vsync,
                                        effective_vsync,
                                        target_interval,
                                    ) {
                                        app.record_frame_sample(sample_ms);
                                    }
                                }
                            }
                        }
                    }

                    None => {
                        app.push_status_telemetry(&gpu_info, dt);
                        app.push_telemetry_if_enabled(&gpu_info, None);
                    }
                }
                LinuxTickControl {
                    keep_running: true,
                    wants_high_rate_poll: is_wayland_threaded,
                }
            },
        )));

        let wake_handle = host.handle();
        let wake_runner = Rc::clone(&tick_runner);
        let wake_stopped = Rc::clone(&stopped);
        LINUX_GTK_WAKE_CALLBACK.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                if wake_stopped.get() || wake_handle.is_quit_requested() {
                    return;
                }
                let Ok(mut runner) = wake_runner.try_borrow_mut() else {
                    return;
                };
                let ctrl = (*runner)(&wake_handle, None);
                if !ctrl.keep_running {
                    wake_stopped.set(true);
                    drop(runner);
                    wake_handle.request_quit();
                }
            }));
        });
        let _wake_guard = LinuxGtkWakeGuard;

        let loop_runner = Rc::clone(&tick_runner);
        let loop_stopped = Rc::clone(&stopped);
        host.run_with_frame_timing(is_game_window, poll_interval, move |gtk_handle, timing| {
            if loop_stopped.get() {
                return LinuxTickControl {
                    keep_running: false,
                    wants_high_rate_poll: false,
                };
            }
            let Ok(mut runner) = loop_runner.try_borrow_mut() else {
                return LinuxTickControl {
                    keep_running: true,
                    wants_high_rate_poll: is_wayland_threaded,
                };
            };
            let ctrl = (*runner)(gtk_handle, timing);
            if !ctrl.keep_running {
                loop_stopped.set(true);
            }
            ctrl
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_webview::linux_wayland::snap_wayland_cutout_logical;

    #[test]
    fn linux_gtk_poll_interval_avoids_idle_launcher_and_threaded_wayland_spin() {
        assert_eq!(linux_gtk_poll_interval(false, false), Duration::from_millis(250));
        assert_eq!(linux_gtk_poll_interval(false, true), Duration::from_millis(250));
        assert_eq!(linux_gtk_poll_interval(true, true), Duration::from_millis(33));
        assert_eq!(linux_gtk_poll_interval(true, false), Duration::from_millis(16));
    }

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
