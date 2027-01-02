//! Dedicated Linux Wayland `wl_subsurface` Vulkan render thread.
//!
//! Decouples Vulkan swapchain rendering, presentation, and private `wl_event_queue`
//! frame-clock pacing from the GTK3/WebKitGTK UI thread so full-window GTK3 `wl_shm`
//! repaints and WebView DOM updates NEVER stall game frame delivery or induce frame-time
//! sawtooth jitter.

use super::linux_gtk::{
    resolve_wayland_stage_and_cutout, resolve_wayland_subsurface_layout,
    select_wayland_present_mode, should_skip_occluded_wayland_render,
};
use super::*;
use crate::native_webview::StageViewportRect;
use crate::native_webview::linux_wayland::{WaylandRenderClock, WaylandWakeFd};
use crate::render::RenderSettings;
use crate::scene::DrawOp;
use parking_lot::Mutex;
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;

/// Choose `SurfaceConfiguration::desired_maximum_frame_latency` for Wayland Vulkan swapchains:
/// - Software adapters: `1` (serialize CPU rendering).
/// - Hardware GPUs with VSync ON (`effective_vsync == true`): `2` (`minImageCount = 3`) for
///   minimum VSync input latency.
/// - Hardware GPUs with non-VSync pacing (`!effective_vsync`, uncapped or explicit `max_fps`):
///   `4` (`minImageCount = 5`, clamped automatically by `wgpu-core` to `caps.max_image_count - 1`)
///   so Mailbox rotation stays unblocked while explicit-sync Wayland compositors hold scanout +
///   queued + release buffers.
#[inline]
pub(crate) fn desired_wayland_frame_latency(
    is_software_gpu: bool,
    effective_vsync: bool,
) -> u32 {
    if is_software_gpu {
        1
    } else if effective_vsync {
        2
    } else {
        4
    }
}

/// Pure, unit-testable computation of the next `ppoll` timeout on the dedicated Wayland render thread.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_wayland_render_poll_timeout(
    has_view: bool,
    unmapped: bool,
    skip_occluded: bool,
    gpu_busy: bool,
    acquire_retry_needed: bool,
    static_skip_hit: bool,
    effective_vsync: bool,
    window_focused: bool,
    active_glide: bool,
    target_interval: Option<Duration>,
    next_present_at: Option<Instant>,
    debouncer_remaining: Option<Duration>,
    now: Instant,
) -> Duration {
    if unmapped || !has_view || skip_occluded {
        return Duration::from_millis(50);
    }
    if gpu_busy {
        return compute_backpressure_retry_delay(
            target_interval,
            effective_vsync,
            window_focused,
            active_glide,
        );
    }
    if acquire_retry_needed {
        return Duration::from_millis(2);
    }
    if static_skip_hit {
        // Static frame skip: sleep cleanly (50 ms when idle/uncapped, >= 16 ms when pacing
        // animated DMIs/tracks) and wake immediately via `wake_fd` on any new view/camera/UI
        // mail instead of spinning at 144-240 Hz or flooding compositor frame callbacks.
        let mut wait = Duration::from_millis(50);
        if let Some(deb) = debouncer_remaining {
            wait = wait.min(deb);
        }
        return wait;
    }
    if let Some(interval) = target_interval {
        let mut wait = next_present_at
            .map_or(interval, |due| due.saturating_duration_since(now))
            .min(Duration::from_millis(50));
        if let Some(deb) = debouncer_remaining {
            wait = wait.min(deb);
        }
        return wait;
    }
    if !effective_vsync {
        // Active uncapped rendering: non-blocking poll so frames submit back-to-back.
        return Duration::ZERO;
    }
    // Pure VSync (`vsync = true, max_fps = 0`, focused): wake immediately on `wl_callback.done`,
    // with a 50 ms fallback (avoiding 16 ms beat jitter against 60 Hz VSync).
    let mut wait = Duration::from_millis(50);
    if let Some(deb) = debouncer_remaining {
        wait = wait.min(deb);
    }
    wait
}

/// Decide whether the dedicated Wayland render thread should arm `wl_surface.frame()` before
/// presenting a rendered frame:
/// - Always arm when pure VSync is active (`effective_vsync == true`).
/// - Always arm when unfocused (`!window_focused`) so inactive-workspace occlusion detection
///   (`frame_callback_pending == true`) drops GPU usage to 0%.
/// - Skip arming during focused high-FPS / uncapped non-VSync rendering to eliminate needless
///   compositor frame-callback traffic.
#[inline]
pub(crate) fn should_arm_wayland_frame_callback(
    effective_vsync: bool,
    window_focused: bool,
) -> bool {
    effective_vsync || !window_focused
}

/// Ordered state mutations pushed from the GTK main thread to the dedicated Wayland render thread.
pub(crate) enum WaylandCompositorCmd {
    ResetRound,
    SyncClock { wt: f64, tl: f64, anchored_ms: f64 },
    SyncReplayClock { time_ds: f64, tl: f64 },
    ApplyFlick { flick: FlickMsg, now_s: f64 },
    ApplyAnimate(serde_json::Value),
    RegisterFont {
        name: String,
        aliases: Vec<String>,
        bytes: Vec<u8>,
    },
    SetSkinMaptextStyle(String),
    SetViewportConfig(ViewportConfig),
    SetMapFormat(Option<i32>),
    InvalidateAssets,
    InvalidateAssetPaths(Vec<String>),
    SetView {
        view_rev: u64,
        view: Option<Arc<DecodedView>>,
        camera: CameraFollow,
    },
    UpdateCamera(CameraFollow),
}

/// Latest window, settings, clock, and layout snapshot shared from GTK thread -> render thread.
pub(crate) struct WaylandRenderMail {
    pub render_settings: RenderSettings,
    pub window_focused: bool,
    pub alloc_w: i32,
    pub alloc_h: i32,
    pub gtk_scale: f64,
    pub stage_rect: Option<StageRectInfo>,
    pub drag_ghost_ops: Option<Vec<DrawOp>>,
    pub drag_ghost_ops_dirty: bool,
    pub bench_extras: Option<SceneExtras>,
    pub bench_extras_dirty: bool,
    pub server_wt_anchor: Option<(f64, f64)>,
    pub replay_time_ds: Option<f64>,
    pub telemetry_stream_enabled: bool,
    pub pending_vsync_reconfigure: bool,
    pub swapchain_dirty: bool,
    pub cmds: Vec<WaylandCompositorCmd>,
}

/// Lightweight telemetry & reveal feedback published from render thread -> GTK thread.
#[derive(Default)]
pub(crate) struct WaylandRenderFeedback {
    pub revealed: bool,
    pub frame_samples_ms: Vec<f32>,
    pub latest_telemetry: RenderTelemetry,
    pub telemetry_dirty: bool,
    pub last_cutout: Option<StageViewportRect>,
}

/// GTK-thread handle to the running dedicated Wayland Vulkan render thread.
pub(crate) struct WaylandRenderHandle {
    mail: Arc<Mutex<WaylandRenderMail>>,
    feedback: Arc<Mutex<WaylandRenderFeedback>>,
    wake: Arc<WaylandWakeFd>,
    stop_flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WaylandRenderHandle {
    /// Spawn the dedicated Wayland Vulkan render thread, transferring exclusive ownership of
    /// `gpu`, `surface`, `compositor`, and `clock` off the GTK main thread.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn(
        gpu: GpuContext,
        surface: wgpu::Surface<'static>,
        surface_config: wgpu::SurfaceConfiguration,
        present_modes: Vec<wgpu::PresentMode>,
        clear_color: wgpu::Color,
        compositor: WgpuCompositor,
        clock: WaylandRenderClock,
        assets: AssetManager,
        wake: Arc<WaylandWakeFd>,
        start_instant: Instant,
        initial_mail: WaylandRenderMail,
    ) -> Result<Self, String> {
        let mail = Arc::new(Mutex::new(initial_mail));
        let feedback = Arc::new(Mutex::new(WaylandRenderFeedback::default()));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let t_mail = Arc::clone(&mail);
        let t_feedback = Arc::clone(&feedback);
        let t_wake = Arc::clone(&wake);
        let t_stop = Arc::clone(&stop_flag);

        let thread = std::thread::Builder::new()
            .name("dmrun-wayland-render".to_string())
            .spawn(move || {
                wayland_render_thread_main(
                    gpu,
                    surface,
                    surface_config,
                    present_modes,
                    clear_color,
                    compositor,
                    clock,
                    assets,
                    start_instant,
                    t_mail,
                    t_feedback,
                    t_wake,
                    t_stop,
                );
            })
            .map_err(|e| format!("Failed to spawn Wayland Vulkan render thread: {e}"))?;

        Ok(Self {
            mail,
            feedback,
            wake,
            stop_flag,
            thread: Some(thread),
        })
    }

    /// Mutate shared render mail under a brief lock and wake the render thread if `should_wake`.
    pub(crate) fn update_mail<F>(&self, should_wake: bool, f: F)
    where
        F: FnOnce(&mut WaylandRenderMail),
    {
        {
            let mut guard = self.mail.lock();
            f(&mut guard);
        }
        if should_wake {
            self.wake.wake();
        }
    }

    /// Drain recorded frame-time samples, reveal flag, and (only when dirty and requested for
    /// HUD/Settings) the latest `RenderTelemetry` snapshot.
    pub(crate) fn drain_feedback(
        &self,
        samples_out: &mut Vec<f32>,
        want_telemetry: bool,
    ) -> (bool, Option<RenderTelemetry>, Option<StageViewportRect>) {
        let mut fb = self.feedback.lock();
        samples_out.append(&mut fb.frame_samples_ms);
        let telemetry = if want_telemetry && fb.telemetry_dirty {
            fb.telemetry_dirty = false;
            Some(fb.latest_telemetry.clone())
        } else {
            None
        };
        (fb.revealed, telemetry, fb.last_cutout.take())
    }

    /// Deterministically stop and join the render thread so `wgpu::Surface<'static>`,
    /// `WgpuCompositor`, and `GpuContext` are fully dropped BEFORE `child_surface.destroy()`.
    pub(crate) fn shutdown(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.wake.wake();
        if let Some(jh) = self.thread.take() {
            let _ = jh.join();
        }
    }
}

impl Drop for WaylandRenderHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[allow(clippy::too_many_arguments)]
fn wayland_render_thread_main(
    gpu: GpuContext,
    surface: wgpu::Surface<'static>,
    mut surface_config: wgpu::SurfaceConfiguration,
    present_modes: Vec<wgpu::PresentMode>,
    clear_color: wgpu::Color,
    mut compositor: WgpuCompositor,
    mut clock: WaylandRenderClock,
    assets: AssetManager,
    start_instant: Instant,
    mail: Arc<Mutex<WaylandRenderMail>>,
    feedback: Arc<Mutex<WaylandRenderFeedback>>,
    wake: Arc<WaylandWakeFd>,
    stop_flag: Arc<AtomicBool>,
) {
    let pending_gpu_frames = Arc::new(AtomicU32::new(0));
    let mut resize_debouncer = SwapchainResizeDebouncer::new();
    let mut frame_clock = FrameClock::new();

    let mut current_view: Option<Arc<DecodedView>> = None;
    let mut view_rev: u64 = 0;
    let mut camera = CameraFollow::new(true);
    let mut pending_vsync_reconfigure = false;
    let mut surface_dirty = true;

    let mut last_geom: (i32, i32, u64) = (0, 0, 0);
    let mut last_sub_dims: Option<(i32, i32)> = None;
    let mut last_logical_grid: Option<[u32; 2]> = None;
    let mut last_cutout: Option<StageViewportRect> = None;
    let mut revealed = false;
    let mut saw_vsync = false;

    let mut last_render = Instant::now() - Duration::from_millis(20);
    let mut frame_tracker = FrameTimeTracker::new();
    let mut last_frame_step = Instant::now();
    let mut next_present_at: Option<Instant> = None;
    let mut last_telemetry_publish = Instant::now() - Duration::from_secs(1);

    let mut last_perf_log = Instant::now();
    let mut present_count: u64 = 0;
    let mut skip_count: u64 = 0;
    let mut vsync_count: u64 = 0;
    let mut busy_count: u64 = 0;
    let mut sum_render_us: u64 = 0;
    let mut sum_acquire_us: u64 = 0;
    let mut sum_submit_us: u64 = 0;
    let mut sum_vk_present_us: u64 = 0;
    let mut sum_poll_us: u64 = 0;
    let mut sum_cfg_us: u64 = 0;
    let mut cfg_count: u64 = 0;
    let mut perf_gaps_ms: Vec<f32> = Vec::with_capacity(256);

    let mut local_cmds: Vec<WaylandCompositorCmd> = Vec::with_capacity(16);
    let mut cached_drag_ghost_ops: Option<Vec<DrawOp>> = None;
    let mut cached_bench_extras: Option<SceneExtras> = None;
    let mut scene_pace = ScenePace::new();
    let mut last_seen_assets_rev: u64 = assets.revision();
    let mut next_poll_timeout = Duration::ZERO;

    let memory_tier = gpu.info.memory_tier();
    let is_low_vram = gpu.info.is_low_vram();
    let is_software = gpu.info.is_software();
    let max_in_flight = max_in_flight_frames_for_gpu(is_software);

    while !stop_flag.load(Ordering::Acquire) {
        let poll_res = clock.wait_or_poll(&wake, Some(next_poll_timeout));
        if stop_flag.load(Ordering::Acquire) || poll_res.disconnected {
            break;
        }
        let from_vsync = poll_res.frame_done;
        if from_vsync {
            saw_vsync = true;
            scene_pace.on_present_complete();
        }
        let now = Instant::now();
        let step_dt = now
            .saturating_duration_since(last_frame_step)
            .as_secs_f64()
            .clamp(0.0005, 0.1);
        last_frame_step = now;
        let now_s = now.saturating_duration_since(start_instant).as_secs_f64();
        let now_ms = now_s * 1000.0;

        let perf_debug = tracing::enabled!(tracing::Level::DEBUG);
        if pending_gpu_frames.load(Ordering::Acquire) > 0 {
            if perf_debug {
                let t0 = Instant::now();
                gpu.device.poll(wgpu::Maintain::Poll);
                sum_poll_us = sum_poll_us.saturating_add(t0.elapsed().as_micros() as u64);
            } else {
                gpu.device.poll(wgpu::Maintain::Poll);
            }
        }

        // 1. Drain latest state & compositor commands from GTK thread (brief microsecond lock).
        let (
            render_settings,
            window_focused,
            alloc_w,
            alloc_h,
            gtk_scale,
            stage_rect,
            server_wt_anchor,
            replay_time_ds,
            telemetry_stream_enabled,
        ) = {
            let mut m = mail.lock();
            if m.pending_vsync_reconfigure {
                m.pending_vsync_reconfigure = false;
                pending_vsync_reconfigure = true;
            }
            if m.swapchain_dirty {
                m.swapchain_dirty = false;
                surface_dirty = true;
            }
            if m.drag_ghost_ops_dirty {
                m.drag_ghost_ops_dirty = false;
                cached_drag_ghost_ops = m.drag_ghost_ops.take();
            }
            if m.bench_extras_dirty {
                m.bench_extras_dirty = false;
                cached_bench_extras = m.bench_extras.take();
            }
            local_cmds.append(&mut m.cmds);
            (
                m.render_settings.clone(),
                m.window_focused,
                m.alloc_w,
                m.alloc_h,
                m.gtk_scale,
                m.stage_rect,
                m.server_wt_anchor,
                m.replay_time_ds,
                m.telemetry_stream_enabled,
            )
        };

        let cur_assets_rev = assets.revision();
        if cur_assets_rev != last_seen_assets_rev {
            last_seen_assets_rev = cur_assets_rev;
            scene_pace.bump_inputs();
        }
        if !local_cmds.is_empty() || surface_dirty {
            scene_pace.bump_inputs();
        }
        for cmd in local_cmds.drain(..) {
            match cmd {
                WaylandCompositorCmd::ResetRound => {
                    compositor.reset_round();
                    surface_dirty = true;
                }
                WaylandCompositorCmd::SyncClock {
                    wt,
                    tl,
                    anchored_ms,
                } => {
                    compositor.sync_clock_at(wt, tl, anchored_ms);
                    camera.sync_clock(wt, anchored_ms);
                }
                WaylandCompositorCmd::SyncReplayClock { time_ds, tl } => {
                    compositor.anim_mut().sync_clock(time_ds, tl);
                }
                WaylandCompositorCmd::ApplyFlick { flick, now_s: fs } => {
                    compositor.apply_flick_with_assets(
                        &flick,
                        current_view.as_deref(),
                        &assets,
                        fs,
                    );
                }
                WaylandCompositorCmd::ApplyAnimate(pkt) => {
                    compositor.anim_mut().apply_animate_packet(&pkt);
                }
                WaylandCompositorCmd::RegisterFont {
                    name,
                    aliases,
                    bytes,
                } => {
                    if aliases.is_empty() {
                        compositor.register_font_resource(name, bytes);
                    } else {
                        compositor.register_font_with_aliases(&name, &aliases, bytes);
                    }
                    surface_dirty = true;
                }
                WaylandCompositorCmd::SetSkinMaptextStyle(css) => {
                    compositor.set_skin_maptext_style(&css);
                    surface_dirty = true;
                }
                WaylandCompositorCmd::SetViewportConfig(cfg) => {
                    compositor.set_viewport_config(cfg);
                    surface_dirty = true;
                }
                WaylandCompositorCmd::SetMapFormat(fmt) => {
                    compositor.set_map_format(fmt);
                }
                WaylandCompositorCmd::InvalidateAssets => {
                    compositor.invalidate_assets();
                    surface_dirty = true;
                }
                WaylandCompositorCmd::InvalidateAssetPaths(paths) => {
                    compositor.invalidate_asset_paths(&paths);
                    surface_dirty = true;
                }
                WaylandCompositorCmd::SetView {
                    view_rev: rev,
                    view,
                    camera: cam,
                } => {
                    view_rev = rev;
                    current_view = view;
                    camera = cam;
                }
                WaylandCompositorCmd::UpdateCamera(cam) => {
                    camera = cam;
                }
            }
        }
        if replay_time_ds.is_none() && !compositor.anim().is_wall_clock_anchored() {
            compositor.advance_animation_clock(step_dt);
        }
        compositor.set_render_graph_telemetry_enabled(telemetry_stream_enabled);

        if clock.is_unmapped() {
            frame_tracker.on_idle_or_occlusion(now);
            next_poll_timeout = Duration::from_millis(50);
            continue;
        }

        // 2. Synchronize `wp_viewport` destination, debounced swapchain resize, and latency mode.
        let effective_scale = clock.effective_scale(gtk_scale);
        let has_viewport = clock.has_viewport();
        let pref_scale_120 = clock.preferred_scale_120();
        let gtk_scale_int = gtk_scale.round().max(1.0) as i32;
        let logical = camera.logical_view_size();
        let logical_grid = [
            logical.x.get().round().max(1.0) as u32,
            logical.y.get().round().max(1.0) as u32,
        ];
        let logical_grid_changed = last_logical_grid != Some(logical_grid);
        let cfg = compositor.viewport_config();

        let eff_max_fps = effective_max_fps(render_settings.max_fps, is_software);
        let effective_vsync = effective_swapchain_vsync(render_settings.vsync, eff_max_fps);
        let target_mode = select_wayland_present_mode(&present_modes);
        let target_latency = desired_wayland_frame_latency(is_software, effective_vsync);

        let mut configure_swapchain =
            |cfg_mut: &mut wgpu::SurfaceConfiguration, w: u32, h: u32| {
                let nw = w.max(1);
                let nh = h.max(1);
                if cfg_mut.width == nw
                    && cfg_mut.height == nh
                    && cfg_mut.present_mode == target_mode
                    && cfg_mut.desired_maximum_frame_latency == target_latency
                {
                    return;
                }
                let t_cfg = perf_debug.then(Instant::now);
                cfg_mut.width = nw;
                cfg_mut.height = nh;
                cfg_mut.present_mode = target_mode;
                cfg_mut.desired_maximum_frame_latency = target_latency;
                surface.configure(&gpu.device, cfg_mut);
                if let Some(t0) = t_cfg {
                    sum_cfg_us = sum_cfg_us.saturating_add(t0.elapsed().as_micros() as u64);
                    cfg_count = cfg_count.saturating_add(1);
                }
                surface_dirty = true;
            };

        let stage_bounds_phys = if has_viewport {
            if let Some(sr) = stage_rect {
                let raw_stage = StageViewportRect::from_physical_dpr_and_viewport(
                    sr.phys_x, sr.phys_y, sr.phys_w, sr.phys_h, sr.dpr, sr.vw, sr.vh,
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
                    let (_, _, sw, sh) = layout.sub_rect;
                    let buf_target = clock.sync_viewport_destination(sw, sh, gtk_scale_int);
                    last_sub_dims = Some((sw, sh));
                    last_geom = (alloc_w, alloc_h, effective_scale.to_bits());
                    let cur_surf = (surface_config.width, surface_config.height);

                    if !revealed
                        || pending_vsync_reconfigure
                        || logical_grid_changed
                        || surface_config.desired_maximum_frame_latency != target_latency
                    {
                        pending_vsync_reconfigure = false;
                        resize_debouncer.clear();
                        configure_swapchain(&mut surface_config, buf_target.0, buf_target.1);
                    } else {
                        resize_debouncer.request(cur_surf, buf_target, now);
                        if let Some((rw, rh)) = resize_debouncer.take_ready(cur_surf, now) {
                            configure_swapchain(&mut surface_config, rw, rh);
                        }
                    }

                    if (surface_config.width, surface_config.height) == buf_target {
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
                    if last_cutout != Some(layout.cutout) {
                        last_cutout = Some(layout.cutout);
                        surface_dirty = true;
                        feedback.lock().last_cutout = Some(layout.cutout);
                    }
                    Some(layout.fit_phys_bounds)
                } else {
                    None
                }
            } else {
                let geom_key = (alloc_w, alloc_h, effective_scale.to_bits());
                if last_geom != geom_key
                    || pending_vsync_reconfigure
                    || surface_config.desired_maximum_frame_latency != target_latency
                {
                    last_geom = geom_key;
                    pending_vsync_reconfigure = false;
                    let (buf_w, buf_h) =
                        clock.sync_viewport_destination(alloc_w, alloc_h, gtk_scale_int);
                    let cur_surf = (surface_config.width, surface_config.height);
                    if !revealed {
                        resize_debouncer.clear();
                        configure_swapchain(&mut surface_config, buf_w, buf_h);
                    } else {
                        resize_debouncer.request(cur_surf, (buf_w, buf_h), now);
                    }
                }
                if let Some((rw, rh)) = resize_debouncer
                    .take_ready((surface_config.width, surface_config.height), now)
                {
                    configure_swapchain(&mut surface_config, rw, rh);
                }
                None
            }
        } else {
            let geom_key = (alloc_w, alloc_h, effective_scale.to_bits());
            if last_geom != geom_key
                || pending_vsync_reconfigure
                || surface_config.desired_maximum_frame_latency != target_latency
            {
                last_geom = geom_key;
                pending_vsync_reconfigure = false;
                let (buf_w, buf_h) =
                    clock.sync_viewport_destination(alloc_w, alloc_h, gtk_scale_int);
                resize_debouncer.clear();
                configure_swapchain(&mut surface_config, buf_w, buf_h);
            }
            if let Some(sr) = stage_rect {
                let raw_stage = StageViewportRect::from_physical_dpr_and_viewport(
                    sr.phys_x, sr.phys_y, sr.phys_w, sr.phys_h, sr.dpr, sr.vw, sr.vh,
                );
                if let Some((stage_phys, cutout_rect)) = resolve_wayland_stage_and_cutout(
                    raw_stage,
                    gtk_scale,
                    alloc_w as f64,
                    alloc_h as f64,
                    effective_scale,
                    surface_config.width,
                    surface_config.height,
                    [logical.x.get().max(1.0), logical.y.get().max(1.0)],
                    &cfg,
                ) {
                    compositor.set_stage_viewport(
                        stage_phys[0],
                        stage_phys[1],
                        stage_phys[2],
                        stage_phys[3],
                    );
                    if last_cutout != Some(cutout_rect) {
                        last_cutout = Some(cutout_rect);
                        surface_dirty = true;
                        feedback.lock().last_cutout = Some(cutout_rect);
                    }
                    Some(stage_phys)
                } else {
                    None
                }
            } else {
                None
            }
        };

        // 3. Pacing, occlusion skip, and GPU backpressure gate.
        let target_interval = compute_target_frame_interval(
            eff_max_fps,
            effective_vsync,
            is_low_vram,
            window_focused,
        );
        let pending_gpu_now = pending_gpu_frames.load(Ordering::Acquire);
        let callback_pending = clock.is_frame_callback_pending();
        scene_pace.sync_in_flight(pending_gpu_now, callback_pending, now);
        let is_uncapped_wayland =
            !effective_vsync && target_interval.is_none() && window_focused;
        let gpu_busy = if is_uncapped_wayland {
            pending_gpu_now >= max_in_flight
        } else {
            pending_gpu_now > 0 && (scene_pace.in_flight() || pending_gpu_now >= max_in_flight)
        };
        let present_backpressure = !is_uncapped_wayland && scene_pace.in_flight();
        if gpu_busy {
            busy_count = busy_count.saturating_add(1);
        }
        let skip_occluded = should_skip_occluded_wayland_render(
            saw_vsync || revealed,
            from_vsync,
            window_focused,
            callback_pending,
        );
        frame_tracker.sync_pacing_state(now, effective_vsync, target_interval, window_focused);
        if skip_occluded {
            frame_tracker.on_idle_or_occlusion(now);
        }

        let should_draw = !skip_occluded
            && current_view.is_some()
            && !gpu_busy
            && !present_backpressure
            && match target_interval {
                None => {
                    next_present_at = None;
                    if effective_vsync {
                        from_vsync
                            || !saw_vsync
                            || now.saturating_duration_since(last_render)
                                >= Duration::from_millis(50)
                    } else {
                        true
                    }
                }
                Some(interval) => {
                    if from_vsync {
                        should_render_linux_gtk_frame(
                            now,
                            true,
                            effective_vsync,
                            Some(interval),
                            last_render,
                            &mut next_present_at,
                        )
                    } else {
                        check_and_advance_frame_deadline(now, interval, &mut next_present_at)
                            .is_ok()
                    }
                }
            };

        let mut acquire_retry_needed = false;
        let mut static_skip_hit = false;
        let mut static_skip_has_anim = false;
        let mut scene_next_change: Option<Instant> = None;

        if should_draw {
            let prep_gen = scene_pace.begin_prepare();
            let render_dt = now
                .saturating_duration_since(last_render)
                .as_secs_f32()
                .min(0.1);
            last_render = now;

            let (target_w, target_h) = compute_optimal_output_dims(
                stage_bounds_phys,
                [logical.x.get(), logical.y.get()],
                &cfg,
                render_settings.resolution_scale,
                render_settings.preset,
                memory_tier,
            );
            if !resize_debouncer.is_pending() || logical_grid_changed {
                last_logical_grid = Some(logical_grid);
                if compositor.resize_output(&gpu.device, target_w, target_h) {
                    surface_dirty = true;
                }
            }

            let mut live_extras = cached_bench_extras
                .clone()
                .map(|mut ex| {
                    ex.dt = render_dt;
                    ex
                })
                .unwrap_or(SceneExtras {
                    dt: render_dt,
                    ..SceneExtras::default()
                });
            if let Some(ops) = cached_drag_ghost_ops.as_ref() {
                live_extras.extra_overlay_ops = ops.clone();
            }

            compositor.notify_view_revision(view_rev);
            let preflight_ds = if let Some(rt) = replay_time_ds {
                rt
            } else if let Some((wt, anchored_ms)) = server_wt_anchor {
                wt + ((now_ms - anchored_ms).max(0.0) / 100.0)
            } else {
                now_ms / 100.0
            };
            // Check `can_skip_present` BEFORE acquiring a swapchain texture, creating a
            // `CommandEncoder`, or calling `render_scene_with_extras`!
            if !surface_dirty
                && revealed
                && compositor.can_skip_present(
                    &camera,
                    &assets,
                    &render_settings,
                    &live_extras,
                    now_ms,
                    preflight_ds,
                    DpiScale::new(effective_scale as f32),
                )
            {
                let next_change = compositor.next_scene_change_at(
                    current_view.as_deref(),
                    &camera,
                    &assets,
                    &live_extras,
                    now,
                    now_ms,
                    preflight_ds,
                    false,
                );
                let incomplete = compositor.has_incomplete_work(&assets);
                scene_pace.prepared(prep_gen, next_change, incomplete);
                scene_next_change = next_change;
                let immediate_change = incomplete
                    || next_change.is_some_and(|due| due <= now + Duration::from_millis(16));
                // Only request a bare Wayland frame callback when continuous animation or an
                // imminent (< 16 ms) change needs VBlank-paced checking; static or slow-DMI scenes
                // sleep in `ppoll` until exact `next_change` and wake instantly via `wake_fd`.
                if immediate_change && effective_vsync {
                    clock.commit_bare_frame_callback();
                }
                static_skip_hit = true;
                static_skip_has_anim = immediate_change || assets.in_flight_count() > 0;
                skip_count = skip_count.saturating_add(1);
                if from_vsync {
                    vsync_count = vsync_count.saturating_add(1);
                }
                if let Some(sample_ms) =
                    frame_tracker.on_static_skip(now, from_vsync, effective_vsync, target_interval)
                {
                    if perf_debug {
                        perf_gaps_ms.push(sample_ms);
                    }
                    let mut fb = feedback.lock();
                    if fb.frame_samples_ms.len() < 256 {
                        fb.frame_samples_ms.push(sample_ms);
                    }
                }
            } else {
                // Acquire swapchain image FIRST, then sample `frame_clock.at(...)` AFTER
                // `get_current_texture()` returns so any compositor wait never skews glide motion!
                let frame_work_start = Instant::now();
                let t_acq = perf_debug.then(Instant::now);
                let tex_res = surface.get_current_texture();
                if let Some(t0) = t_acq {
                    sum_acquire_us =
                        sum_acquire_us.saturating_add(t0.elapsed().as_micros() as u64);
                }
                match tex_res {
                    Ok(frame) => {
                        let post_acq_ms = Instant::now()
                            .saturating_duration_since(start_instant)
                            .as_secs_f64()
                            * 1000.0;
                        let render_now_ms = frame_clock.at(post_acq_ms);
                        let render_ds = if let Some(rt) = replay_time_ds {
                            rt
                        } else if let Some((wt, anchored_ms)) = server_wt_anchor {
                            wt + ((render_now_ms - anchored_ms).max(0.0) / 100.0)
                        } else {
                            render_now_ms / 100.0
                        };

                        let mut encoder = gpu
                            .device
                            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("dmrun_linux_wayland_frame"),
                            });
                        let t_render = perf_debug.then(Instant::now);
                        compositor.render_scene_with_extras(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            current_view.as_deref(),
                            &camera,
                            &assets,
                            &render_settings,
                            DpiScale::new(effective_scale as f32),
                            render_now_ms,
                            render_ds,
                            Some(&live_extras),
                        );
                        if let Some(t0) = t_render {
                            sum_render_us =
                                sum_render_us.saturating_add(t0.elapsed().as_micros() as u64);
                        }

                        let t_sub = perf_debug.then(Instant::now);
                        let view = frame
                            .texture
                            .create_view(&wgpu::TextureViewDescriptor::default());
                        compositor.present_to_surface_view(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            &view,
                            surface_config.format,
                            [surface_config.width, surface_config.height],
                            clear_color,
                            &render_settings,
                        );
                        submit_frame_tracked(&gpu.queue, encoder.finish(), &pending_gpu_frames);
                        if let Some(t0) = t_sub {
                            sum_submit_us =
                                sum_submit_us.saturating_add(t0.elapsed().as_micros() as u64);
                        }

                        let t_vk = perf_debug.then(Instant::now);
                        if should_arm_wayland_frame_callback(effective_vsync, window_focused) {
                            clock.request_frame_callback();
                        }
                        frame.present();
                        clock.flush();
                        let after_present = Instant::now();
                        let next_change = compositor.next_scene_change_at(
                            current_view.as_deref(),
                            &camera,
                            &assets,
                            &live_extras,
                            after_present,
                            render_now_ms,
                            render_ds,
                            false,
                        );
                        let incomplete = compositor.has_incomplete_work(&assets);
                        scene_pace.prepared(prep_gen, next_change, incomplete);
                        scene_pace.mark_presented(after_present);
                        scene_pace.sync_in_flight(
                            pending_gpu_frames.load(Ordering::Acquire),
                            clock.is_frame_callback_pending(),
                            after_present,
                        );
                        scene_next_change = next_change;
                        let work_ms = frame_work_start.elapsed().as_secs_f32() * 1000.0;
                        if let Some(t0) = t_vk {
                            sum_vk_present_us =
                                sum_vk_present_us.saturating_add(t0.elapsed().as_micros() as u64);
                        }
                        surface_dirty = false;

                        let newly_revealed = !revealed && last_cutout.is_some();
                        if newly_revealed {
                            revealed = true;
                        }
                        present_count = present_count.saturating_add(1);
                        if from_vsync {
                            vsync_count = vsync_count.saturating_add(1);
                        }
                        let sample_opt = frame_tracker.on_frame_presented(
                            now,
                            work_ms,
                            from_vsync,
                            effective_vsync,
                            target_interval,
                        );
                        if sample_opt.is_some() || newly_revealed {
                            if let Some(sample_ms) = sample_opt {
                                if perf_debug {
                                    perf_gaps_ms.push(sample_ms);
                                }
                            }
                            let mut fb = feedback.lock();
                            if newly_revealed {
                                fb.revealed = true;
                            }
                            if let Some(sample_ms) = sample_opt {
                                if fb.frame_samples_ms.len() < 256 {
                                    fb.frame_samples_ms.push(sample_ms);
                                }
                            }
                        }
                    }
                    Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                        resize_debouncer.clear();
                        let (w, h) = if let Some((sw, sh)) = last_sub_dims {
                            clock.sync_viewport_destination(sw, sh, gtk_scale_int)
                        } else {
                            clock.sync_viewport_destination(alloc_w, alloc_h, gtk_scale_int)
                        };
                        surface_config.width = w.max(1);
                        surface_config.height = h.max(1);
                        surface_config.present_mode = target_mode;
                        surface_config.desired_maximum_frame_latency = target_latency;
                        let t_cfg = perf_debug.then(Instant::now);
                        surface.configure(&gpu.device, &surface_config);
                        if let Some(t0) = t_cfg {
                            sum_cfg_us =
                                sum_cfg_us.saturating_add(t0.elapsed().as_micros() as u64);
                            cfg_count = cfg_count.saturating_add(1);
                        }
                        surface_dirty = true;
                        acquire_retry_needed = true;
                    }
                    Err(wgpu::SurfaceError::Timeout | wgpu::SurfaceError::OutOfMemory) => {
                        tracing::debug!(
                            "Wayland swapchain acquire transient skip (timeout/oom)"
                        );
                        acquire_retry_needed = window_focused;
                    }
                    Err(err) => {
                        tracing::warn!("Wayland swapchain acquire error: {err}");
                        acquire_retry_needed = window_focused;
                    }
                }
            }
        }

        // Publish latest RenderTelemetry snapshot periodically (~250 ms) only when Settings or
        // F3 HUD is open so normal gameplay never clones telemetry vectors across threads.
        if telemetry_stream_enabled && last_telemetry_publish.elapsed() >= Duration::from_millis(250)
        {
            last_telemetry_publish = Instant::now();
            let mut fb = feedback.lock();
            fb.latest_telemetry = compositor.telemetry.clone();
            fb.telemetry_dirty = true;
        }

        if effective_vsync
            && target_interval.is_none()
            && !skip_occluded
            && current_view.is_some()
            && !clock.is_frame_callback_pending()
            && (!static_skip_hit || static_skip_has_anim)
        {
            clock.commit_bare_frame_callback();
        }

        if perf_debug && last_perf_log.elapsed() >= Duration::from_secs(1) {
            let elapsed = last_perf_log.elapsed().as_secs_f64().max(0.001);
            let total = present_count + skip_count;
            let n_pres = present_count.max(1) as f64;
            let (mean_ms, p99_ms) = if perf_gaps_ms.is_empty() {
                (0.0f32, 0.0f32)
            } else {
                let sum: f32 = perf_gaps_ms.iter().sum();
                let mean = sum / perf_gaps_ms.len() as f32;
                perf_gaps_ms.sort_by(f32::total_cmp);
                let p99 = perf_gaps_ms[(perf_gaps_ms.len() * 99 / 100).min(perf_gaps_ms.len() - 1)];
                (mean, p99)
            };
            let hud_fps = if mean_ms > 0.05 { 1000.0 / mean_ms } else { 0.0 };
            tracing::debug!(
                "Wayland subsurface telemetry (threaded): rate={:.1}Hz (present={} skip={} vsync={} busy={}) hud_fps={:.1} mean={:.2}ms p99={:.2}ms focused={} lat={} render={:.2}ms acq={:.2}ms sub={:.2}ms vkpres={:.2}ms poll={:.2}ms cfg={:.2}ms(n={}) size={}x{} out={}x{} draws={}(spr={}) planes={}(t={}) sprites={}",
                (total as f64) / elapsed,
                present_count,
                skip_count,
                vsync_count,
                busy_count,
                hud_fps,
                mean_ms,
                p99_ms,
                window_focused,
                surface_config.desired_maximum_frame_latency,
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
            last_perf_log = Instant::now();
            present_count = 0;
            skip_count = 0;
            vsync_count = 0;
            busy_count = 0;
            sum_render_us = 0;
            sum_acquire_us = 0;
            sum_submit_us = 0;
            sum_vk_present_us = 0;
            sum_poll_us = 0;
            sum_cfg_us = 0;
            cfg_count = 0;
            perf_gaps_ms.clear();
        }

        let now_after = Instant::now();
        let now_after_ms = now_after
            .saturating_duration_since(start_instant)
            .as_secs_f64()
            * 1000.0;
        let active_glide = camera.has_active_client_anim(compositor.anim().world_time())
            || camera.has_active_glides(now_after_ms);
        next_poll_timeout = compute_wayland_render_poll_timeout(
            current_view.is_some(),
            clock.is_unmapped(),
            skip_occluded,
            gpu_busy,
            acquire_retry_needed,
            static_skip_hit,
            effective_vsync,
            window_focused,
            active_glide,
            target_interval,
            next_present_at,
            resize_debouncer.remaining(now_after),
            now_after,
        );
        if let Some(deadline) = scene_pace.in_flight_deadline(now_after) {
            if !gpu_busy {
                next_poll_timeout = next_poll_timeout.min(deadline.saturating_duration_since(now_after));
            }
        }
        if static_skip_hit {
            if let Some(due) = scene_next_change {
                let wait_for_change = due.saturating_duration_since(now_after);
                next_poll_timeout = if assets.in_flight_count() > 0 {
                    wait_for_change.min(Duration::from_millis(32))
                } else {
                    wait_for_change
                };
            } else if assets.in_flight_count() > 0 {
                next_poll_timeout = Duration::from_millis(32);
            } else if static_skip_has_anim && !effective_vsync {
                let anim_poll = if is_software || !window_focused {
                    Duration::from_millis(33)
                } else {
                    Duration::from_millis(16)
                };
                next_poll_timeout = next_poll_timeout.min(anim_poll);
            }
            if let Some(asset_retry) = assets.next_retry_at() {
                if asset_retry <= now_after {
                    let _ = assets.enqueue_due_retries(now_after);
                } else {
                    next_poll_timeout =
                        next_poll_timeout.min(asset_retry.saturating_duration_since(now_after));
                }
            }
            if let Some(deb) = resize_debouncer.remaining(now_after) {
                next_poll_timeout = next_poll_timeout.min(deb);
            }
        }
    }

    // Strict teardown order: drop Vulkan surface FIRST, then compositor, then GPU device, then Wayland clock.
    drop(surface);
    drop(compositor);
    drop(gpu);
    drop(clock);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_frame_latency_scales_with_vsync_and_cap_mode() {
        assert_eq!(desired_wayland_frame_latency(true, true), 1);
        assert_eq!(desired_wayland_frame_latency(true, false), 1);
        assert_eq!(desired_wayland_frame_latency(false, true), 2);
        assert_eq!(desired_wayland_frame_latency(false, false), 4);
    }

    #[test]
    fn wayland_frame_callback_only_armed_for_vsync_or_unfocused_occlusion() {
        assert!(should_arm_wayland_frame_callback(true, true));
        assert!(should_arm_wayland_frame_callback(true, false));
        assert!(should_arm_wayland_frame_callback(false, false));
        assert!(!should_arm_wayland_frame_callback(false, true));
    }

    #[test]
    fn wayland_render_poll_timeout_never_spins_on_static_skip_or_occlusion() {
        let now = Instant::now();
        // Uncapped active scene polls non-blockingly (`0 ms`).
        assert_eq!(
            compute_wayland_render_poll_timeout(
                true, false, false, false, false, false, false, true, false, None, None, None, now
            ),
            Duration::ZERO
        );
        // Uncapped static frame sleeps cleanly (`50 ms`, woken on wake_fd / VBlank) — zero flood!
        assert_eq!(
            compute_wayland_render_poll_timeout(
                true, false, false, false, false, true, false, true, false, None, None, None, now
            ),
            Duration::from_millis(50)
        );
        // Capped 240 FPS static frame ALSO sleeps cleanly (`50 ms`, clamped by debouncer) instead
        // of spinning at 4.16 ms intervals!
        assert_eq!(
            compute_wayland_render_poll_timeout(
                true,
                false,
                false,
                false,
                false,
                true,
                false,
                true,
                false,
                Some(Duration::from_micros(4_167)),
                Some(now + Duration::from_micros(4_167)),
                None,
                now
            ),
            Duration::from_millis(50)
        );
        // Occluded or unmapped sleeps 50 ms (0% GPU/CPU).
        assert_eq!(
            compute_wayland_render_poll_timeout(
                true, false, true, false, false, false, true, false, false, None, None, None, now
            ),
            Duration::from_millis(50)
        );
        // Fixed 60 FPS cap sleeps exact remaining sub-millisecond duration.
        let due = now + Duration::from_micros(9_400);
        assert_eq!(
            compute_wayland_render_poll_timeout(
                true,
                false,
                false,
                false,
                false,
                false,
                false,
                true,
                false,
                Some(Duration::from_micros(16_667)),
                Some(due),
                None,
                now
            ),
            Duration::from_micros(9_400)
        );
        // Pending debounced resize settle clamps VSync wait so swapchain settles promptly.
        assert_eq!(
            compute_wayland_render_poll_timeout(
                true,
                false,
                false,
                false,
                false,
                false,
                true,
                true,
                false,
                None,
                None,
                Some(Duration::from_millis(8)),
                now
            ),
            Duration::from_millis(8)
        );
    }

    #[test]
    fn wayland_wake_fd_signals_and_drains_non_blocking() {
        let wake = WaylandWakeFd::new().expect("eventfd creation");
        assert!(!wake.drain());
        wake.wake();
        wake.wake();
        assert!(wake.drain());
        assert!(!wake.drain());
    }
}
