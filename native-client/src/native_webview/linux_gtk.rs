//! Linux Wayland + X11 Native Hardware-Composited Transparent Overlay Host.
//!
//! Uses a single native `gtk::Window` + `gtk::Overlay` (natively running on Wayland or X11
//! with zero `winit`/GTK event-loop conflicts):
//! - **Bottom layer**: `gtk::DrawingArea` presenting `WgpuCompositor`'s rendered BGRA8
//!   frames (aligned 1:1 with `cairo::Format::Rgb24` BGRX on little-endian x86_64/arm64, zero
//!   channel swizzle, opaque Pixman SIMD blit fastpath clipped to `#stage`).
//! - **Top layer**: ONE transparent `webkit2gtk::WebView` (`RGBA(0, 0, 0, 0)`) loading
//!   `http://127.0.0.1:<port>/native-shell.html?token=<tok>` with hardware acceleration
//!   enabled and persistent profile storage.
//!
//! Headless CLI modes (`--headless-gpu`, `--benchmark-frames`, `--screenshot`, `--agent-api`)
//! continue using pure `wgpu` offscreen rendering with zero GTK initialization and zero OS windows.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static AUTO_FORCED_WEBKIT_SHM: AtomicBool = AtomicBool::new(false);
static AUTO_DISABLED_WEBKIT_DMABUF_ATLAS: AtomicBool = AtomicBool::new(false);

/// Decide whether the Linux GTK3 transparent Game Window should default
/// `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` before `gtk::init()` / WebKitGTK startup.
///
/// On GTK3 Wayland (especially on fractional-DPI outputs where GTK3 renders at 2×
/// integer scale and backing buffers exceed glibc's 32 MiB `M_MMAP_THRESHOLD_MAX`),
/// WebKitGTK's default DMABuf `AcceleratedBackingStore` (`BufferGBM`) triggers repeated
/// full-window `gdk_cairo_draw_from_gl` GPU→CPU readbacks on the GTK main thread,
/// burning kernel page-fault overhead and GPU time while starving the Vulkan
/// `wl_subsurface` render loop.
///
/// Crucially, `WEBKIT_DISABLE_DMABUF_RENDERER=1` clears WebKitGTK's entire
/// `rendererBufferTransportMode()` and drops back to non-accelerated `BackingStoreCairo`,
/// which erases/flickers transparent `GtkOverlay` UI regions (top bar + sidebar) to the
/// dark backing canvas on partial repaints. By contrast, `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`
/// keeps `AcceleratedBackingStore` active with `RendererBufferTransportMode::SharedMemory`
/// (`BufferSHM`), eliminating both the `gdk_cairo_draw_from_gl` readback stall and the
/// `BackingStoreCairo` transparent-overlay flicker. Launcher / Studio windows
/// (`is_game_window == false`) are left untouched so WebGL2 in embedded World Studio keeps
/// full DMABuf acceleration.
#[inline]
pub(crate) fn should_force_webkit_shm_for_gtk_game_window(
    is_game_window: bool,
    existing_force_shm: Option<&str>,
    existing_disable_dmabuf: Option<&str>,
) -> bool {
    is_game_window
        && existing_force_shm.map(str::trim).is_none_or(str::is_empty)
        && existing_disable_dmabuf
            .map(str::trim)
            .is_none_or(str::is_empty)
}

/// Decide whether to pair `WEBKIT_DISABLE_DMABUF_ATLAS=1` when
/// `WEBKIT_DMABUF_RENDERER_FORCE_SHM` is active.
///
/// WebKitGTK 2.54+ (`SkiaPaintingEngine::shouldUseDMABufAtlasTextures()`) packs `>= 4`
/// distinct small raster images in the same layer into a DMA-BUF `SkiaImageAtlas` even
/// when `AcceleratedBackingStore` has been forced to `BufferSHM`. Under `BufferSHM`,
/// images packed into that DMA-BUF atlas render completely transparent/blank on both
/// NVIDIA and Intel Mesa (turning Orbit `<DmIcon>` job badges and other multi-icon TGUI
/// widgets into solid black squares). Setting `WEBKIT_DISABLE_DMABUF_ATLAS=1` keeps
/// `BufferSHM` and GPU Skia acceleration active while falling back to synchronous GL
/// texture uploads, and is a safe no-op on WebKitGTK < 2.54.
#[inline]
pub(crate) fn should_disable_webkit_dmabuf_atlas_for_shm(
    effective_force_shm: Option<&str>,
    existing_disable_atlas: Option<&str>,
) -> bool {
    let shm_active = effective_force_shm
        .map(str::trim)
        .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"));
    shm_active
        && existing_disable_atlas
            .map(str::trim)
            .is_none_or(str::is_empty)
}

/// Configure `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` (and paired `WEBKIT_DISABLE_DMABUF_ATLAS=1`)
/// for Linux GTK3 Game Windows before any background threads or GTK/WebKit initialization run.
/// Honors any explicit user override of `WEBKIT_DMABUF_RENDERER_FORCE_SHM`,
/// `WEBKIT_DISABLE_DMABUF_RENDERER`, or `WEBKIT_DISABLE_DMABUF_ATLAS`.
pub(crate) fn configure_linux_game_window_webkit_env(is_game_window: bool) {
    let mut effective_shm = std::env::var("WEBKIT_DMABUF_RENDERER_FORCE_SHM").ok();
    let existing_disable = std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").ok();
    if should_force_webkit_shm_for_gtk_game_window(
        is_game_window,
        effective_shm.as_deref(),
        existing_disable.as_deref(),
    ) {
        // SAFETY: Invoked once at the top of `DmrunApp::run` on the main thread before any
        // worker threads, tokio runtimes, or GTK/WebKit processes are spawned.
        unsafe {
            std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
        }
        AUTO_FORCED_WEBKIT_SHM.store(true, Ordering::Release);
        effective_shm = Some("1".to_string());
        tracing::info!(
            "Linux GTK3 Game Window: enabled WEBKIT_DMABUF_RENDERER_FORCE_SHM=1 to keep \
             AcceleratedBackingStore BufferSHM active without gdk_cairo_draw_from_gl readback \
             stalls or BackingStoreCairo transparent-overlay flicker (set \
             WEBKIT_DMABUF_RENDERER_FORCE_SHM=0 to override)"
        );
    }

    let existing_disable_atlas = std::env::var("WEBKIT_DISABLE_DMABUF_ATLAS").ok();
    if should_disable_webkit_dmabuf_atlas_for_shm(
        effective_shm.as_deref(),
        existing_disable_atlas.as_deref(),
    ) {
        // SAFETY: Same main-thread startup invariant before any worker threads or GTK/WebKit init.
        unsafe {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_ATLAS", "1");
        }
        AUTO_DISABLED_WEBKIT_DMABUF_ATLAS.store(true, Ordering::Release);
        tracing::info!(
            "Linux GTK3 Game Window: enabled WEBKIT_DISABLE_DMABUF_ATLAS=1 alongside \
             WEBKIT_DMABUF_RENDERER_FORCE_SHM so WebKitGTK 2.54+ SkiaImageAtlas does not \
             render multi-icon TGUI images transparent/blank (set WEBKIT_DISABLE_DMABUF_ATLAS=0 \
             to override)"
        );
    }
}

/// True when DMRun itself auto-set `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` for this Game Window
/// process (so spawned Launcher/Studio child processes can clear it and keep WebGL2 DMABuf).
#[inline]
pub(crate) fn auto_forced_webkit_shm() -> bool {
    AUTO_FORCED_WEBKIT_SHM.load(Ordering::Acquire)
}

/// True when DMRun itself auto-set `WEBKIT_DISABLE_DMABUF_ATLAS=1` for this process (so spawned
/// Launcher/Studio child processes can clear it alongside `WEBKIT_DMABUF_RENDERER_FORCE_SHM`).
#[inline]
pub(crate) fn auto_disabled_webkit_dmabuf_atlas() -> bool {
    AUTO_DISABLED_WEBKIT_DMABUF_ATLAS.load(Ordering::Acquire)
}

use gtk::prelude::*;
use webkit2gtk::{
    ContextMenuAction, ContextMenuExt, ContextMenuItemExt, HardwareAccelerationPolicy,
    HitTestResultExt, LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt,
    PolicyDecisionExt, PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt,
    SettingsExt, URIRequestExt, URIResponseExt, WebContext, WebProcessTerminationReason, WebView,
    WebViewExt, WebsiteDataManager,
};

use super::{
    NativeWebViewConfig, NativeWebViewEvent, StageViewportRect, WindowResizeEdge,
    default_user_data_dir,
};

/// GLib priority for `LinuxWakeSchedule::ImmediateIdle` (uncapped `vsync = false, max_fps = 0`).
///
/// MUST sit strictly BELOW `GTK_PRIORITY_RESIZE` (`110`) and `GDK_PRIORITY_REDRAW` (`120`) so
/// uncapped rendering NEVER starves GTK window resizing or WebKitGTK overlay repaints, while
/// staying ABOVE `G_PRIORITY_DEFAULT_IDLE` (`200`) so frame ticks stay responsive.
pub(crate) const WAYLAND_UNCAPPED_IDLE_PRIORITY: i32 = 130;

/// Explicit next-frame wakeup schedule requested by the tick callback when running
/// on the zero-copy Wayland `wl_subsurface` presenter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum LinuxWakeSchedule {
    /// Wait passively for the next Wayland `wl_surface.frame()` callback (VSync) or
    /// the 16 ms housekeeping fallback timer when occluded.
    #[default]
    VsyncOrFallback,
    /// Schedule a precise one-shot `glib::timeout_add_local_once` after this delay
    /// (for `max_fps` caps, unfocused 30 FPS throttling, or GPU backpressure retry).
    After(Duration),
    /// Schedule a one-shot idle at [`WAYLAND_UNCAPPED_IDLE_PRIORITY`] (`130`)
    /// for uncapped `vsync = false, max_fps = 0` without starving GTK resize/redraw or input.
    ImmediateIdle,
}

/// Convert a remaining frame-pacing duration into a GLib millisecond timeout rounded UP
/// (`ceil` to whole milliseconds, minimum 1 ms) so `glib::timeout_add_local_once` never
/// truncates e.g. `16.66 ms -> 16 ms` and triggers a wasted early wakeup before deadline.
#[inline]
pub(crate) fn compute_glib_timer_delay(remaining: Duration) -> Duration {
    let ms = remaining.as_micros().div_ceil(1_000).max(1);
    Duration::from_millis(ms.min(u64::MAX as u128) as u64)
}

/// Return value from a Linux GTK frame-clock tick callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinuxTickControl {
    /// Keep the GTK main loop running (`false` triggers graceful quit).
    pub keep_running: bool,
    /// Explicit opt-in for hosts that need timer callbacks between display
    /// ticks. The game presenter always leaves this off.
    pub wants_high_rate_poll: bool,
}

/// GDK animation time in the application's monotonic clock domain.
#[derive(Clone, Copy)]
pub(crate) struct LinuxFrameTiming {
    pub edge: Instant,
    pub refresh: Duration,
}

impl LinuxFrameTiming {
    fn new(now: Instant, clock_us: i64, frame_us: i64, refresh_us: i64) -> Self {
        let refresh = if (2_000..=50_000).contains(&refresh_us) {
            Duration::from_micros(refresh_us as u64)
        } else {
            Duration::from_secs_f64(1.0 / 60.0)
        };
        // Translate the difference only. Neither clock's epoch is portable.
        let delta = frame_us.saturating_sub(clock_us);
        let offset = Duration::from_micros(delta.unsigned_abs()).min(refresh);
        let edge = if delta >= 0 {
            now + offset
        } else {
            now - offset
        };
        Self { edge, refresh }
    }
}

// A 16 ms timer can fire just before a healthy 60 Hz tick. Wait for a
// missing clock, then service the window until the first returning tick.
fn fallback_due(last_vsync: Option<Instant>, now: Instant) -> bool {
    last_vsync.is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_millis(50))
}

struct FrameSlot {
    width: u32,
    height: u32,
    /// Persistent Cairo Rgb24 (little-endian BGRX8) surface updated in-place
    /// with zero per-frame `Vec::clone()` and zero per-draw `ImageSurface` recreation.
    surface: Option<gtk::cairo::ImageSurface>,
    stage_rect: Option<StageViewportRect>,
}

impl Default for FrameSlot {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            surface: None,
            stage_rect: None,
        }
    }
}

/// Resolve WebKitGTK `HardwareAccelerationPolicy` for the GTK3 2D UI shell.
///
/// Explicit `DMRUN_WEBKIT_HW_ACCEL=always|ondemand|never` overrides always take precedence.
/// When unset:
/// - **Transparent Game Window (`transparent == true`)**: defaults to `Always`. On WebKitGTK
///   2.54+, `Never` (`BackingStoreCairo`) drops non-damaged overlay tiles on a transparent
///   `WebView` inside a `GtkOverlay` whenever the bottom `DrawingArea` repaints, erasing the
///   right sidebar and top bar until hovered, and disables GPU compositing for in-game TGUI
///   windows. `Always` keeps the transparent overlay intact while `Priority::LOW` timer pacing,
///   `HitTestCache`, and disabled `backdrop-filter` keep hover/UI responsive.
/// - **Opaque Launcher / Embedded Studio (`transparent == false`)**: defaults to `OnDemand`.
///   Plain 2D HTML launcher views stay off unnecessary GPU DMABuf paths, while WebGL2 `<canvas>`
///   views (such as embedded World Studio) activate GPU WebGL2 on demand instead of falling back
///   to software `Canvas2D`.
pub(crate) fn resolve_webkit_hw_accel_policy(
    env_override: Option<&str>,
    transparent: bool,
) -> HardwareAccelerationPolicy {
    match env_override
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("always" | "1" | "true") => HardwareAccelerationPolicy::Always,
        Some("ondemand" | "on_demand" | "on-demand" | "auto") => {
            HardwareAccelerationPolicy::OnDemand
        }
        Some("never" | "0" | "false") => HardwareAccelerationPolicy::Never,
        _ if transparent => HardwareAccelerationPolicy::Always,
        _ => HardwareAccelerationPolicy::OnDemand,
    }
}

/// Standard FHS GStreamer 1.0 plugin directories scanned by `libgstreamer-1.0` when
/// `GST_PLUGIN_SYSTEM_PATH_1_0` / `GST_PLUGIN_SYSTEM_PATH` are unset.
///
/// NOTE: `/run/current-system/sw/lib/gstreamer-1.0` on NixOS is intentionally NOT included:
/// NixOS's `libgstreamer-1.0` only scans its own `/nix/store/...-gstreamer-*/lib/gstreamer-1.0`
/// prefix unless `GST_PLUGIN_SYSTEM_PATH_1_0` / `GST_PLUGIN_PATH_1_0` explicitly includes
/// external directories, and `/run/current-system/sw/lib/gstreamer-1.0` frequently contains
/// only a standalone plugin (e.g. `libgstpipewire.so`) without `libgstautodetect.so`.
const FHS_GSTREAMER_PLUGIN_DIRS: &[&str] = &[
    "/usr/lib/gstreamer-1.0",
    "/usr/lib64/gstreamer-1.0",
    "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
    "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
];

/// Required core audio-sink pipeline plugins that WebKitGTK 2.54+'s
/// `WebCore::MediaPlayerPrivateGStreamer::createAudioSink()` needs to construct an audio sink
/// without calling `abort()` (`SIGABRT`).
const REQUIRED_GST_AUDIO_PIPELINE_PLUGINS: &[&str] = &[
    "libgstautodetect.so",
    "libgstaudioconvert.so",
    "libgstaudioresample.so",
    "libgstvolume.so",
];

/// Concrete GStreamer audio output sink backends usable by `autoaudiosink`.
const GST_AUDIO_BACKEND_PLUGINS: &[&str] = &[
    "libgstpulseaudio.so",
    "libgstpipewire.so",
    "libgstalsa.so",
];

/// Resolve the directories `libgstreamer-1.0` actually scans for plugins, following
/// GStreamer's `gstregistry.c` environment variable precedence:
/// - `GST_PLUGIN_PATH_1_0` (falling back to `GST_PLUGIN_PATH` when unset) is always scanned.
/// - `GST_PLUGIN_SYSTEM_PATH_1_0` (falling back to `GST_PLUGIN_SYSTEM_PATH` when unset)
///   replaces the default system plugin dirs (an explicit empty value disables system scanning).
/// - Standard FHS system directories are only consulted when neither system-path variable is set.
pub(crate) fn gstreamer_plugin_search_dirs<F>(mut get_env: F) -> Vec<std::path::PathBuf>
where
    F: FnMut(&str) -> Option<std::ffi::OsString>,
{
    let mut dirs = Vec::new();
    let push_split = |dirs: &mut Vec<std::path::PathBuf>, raw: &std::ffi::OsStr| {
        if raw.is_empty() {
            return;
        }
        for dir in std::env::split_paths(raw) {
            if !dir.as_os_str().is_empty() {
                dirs.push(dir);
            }
        }
    };

    if let Some(raw) = get_env("GST_PLUGIN_PATH_1_0").or_else(|| get_env("GST_PLUGIN_PATH")) {
        push_split(&mut dirs, &raw);
    }

    if let Some(raw) =
        get_env("GST_PLUGIN_SYSTEM_PATH_1_0").or_else(|| get_env("GST_PLUGIN_SYSTEM_PATH"))
    {
        push_split(&mut dirs, &raw);
    } else {
        for std_dir in FHS_GSTREAMER_PLUGIN_DIRS {
            dirs.push(std::path::PathBuf::from(std_dir));
        }
    }

    dirs
}

/// Check whether `dirs` collectively contain the complete GStreamer audio sink pipeline
/// required by WebKitGTK 2.54+ (`autoaudiosink`, `audioconvert`, `audioresample`, `volume`,
/// plus at least one concrete backend sink).
pub(crate) fn has_gstreamer_audio_sink_in_dirs(dirs: &[std::path::PathBuf]) -> bool {
    let has_plugin = |lib: &str| dirs.iter().any(|dir| dir.join(lib).is_file());
    REQUIRED_GST_AUDIO_PIPELINE_PLUGINS
        .iter()
        .all(|lib| has_plugin(lib))
        && GST_AUDIO_BACKEND_PLUGINS.iter().any(|lib| has_plugin(lib))
}

/// Check whether a complete GStreamer audio sink pipeline (`autoaudiosink` + `audioconvert` +
/// `audioresample` + `volume` + at least one of `pulseaudio` / `pipewire` / `alsa`) is
/// discoverable by WebKitGTK on this host.
///
/// WebKitGTK 2.54+ calls `abort()` (`SIGABRT`) inside
/// `WebCore::MediaPlayerPrivateGStreamer::createAudioSink()` whenever an `<audio>` / `<video>`
/// element loads without a working GStreamer audio sink in GStreamer's actual plugin search
/// paths. Disabling WebKit's native `<audio>`/`<video>` backend when those plugins are absent
/// prevents the entire `WebKitWebProcess` from crashing on TGUI click sounds (e.g. `escape_menu`).
pub(crate) fn has_gstreamer_audio_sink() -> bool {
    let dirs = gstreamer_plugin_search_dirs(|key| std::env::var_os(key));
    has_gstreamer_audio_sink_in_dirs(&dirs)
}

/// Resolve whether WebKitGTK `HTMLMediaElement` (`<audio>` / `<video>`) should remain enabled,
/// honoring explicit `DMRUN_WEBKIT_ENABLE_MEDIA` overrides (`1`/`true`/`yes`/`on` or
/// `0`/`false`/`no`/`off`).
pub(crate) fn resolve_webkit_enable_media(env_override: Option<&str>, has_audio_sink: bool) -> bool {
    match env_override
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => has_audio_sink,
    }
}

/// Apply safe media settings to a WebKitGTK `WebView`, preventing `SIGABRT` inside
/// `MediaPlayerPrivateGStreamer::createAudioSink()` when GStreamer audio sinks are absent.
pub(crate) fn apply_webkit_safe_media_settings(webview: &WebView) {
    let env_override = std::env::var("DMRUN_WEBKIT_ENABLE_MEDIA").ok();
    let has_sink = has_gstreamer_audio_sink();
    if !resolve_webkit_enable_media(env_override.as_deref(), has_sink) {
        if let Some(settings) = WebViewExt::settings(webview) {
            settings.set_enable_media(false);
            if has_sink {
                tracing::info!(
                    "Disabled WebKitGTK HTMLMediaElement via DMRUN_WEBKIT_ENABLE_MEDIA override"
                );
            } else {
                tracing::warn!(
                    "Complete GStreamer audio sink plugins not found in GStreamer search paths; \
                     disabled WebKitGTK HTMLMediaElement to prevent SIGABRT in \
                     MediaPlayerPrivateGStreamer::createAudioSink \
                     (set DMRUN_WEBKIT_ENABLE_MEDIA=1 to override)"
                );
            }
        }
    }
}

/// Apply the resolved WebKitGTK `HardwareAccelerationPolicy` and WebGL/WebGL2 setting
/// to a `WebView`, respecting any `DMRUN_WEBKIT_HW_ACCEL` environment override.
pub fn apply_webkit_hw_accel_settings(webview: &WebView, transparent: bool) {
    if let Some(settings) = WebViewExt::settings(webview) {
        let hw_policy = resolve_webkit_hw_accel_policy(
            std::env::var("DMRUN_WEBKIT_HW_ACCEL").ok().as_deref(),
            transparent,
        );
        settings.set_enable_webgl(hw_policy != HardwareAccelerationPolicy::Never);
        settings.set_hardware_acceleration_policy(hw_policy);
    }
    apply_webkit_safe_media_settings(webview);
}

fn copy_bgra_rows(w: u32, h: u32, padded: u32, src: &[u8], stride: usize, dst: &mut [u8]) {
    let bytes = w as usize * 4;
    if bytes == 0 || stride < bytes || (padded as usize) < bytes {
        return;
    }
    for (from, to) in src
        .chunks_exact(padded as usize)
        .zip(dst.chunks_exact_mut(stride))
        .take(h as usize)
    {
        to[..bytes].copy_from_slice(&from[..bytes]);
    }
}

/// Single-pass RGBA8 -> Cairo Rgb24 (little-endian BGRX8) row copy handling arbitrary
/// GPU staging row padding (`src_padded_bpr`) and Cairo surface row stride (`dst_stride`).
///
/// Uses word-wide `u32` channel swaps in 4-pixel blocks so LLVM auto-vectorizes the copy
/// cleanly (AVX2/SSE/NEON) instead of scalar per-byte indexing on the GTK main thread.
#[inline]
pub(crate) fn copy_rgba_rows_to_bgra_stride(
    width: u32,
    height: u32,
    src_padded_bpr: u32,
    src_rgba: &[u8],
    dst_stride: usize,
    dst_bgra: &mut [u8],
) {
    let row_bytes = (width as usize).saturating_mul(4);
    let src_bpr = src_padded_bpr as usize;
    if row_bytes == 0 || height == 0 || src_bpr < row_bytes || dst_stride < row_bytes {
        return;
    }
    #[inline(always)]
    fn swizzle_rgba_to_bgra_le(px: u32) -> u32 {
        (px & 0xFF00_FF00) | ((px & 0x00FF_0000) >> 16) | ((px & 0x0000_00FF) << 16)
    }
    for y in 0..(height as usize) {
        let s0 = y * src_bpr;
        let d0 = y * dst_stride;
        if s0 + row_bytes > src_rgba.len() || d0 + row_bytes > dst_bgra.len() {
            break;
        }
        let srow = &src_rgba[s0..s0 + row_bytes];
        let drow = &mut dst_bgra[d0..d0 + row_bytes];
        let mut s16 = srow.chunks_exact(16);
        let mut d16 = drow.chunks_exact_mut(16);
        for (sc, dc) in (&mut s16).zip(&mut d16) {
            for k in 0..4 {
                let off = k * 4;
                let px = u32::from_le_bytes([sc[off], sc[off + 1], sc[off + 2], sc[off + 3]]);
                let out = swizzle_rgba_to_bgra_le(px).to_le_bytes();
                dc[off..off + 4].copy_from_slice(&out);
            }
        }
        for (sp, dp) in s16
            .remainder()
            .chunks_exact(4)
            .zip(d16.into_remainder().chunks_exact_mut(4))
        {
            let px = u32::from_le_bytes([sp[0], sp[1], sp[2], sp[3]]);
            dp.copy_from_slice(&swizzle_rgba_to_bgra_le(px).to_le_bytes());
        }
    }
}

#[inline]
fn copy_bgra_rows_to_stride(
    width: u32,
    height: u32,
    src_bgra: &[u8],
    dst_stride: usize,
    dst_bgra: &mut [u8],
) {
    let row_bytes = (width as usize).saturating_mul(4);
    if row_bytes == 0 || height == 0 || dst_stride < row_bytes {
        return;
    }
    for y in 0..(height as usize) {
        let s0 = y * row_bytes;
        let d0 = y * dst_stride;
        if s0 + row_bytes > src_bgra.len() || d0 + row_bytes > dst_bgra.len() {
            break;
        }
        dst_bgra[d0..d0 + row_bytes].copy_from_slice(&src_bgra[s0..s0 + row_bytes]);
    }
}

/// Convert a `StageViewportRect` into an integer GTK logical dirty rectangle `(x, y, w, h)`
/// for `gtk::DrawingArea::queue_draw_area`, honoring both exact fractional CSS coordinates
/// and any WebKitGTK viewport-to-GTK-allocation scale factor (e.g. `text-scaling-factor`).
#[inline]
pub(crate) fn stage_rect_to_gtk_area_for_allocation(
    stage_rect: StageViewportRect,
    fallback_scale: f64,
    alloc_w: f64,
    alloc_h: f64,
) -> Option<(i32, i32, i32, i32)> {
    let (lx, ly, lw, lh) =
        stage_rect.logical_rect_for_allocation(fallback_scale, alloc_w, alloc_h)?;
    let x = lx.floor().max(0.0) as i32;
    let y = ly.floor().max(0.0) as i32;
    let x2 = (lx + lw).ceil().max((x as f64) + 1.0) as i32;
    let y2 = (ly + lh).ceil().max((y as f64) + 1.0) as i32;
    let w = (x2 - x).max(1);
    let h = (y2 - y).max(1);
    Some((x, y, w, h))
}

#[cfg(test)]
#[inline]
pub(crate) fn stage_rect_to_gtk_area(
    stage_rect: StageViewportRect,
    fallback_scale: f64,
) -> Option<(i32, i32, i32, i32)> {
    stage_rect_to_gtk_area_for_allocation(stage_rect, fallback_scale, 0.0, 0.0)
}

/// Compute the bounding union of two GTK integer dirty rectangles `(x, y, w, h)`.
#[inline]
pub(crate) fn union_gtk_areas(
    a: (i32, i32, i32, i32),
    b: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let x0 = a.0.min(b.0);
    let y0 = a.1.min(b.1);
    let x1 = a.0.saturating_add(a.2).max(b.0.saturating_add(b.2));
    let y1 = a.1.saturating_add(a.3).max(b.1.saturating_add(b.3));
    (x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
}

#[inline]
fn queue_stage_redraw(canvas: &gtk::DrawingArea, stage_rect: Option<StageViewportRect>) {
    let scale = canvas.scale_factor().max(1) as f64;
    let alloc = canvas.allocation();
    if let Some((x, y, w, h)) = stage_rect.and_then(|r| {
        stage_rect_to_gtk_area_for_allocation(r, scale, alloc.width() as f64, alloc.height() as f64)
    }) {
        canvas.queue_draw_area(x, y, w, h);
    } else {
        canvas.queue_draw();
    }
}

fn ensure_writable_surface(
    frame: &mut FrameSlot,
    width: u32,
    height: u32,
) -> Option<&mut gtk::cairo::ImageSurface> {
    let needs_new = frame.width != width || frame.height != height || frame.surface.is_none();
    if needs_new {
        let surf = gtk::cairo::ImageSurface::create(
            gtk::cairo::Format::Rgb24,
            width as i32,
            height as i32,
        )
        .ok()?;
        frame.width = width;
        frame.height = height;
        frame.surface = Some(surf);
    }
    frame.surface.as_mut()
}

struct LinuxGtkInner {
    window: gtk::Window,
    overlay: gtk::Overlay,
    canvas: gtk::DrawingArea,
    webview: WebView,
    allowed_origin: Option<String>,
    frame: FrameSlot,
    wayland: Option<super::linux_wayland::WaylandSubsurfaceHost>,
    wayland_revealed: bool,
    pending_wayland_wake: LinuxWakeSchedule,
    events: VecDeque<NativeWebViewEvent>,
    visible: bool,
    ready: bool,
    close_requested: bool,
    quit_requested: bool,
    fullscreen: bool,
    maximized: bool,
    focused: bool,
    last_pointer_root: (i32, i32),
    last_input_time: u32,
}

/// Cloneable main-thread handle to the active Linux GTK + WebKitGTK overlay host.
#[derive(Clone)]
pub struct LinuxGtkHostHandle {
    inner: Rc<RefCell<LinuxGtkInner>>,
}

impl LinuxGtkHostHandle {
    /// Compatibility entry point for RGBA-only callers.
    pub fn present_rgba_mapped(&self, width: u32, height: u32, padded_bpr: u32, rgba: &[u8]) {
        self.present_mapped(width, height, padded_bpr, rgba, false);
    }

    /// Copy BGRA directly to Cairo RGB24 on little-endian hosts. Only adapters
    /// without a BGRA render target need the RGBA conversion path.
    pub fn present_mapped(
        &self,
        width: u32,
        height: u32,
        padded_bpr: u32,
        rgba: &[u8],
        bgra: bool,
    ) {
        let copy_rows = if bgra {
            copy_bgra_rows
        } else {
            copy_rgba_rows_to_bgra_stride
        };
        if width == 0 || height == 0 || (padded_bpr as usize) < (width as usize) * 4 {
            return;
        }
        let (canvas, stage_rect) = {
            let mut inner = self.inner.borrow_mut();
            if inner.wayland.is_some() {
                return;
            }
            let mut updated = false;
            if let Some(surface) = ensure_writable_surface(&mut inner.frame, width, height) {
                surface.flush();
                let stride = surface.stride() as usize;
                let wrote = if let Ok(mut dst) = surface.data() {
                    copy_rows(width, height, padded_bpr, rgba, stride, &mut dst);
                    true
                } else {
                    false
                };
                if wrote {
                    surface.mark_dirty();
                    updated = true;
                }
            }
            if !updated {
                // Fallback if Cairo still retained a transient reference to the old surface.
                if let Ok(mut surf) = gtk::cairo::ImageSurface::create(
                    gtk::cairo::Format::Rgb24,
                    width as i32,
                    height as i32,
                ) {
                    let stride = surf.stride() as usize;
                    let wrote = if let Ok(mut dst) = surf.data() {
                        copy_rows(width, height, padded_bpr, rgba, stride, &mut dst);
                        true
                    } else {
                        false
                    };
                    if wrote {
                        surf.mark_dirty();
                        inner.frame.width = width;
                        inner.frame.height = height;
                        inner.frame.surface = Some(surf);
                    }
                }
            }
            (inner.canvas.clone(), inner.frame.stage_rect)
        };
        queue_stage_redraw(&canvas, stage_rect);
    }

    /// Upload a tightly packed BGRA8 frame into the persistent Cairo Rgb24 surface
    /// and schedule a `#stage`-clipped repaint.
    pub fn present_bgra_frame(&self, width: u32, height: u32, bgra: Vec<u8>) {
        if width == 0 || height == 0 || bgra.len() < (width as usize * height as usize * 4) {
            return;
        }
        let (canvas, stage_rect) = {
            let mut inner = self.inner.borrow_mut();
            if inner.wayland.is_some() {
                return;
            }
            let mut updated = false;
            if let Some(surface) = ensure_writable_surface(&mut inner.frame, width, height) {
                surface.flush();
                let stride = surface.stride() as usize;
                let wrote = if let Ok(mut dst) = surface.data() {
                    copy_bgra_rows_to_stride(width, height, &bgra, stride, &mut dst);
                    true
                } else {
                    false
                };
                if wrote {
                    surface.mark_dirty();
                    updated = true;
                }
            }
            if !updated {
                if let Ok(surf) = gtk::cairo::ImageSurface::create_for_data(
                    bgra,
                    gtk::cairo::Format::Rgb24,
                    width as i32,
                    height as i32,
                    (width as i32) * 4,
                ) {
                    inner.frame.width = width;
                    inner.frame.height = height;
                    inner.frame.surface = Some(surf);
                }
            }
            (inner.canvas.clone(), inner.frame.stage_rect)
        };
        queue_stage_redraw(&canvas, stage_rect);
    }

    /// Update the `#stage` viewport rectangle reported by `native-shell.ts`.
    ///
    /// When transitioning between two known stage rectangles, invalidates only their bounding
    /// union via `queue_draw_area` so minor layout updates avoid unnecessarily dirtying the
    /// right `#side` sidebar overlay.
    pub fn set_stage_rect(&self, rect: Option<StageViewportRect>) {
        let (canvas, prev_rect, skip_redraw) = {
            let mut inner = self.inner.borrow_mut();
            if inner.frame.stage_rect == rect {
                return;
            }
            let prev = inner.frame.stage_rect;
            inner.frame.stage_rect = rect;
            // In Wayland subsurface mode before initial reveal, the canvas stays opaque `#101219`
            // until `set_wayland_revealed(true)` triggers the single cutout redraw.
            let skip_redraw = inner.wayland.is_some() && !inner.wayland_revealed;
            (inner.canvas.clone(), prev, skip_redraw)
        };
        if skip_redraw {
            return;
        }
        let scale = canvas.scale_factor().max(1) as f64;
        let alloc = canvas.allocation();
        let alloc_w = alloc.width() as f64;
        let alloc_h = alloc.height() as f64;
        if let (Some(old), Some(new)) = (prev_rect, rect) {
            if let (Some(a), Some(b)) = (
                stage_rect_to_gtk_area_for_allocation(old, scale, alloc_w, alloc_h),
                stage_rect_to_gtk_area_for_allocation(new, scale, alloc_w, alloc_h),
            ) {
                let (x, y, w, h) = union_gtk_areas(a, b);
                canvas.queue_draw_area(x, y, w, h);
                return;
            }
        }
        canvas.queue_draw();
    }

    /// Return `(wl_display*, child_wl_surface*)` when a zero-copy Wayland `wl_subsurface` is mounted.
    pub fn wayland_raw_handles(&self) -> Option<(NonNull<c_void>, NonNull<c_void>)> {
        let inner = self.inner.borrow();
        inner
            .wayland
            .as_ref()
            .filter(|wl| !wl.is_unmapped())
            .map(|wl| wl.raw_handles())
    }

    /// Return `true` when an active (non-unmapped) Wayland `wl_subsurface` is mounted.
    pub fn has_wayland_subsurface(&self) -> bool {
        self.inner
            .borrow()
            .wayland
            .as_ref()
            .is_some_and(|wl| !wl.is_unmapped())
    }

    /// Disable the Wayland subsurface at runtime (e.g. when Vulkan swapchain initialization
    /// fails) and fall back cleanly to the Cairo BGRA readback canvas.
    pub fn disable_wayland_subsurface(&self) {
        let canvas = {
            let mut inner = self.inner.borrow_mut();
            if let Some(mut wl) = inner.wayland.take() {
                wl.teardown();
            }
            inner.wayland_revealed = false;
            inner.pending_wayland_wake = LinuxWakeSchedule::VsyncOrFallback;
            inner.canvas.clone()
        };
        canvas.queue_draw();
    }

    /// Tear down the Wayland subsurface cleanly in strict protocol order.
    ///
    /// Caller MUST drop `wgpu::Surface<'static>` BEFORE invoking this method.
    pub fn teardown_wayland_subsurface(&self) {
        let mut inner = self.inner.borrow_mut();
        if let Some(mut wl) = inner.wayland.take() {
            wl.teardown();
        }
        inner.wayland_revealed = false;
        inner.pending_wayland_wake = LinuxWakeSchedule::VsyncOrFallback;
    }

    /// Return the effective display scale factor (`wp_fractional_scale_v1` `preferred_scale / 120`
    /// when Wayland subsurface + `wp_viewporter` are active, otherwise GTK integer `scale_factor`).
    pub fn wayland_effective_scale(&self) -> f64 {
        let inner = self.inner.borrow();
        let gtk_scale = inner.window.scale_factor().max(1) as f64;
        inner
            .wayland
            .as_ref()
            .map_or(gtk_scale, |wl| wl.effective_scale(gtk_scale))
    }

    /// Return `true` when the active Wayland subsurface has `wp_viewporter` bound.
    pub fn has_wayland_viewport(&self) -> bool {
        self.inner
            .borrow()
            .wayland
            .as_ref()
            .is_some_and(|wl| !wl.is_unmapped() && wl.has_viewport())
    }

    /// Return the compositor's fractional scale numerator (in 1/120ths) if advertised.
    pub fn wayland_preferred_scale_120(&self) -> Option<u32> {
        self.inner
            .borrow()
            .wayland
            .as_ref()
            .filter(|wl| !wl.is_unmapped())
            .and_then(|wl| wl.preferred_scale_120())
    }

    /// Detach the Wayland subsurface's private `wl_event_queue` and child-surface handles
    /// into a `Send` [`super::linux_wayland::WaylandRenderClock`] for the dedicated Wayland
    /// Vulkan render thread.
    pub(crate) fn take_wayland_render_clock(
        &self,
        wake: std::sync::Arc<super::linux_wayland::WaylandWakeFd>,
    ) -> Option<super::linux_wayland::WaylandRenderClock> {
        let mut inner = self.inner.borrow_mut();
        inner.wayland.as_mut()?.take_render_clock(wake)
    }

    /// Return `true` once the Wayland subsurface's event queue has been moved to the dedicated
    /// Vulkan render thread.
    pub(crate) fn is_wayland_render_clock_detached(&self) -> bool {
        self.inner
            .borrow()
            .wayland
            .as_ref()
            .is_some_and(|wl| wl.is_render_clock_detached())
    }

    /// Synchronize ONLY `wl_subsurface.set_position(sub_x, sub_y)` on the parent GTK thread
    /// (paired with `wp_viewport.set_destination` on the dedicated Wayland render thread).
    pub(crate) fn sync_wayland_subsurface_position(&self, sub_x: i32, sub_y: i32) {
        let (pos_changed, canvas) = {
            let mut inner = self.inner.borrow_mut();
            if let Some(gdk_win) = inner.window.window() {
                gdk_win.set_opaque_region(None);
            }
            let Some(wl) = inner.wayland.as_mut() else {
                return;
            };
            if wl.is_unmapped() {
                return;
            }
            let pos_changed = wl.sync_subsurface_position_only(sub_x, sub_y);
            (pos_changed, inner.canvas.clone())
        };
        if pos_changed {
            // Wayland `wl_subsurface.set_position` is double-buffered on the parent GTK surface;
            // queue a 1x1 damage rect if no cutout draw was already scheduled so GDK commits promptly.
            canvas.queue_draw_area(0, 0, 1, 1);
        }
    }

    /// Synchronize the Wayland subsurface's `wl_subsurface` position and `wp_viewport`
    /// destination to the tight logical map rect `(sub_x, sub_y, sub_w, sub_h)` and return
    /// the target physical swapchain dimensions `(width, height)`.
    pub fn sync_wayland_subsurface_rect(
        &self,
        sub_x: i32,
        sub_y: i32,
        sub_w: i32,
        sub_h: i32,
    ) -> Option<(u32, u32)> {
        let (buf, pos_changed, canvas) = {
            let mut inner = self.inner.borrow_mut();
            let gtk_scale = inner.window.scale_factor().max(1);
            if let Some(gdk_win) = inner.window.window() {
                gdk_win.set_opaque_region(None);
            }
            let wl = inner.wayland.as_mut()?;
            if wl.is_unmapped() {
                return None;
            }
            let (buf, pos_changed) = wl.sync_subsurface_rect(sub_x, sub_y, sub_w, sub_h, gtk_scale);
            (buf, pos_changed, inner.canvas.clone())
        };
        if pos_changed {
            // Wayland `wl_subsurface.set_position` is double-buffered on the parent GTK surface;
            // queue a tiny redraw if no cutout draw was already scheduled so GDK commits promptly.
            canvas.queue_draw_area(0, 0, 1, 1);
        }
        Some(buf)
    }

    /// Synchronize the Wayland subsurface's `wp_viewport` destination (or fallback buffer scale)
    /// to the current GTK window allocation and return the exact physical swapchain `(width, height)`.
    pub fn sync_wayland_geometry(&self) -> Option<(u32, u32)> {
        let mut inner = self.inner.borrow_mut();
        let alloc = inner.window.allocation();
        let lw = alloc.width().max(1);
        let lh = alloc.height().max(1);
        let gtk_scale = inner.window.scale_factor().max(1);
        if let Some(gdk_win) = inner.window.window() {
            gdk_win.set_opaque_region(None);
        }
        let wl = inner.wayland.as_mut()?;
        if wl.is_unmapped() {
            return None;
        }
        Some(wl.sync_geometry(lw, lh, gtk_scale))
    }

    /// Arm a `wl_surface.frame()` callback on the Wayland subsurface (no commit; paired with `frame.present()`).
    pub fn request_wayland_frame_callback(&self) {
        if let Some(wl) = self.inner.borrow_mut().wayland.as_mut() {
            wl.request_frame_callback();
        }
    }

    /// Arm `wl_surface.frame()`, commit the subsurface with no new buffer, and flush
    /// (for static-frame skipping with 0% GPU).
    pub fn commit_wayland_frame_heartbeat(&self) {
        if let Some(wl) = self.inner.borrow_mut().wayland.as_mut() {
            wl.commit_bare_frame_callback();
        }
    }

    /// Flush outgoing requests queued on the Wayland subsurface connection.
    pub fn flush_wayland(&self) {
        if let Some(wl) = self.inner.borrow().wayland.as_ref() {
            wl.flush();
        }
    }

    /// Return `true` while a `wl_surface.frame()` callback is pending compositor delivery.
    pub fn is_wayland_frame_callback_pending(&self) -> bool {
        self.inner
            .borrow()
            .wayland
            .as_ref()
            .is_some_and(|wl| wl.is_frame_callback_pending())
    }

    /// Mark whether the first Wayland Vulkan frame has been presented and the `#stage` cutout
    /// may now be punched through GTK's opaque `#101219` backing canvas.
    pub fn set_wayland_revealed(&self, revealed: bool) {
        let redraw_target = {
            let mut inner = self.inner.borrow_mut();
            if inner.wayland_revealed == revealed {
                None
            } else {
                inner.wayland_revealed = revealed;
                Some((inner.canvas.clone(), inner.frame.stage_rect))
            }
        };
        if let Some((canvas, stage_rect)) = redraw_target {
            if revealed {
                queue_stage_redraw(&canvas, stage_rect);
            } else {
                canvas.queue_draw();
            }
        }
    }

    pub(crate) fn set_wayland_wake(&self, schedule: LinuxWakeSchedule) {
        self.inner.borrow_mut().pending_wayland_wake = schedule;
    }

    pub(crate) fn take_wayland_wake(&self) -> LinuxWakeSchedule {
        std::mem::take(&mut self.inner.borrow_mut().pending_wayland_wake)
    }

    fn attach_wayland_source<F>(&self, on_dispatch: F) -> bool
    where
        F: FnMut() -> bool + 'static,
    {
        let mut inner = self.inner.borrow_mut();
        if let Some(wl) = inner.wayland.as_mut() {
            if !wl.is_unmapped() {
                wl.attach_glib_source(on_dispatch);
                return true;
            }
        }
        false
    }

    fn dispatch_wayland_pending(
        &self,
        now: Instant,
    ) -> (super::linux_wayland::WaylandDispatchEvents, Duration) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else {
            return (
                super::linux_wayland::WaylandDispatchEvents::default(),
                Duration::from_secs_f64(1.0 / 60.0),
            );
        };
        if let Some(wl) = inner.wayland.as_mut() {
            wl.dispatch_pending(now)
        } else {
            (
                super::linux_wayland::WaylandDispatchEvents::default(),
                Duration::from_secs_f64(1.0 / 60.0),
            )
        }
    }

    /// Return `(logical_width, logical_height, gtk_integer_scale)` of the GTK window allocation.
    pub fn window_logical_size_and_scale(&self) -> (i32, i32, i32) {
        let win = self.inner.borrow().window.clone();
        let alloc = win.allocation();
        (
            alloc.width().max(1),
            alloc.height().max(1),
            win.scale_factor().max(1),
        )
    }

    /// Navigate the transparent top WebView to `url`.
    pub fn navigate(&self, url: &str) {
        let wv = {
            let mut inner = self.inner.borrow_mut();
            if inner.allowed_origin.is_none() {
                inner.allowed_origin = extract_loopback_origin(url);
            }
            inner.webview.clone()
        };
        wv.load_uri(url);
    }

    /// Load inline HTML directly into the WebView (for diagnostics or offline fallback).
    pub fn navigate_html(&self, html: &str, base_uri: Option<&str>) {
        let wv = self.inner.borrow().webview.clone();
        wv.load_html(html, base_uri);
    }

    /// Execute JavaScript inside the transparent WebView main frame.
    pub fn eval_js(&self, script: &str) {
        let wv = self.inner.borrow().webview.clone();
        wv.evaluate_javascript(script, None, None, gtk::gio::Cancellable::NONE, |_| {});
    }

    /// Toggle WebView overlay visibility (`false` in Launcher mode, `true` in In-Game mode).
    /// When hidden, overlay pass-through is enabled so pointer input reaches the bottom canvas.
    pub fn set_visible(&self, visible: bool) {
        let (overlay, wv) = {
            let mut inner = self.inner.borrow_mut();
            inner.visible = visible;
            (inner.overlay.clone(), inner.webview.clone())
        };
        wv.set_visible(visible);
        overlay.set_overlay_pass_through(&wv, !visible);
        if visible {
            wv.grab_focus();
        }
    }

    pub fn is_visible(&self) -> bool {
        self.inner.borrow().visible
    }

    pub fn is_ready(&self) -> bool {
        self.inner.borrow().ready
    }

    pub fn set_title(&self, title: &str) {
        self.inner.borrow().window.set_title(title);
    }

    pub fn set_fullscreen(&self, fullscreen: bool) {
        let win = {
            let mut inner = self.inner.borrow_mut();
            inner.fullscreen = fullscreen;
            inner.window.clone()
        };
        if fullscreen {
            win.fullscreen();
        } else {
            win.unfullscreen();
        }
    }

    pub fn is_fullscreen(&self) -> bool {
        self.inner.borrow().fullscreen
    }

    pub fn is_maximized(&self) -> bool {
        self.inner.borrow().maximized
    }

    pub fn is_focused(&self) -> bool {
        self.inner.borrow().focused
    }

    pub fn minimize(&self) {
        self.inner.borrow().window.iconify();
    }

    pub fn toggle_maximize(&self) {
        let win = self.inner.borrow().window.clone();
        if win.is_maximized() {
            win.unmaximize();
        } else {
            win.maximize();
        }
    }

    fn resolve_pointer_root_and_time(&self) -> (i32, i32, u32) {
        let (last_pos, last_time) = {
            let inner = self.inner.borrow();
            (inner.last_pointer_root, inner.last_input_time)
        };
        let time = {
            let t = gtk::current_event_time();
            if t != 0 { t } else { last_time }
        };
        if let Some(pos) = gtk::gdk::Display::default()
            .and_then(|d| d.default_seat())
            .and_then(|s| s.pointer())
            .map(|p| {
                let (_, x, y) = p.position();
                (x, y)
            })
        {
            return (pos.0, pos.1, time);
        }
        (last_pos.0, last_pos.1, time)
    }

    pub fn begin_drag(&self) {
        let win = self.inner.borrow().window.clone();
        let (rx, ry, time) = self.resolve_pointer_root_and_time();
        win.begin_move_drag(1, rx, ry, time);
    }

    pub fn begin_resize(&self, edge: WindowResizeEdge) {
        let win = self.inner.borrow().window.clone();
        let gdk_edge = match edge {
            WindowResizeEdge::North => gtk::gdk::WindowEdge::North,
            WindowResizeEdge::South => gtk::gdk::WindowEdge::South,
            WindowResizeEdge::East => gtk::gdk::WindowEdge::East,
            WindowResizeEdge::West => gtk::gdk::WindowEdge::West,
            WindowResizeEdge::NorthEast => gtk::gdk::WindowEdge::NorthEast,
            WindowResizeEdge::NorthWest => gtk::gdk::WindowEdge::NorthWest,
            WindowResizeEdge::SouthEast => gtk::gdk::WindowEdge::SouthEast,
            WindowResizeEdge::SouthWest => gtk::gdk::WindowEdge::SouthWest,
        };
        let (rx, ry, time) = self.resolve_pointer_root_and_time();
        win.begin_resize_drag(gdk_edge, 1, rx, ry, time);
    }

    /// Return `(physical_width, physical_height, scale_factor)` of the GTK window.
    pub fn window_size(&self) -> (u32, u32, f64) {
        let inner = self.inner.borrow();
        let alloc = inner.window.allocation();
        let lw = alloc.width().max(1);
        let lh = alloc.height().max(1);
        let gtk_scale = inner.window.scale_factor().max(1);
        if let Some(wl) = inner.wayland.as_ref().filter(|wl| !wl.is_unmapped()) {
            let eff_scale = wl.effective_scale(gtk_scale as f64);
            let (bw, bh) = super::linux_wayland::compute_wayland_buffer_size(
                lw,
                lh,
                wl.preferred_scale_120(),
                wl.has_viewport(),
                gtk_scale,
            );
            return (bw.max(1), bh.max(1), eff_scale);
        }
        let scale = gtk_scale as f64;
        let w = ((lw as f64) * scale).round() as u32;
        let h = ((lh as f64) * scale).round() as u32;
        (w.max(1), h.max(1), scale)
    }

    pub fn take_close_request(&self) -> bool {
        std::mem::take(&mut self.inner.borrow_mut().close_requested)
    }

    /// Drain pending WebView lifecycle events.
    pub fn poll_events(&self) -> Vec<NativeWebViewEvent> {
        self.inner.borrow_mut().events.drain(..).collect()
    }

    /// Request graceful exit of the GTK main loop.
    pub fn request_quit(&self) {
        let win = {
            let mut inner = self.inner.borrow_mut();
            inner.quit_requested = true;
            inner.window.clone()
        };
        win.hide();
        gtk::main_quit();
    }

    pub fn is_quit_requested(&self) -> bool {
        self.inner.borrow().quit_requested
    }
}

/// Interactive Linux desktop host combining a bottom GPU-rendered map canvas and
/// a top transparent `webkit2gtk::WebView` inside a single `gtk::Overlay`.
pub struct LinuxGtkOverlayHost {
    handle: LinuxGtkHostHandle,
}

impl LinuxGtkOverlayHost {
    /// Initialize GTK3 and construct the native Wayland/X11 transparent overlay window.
    pub fn new(title: &str, config: NativeWebViewConfig) -> Result<Self, String> {
        gtk::init().map_err(|e| format!("GTK3 initialization failed: {e}"))?;

        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title(title);
        // Custom frameless titlebar rendered inside the unified WebView (works on Wayland & X11).
        window.set_decorated(false);
        window.set_resizable(true);
        let scale_init = config.scale_factor.max(1.0);
        let logical_w = ((config.width as f64) / scale_init).round().max(320.0) as i32;
        let logical_h = ((config.height as f64) / scale_init).round().max(240.0) as i32;
        window.set_default_size(logical_w, logical_h);

        // Request an RGBA visual only in transparent Game Window overlay mode;
        // Launcher mode is 100% opaque and skips GTK3 alpha-overlay compositing.
        if config.transparent {
            if let Some(screen) = gtk::prelude::GtkWindowExt::screen(&window) {
                if let Some(visual) = screen.rgba_visual() {
                    window.set_visual(Some(&visual));
                }
            }
            window.set_app_paintable(true);
        }

        let overlay = gtk::Overlay::new();
        let canvas = gtk::DrawingArea::new();
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        if config.transparent {
            overlay.add(&canvas);
        }

        // Persistent WebKitGTK data/cache directories under ~/.local/share/dmrun-client/webkit/
        let base_dir = config
            .user_data_dir
            .clone()
            .unwrap_or_else(|| default_user_data_dir("webkit"));
        let data_dir = base_dir.join("data");
        let cache_dir = base_dir.join("cache");
        let _ = std::fs::create_dir_all(&data_dir);
        let _ = std::fs::create_dir_all(&cache_dir);

        let data_mgr = WebsiteDataManager::builder()
            .base_data_directory(data_dir.to_string_lossy().as_ref())
            .base_cache_directory(cache_dir.to_string_lossy().as_ref())
            .build();
        let web_context = WebContext::with_website_data_manager(&data_mgr);
        let webview = WebView::with_context(&web_context);
        webview.set_hexpand(true);
        webview.set_vexpand(true);

        if config.transparent {
            // True per-pixel transparent background over the bottom wgpu canvas!
            webview.set_background_color(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
        } else {
            // Opaque dark slate background matching launcher theme (zero GTK3 alpha compositing).
            webview.set_background_color(&gtk::gdk::RGBA::new(0.063, 0.071, 0.098, 1.0));
        }

        if let Some(settings) = WebViewExt::settings(&webview) {
            settings.set_enable_javascript(true);
            settings.set_enable_javascript_markup(true);
            settings.set_enable_developer_extras(config.enable_devtools);
            settings.set_media_playback_requires_user_gesture(false);
            settings.set_enable_back_forward_navigation_gestures(false);
            if config.enable_devtools {
                settings.set_enable_write_console_messages_to_stdout(true);
            }
        }
        apply_webkit_hw_accel_settings(&webview, config.transparent);
        harden_webkit_webview(&webview, config.enable_devtools);

        if config.transparent {
            overlay.add_overlay(&webview);
            overlay.set_overlay_pass_through(&webview, !config.initial_visible);
            window.add(&overlay);
        } else {
            window.add(&webview);
        }

        let allowed_origin = config
            .initial_url
            .as_deref()
            .and_then(extract_loopback_origin);
        let inner = Rc::new(RefCell::new(LinuxGtkInner {
            window: window.clone(),
            overlay: overlay.clone(),
            canvas: canvas.clone(),
            webview: webview.clone(),
            allowed_origin,
            frame: FrameSlot::default(),
            wayland: None,
            wayland_revealed: false,
            pending_wayland_wake: LinuxWakeSchedule::VsyncOrFallback,
            events: VecDeque::from([NativeWebViewEvent::Ready]),
            visible: config.initial_visible,
            ready: true,
            close_requested: false,
            quit_requested: false,
            fullscreen: false,
            maximized: false,
            focused: false,
            last_pointer_root: (0, 0),
            last_input_time: 0,
        }));

        // Bottom layer draw handler:
        // - Zero-copy Wayland wl_subsurface mode: opaque `#101219` outside `#stage`, exact
        //   `Operator::Clear` cutout over `#stage` once revealed (zero per-frame redraws!).
        // - X11 / Cairo fallback mode: zero-clone Cairo blit from the persistent Rgb24 surface.
        let inner_draw = Rc::clone(&inner);
        canvas.connect_draw(move |widget, cr| {
            let _ = cr.save();
            let alloc = widget.allocation();
            let scale = widget.scale_factor().max(1) as f64;
            let guard = inner_draw.borrow();

            if guard.wayland.is_some() {
                cr.set_operator(gtk::cairo::Operator::Source);
                cr.set_source_rgba(0.063, 0.071, 0.098, 1.0);
                let _ = cr.paint();

                if guard.wayland_revealed {
                    if let Some((cx, cy, cw, ch)) = guard
                        .frame
                        .stage_rect
                        .and_then(|r| {
                            r.logical_rect_for_allocation(
                                scale,
                                alloc.width() as f64,
                                alloc.height() as f64,
                            )
                        })
                        .and_then(|(lx, ly, lw, lh)| {
                            super::linux_wayland::snap_wayland_cutout_logical(lx, ly, lw, lh)
                        })
                    {
                        let clip_intersects = cr
                            .clip_extents()
                            .map(|(x0, y0, x1, y1)| {
                                x1 > cx && x0 < cx + cw && y1 > cy && y0 < cy + ch
                            })
                            .unwrap_or(true);
                        if clip_intersects {
                            cr.set_antialias(gtk::cairo::Antialias::None);
                            cr.set_operator(gtk::cairo::Operator::Clear);
                            cr.rectangle(cx, cy, cw, ch);
                            let _ = cr.fill();
                        }
                    }
                }
                let _ = cr.restore();
                return gtk::glib::Propagation::Proceed;
            }

            let fw = guard.frame.width;
            let fh = guard.frame.height;
            let (dst_x, dst_y, dst_w, dst_h) = guard
                .frame
                .stage_rect
                .and_then(|r| {
                    r.logical_rect_for_allocation(
                        scale,
                        alloc.width() as f64,
                        alloc.height() as f64,
                    )
                })
                .unwrap_or_else(|| {
                    (
                        0.0,
                        0.0,
                        alloc.width().max(1) as f64,
                        alloc.height().max(1) as f64,
                    )
                });

            let clip_covered_by_stage = guard.frame.surface.is_some()
                && fw > 0
                && fh > 0
                && cr
                    .clip_extents()
                    .map(|(cx0, cy0, cx1, cy1)| {
                        cx0 >= dst_x - 0.5
                            && cy0 >= dst_y - 0.5
                            && cx1 <= dst_x + dst_w + 0.5
                            && cy1 <= dst_y + dst_h + 0.5
                    })
                    .unwrap_or(false);

            cr.set_operator(gtk::cairo::Operator::Source);
            if !clip_covered_by_stage {
                // Match warm slate dark background `#101219` outside `#stage` / before first frame.
                cr.set_source_rgb(0.063, 0.071, 0.098);
                let _ = cr.paint();
            }

            if let Some(surface) = guard.frame.surface.as_ref() {
                if fw > 0 && fh > 0 {
                    let _ = cr.save();
                    cr.rectangle(dst_x, dst_y, dst_w, dst_h);
                    cr.clip();
                    cr.translate(dst_x, dst_y);
                    cr.scale(dst_w / (fw as f64), dst_h / (fh as f64));
                    let _ = cr.set_source_surface(surface, 0.0, 0.0);
                    cr.source().set_filter(gtk::cairo::Filter::Nearest);
                    let _ = cr.paint();
                    let _ = cr.restore();
                }
            }
            let _ = cr.restore();
            gtk::glib::Propagation::Proceed
        });

        let inner_load = Rc::clone(&inner);
        webview.connect_load_changed(move |_wv, ev| {
            if ev == LoadEvent::Finished {
                inner_load
                    .borrow_mut()
                    .events
                    .push_back(NativeWebViewEvent::NavigationCompleted { ok: true });
            }
        });

        let inner_ptr = Rc::clone(&inner);
        webview.connect_motion_notify_event(move |_wv, ev| {
            let (rx, ry) = ev.root();
            let mut guard = inner_ptr.borrow_mut();
            guard.last_pointer_root = (rx.round() as i32, ry.round() as i32);
            guard.last_input_time = ev.time();
            gtk::glib::Propagation::Proceed
        });

        // Block new-window popups, any non-loopback navigation (main frame or subframe), and any
        // cross-port main-frame navigation while allowing cross-port loopback subframes such as
        // World Studio's split-pane Live Mapping preview (`http://127.0.0.1:<live_port>`).
        let inner_policy = Rc::clone(&inner);
        webview.connect_decide_policy(move |_wv, decision, decision_type| match decision_type {
            PolicyDecisionType::NewWindowAction => {
                decision.ignore();
                true
            }
            PolicyDecisionType::NavigationAction => {
                if let Some(nav) = decision.dynamic_cast_ref::<NavigationPolicyDecision>() {
                    if let Some(mut action) = nav.navigation_action() {
                        let uri = action
                            .request()
                            .and_then(|req| req.uri())
                            .map(|u| u.to_string());
                        let frame_name = action.frame_name().map(|f| f.to_string());
                        if let Some(uri) = uri {
                            let allowed_origin = inner_policy.borrow().allowed_origin.clone();
                            // If WebKit reports an explicit target frame name, apply the
                            // frame-aware check directly. When `frame_name` is `None`, WebKitGTK
                            // 4.1 cannot distinguish `<iframe src=...>` loads from main-frame
                            // navigations at `NavigationAction` time (both have `frame_name ==
                            // None`), so block all non-loopback URIs immediately here and enforce
                            // exact main-frame origin matching in `PolicyDecisionType::Response`
                            // via `is_main_frame_main_resource()`.
                            let allowed = if frame_name.is_some() {
                                is_allowed_navigation_uri_for_frame(
                                    &uri,
                                    allowed_origin.as_deref(),
                                    frame_name.as_deref(),
                                )
                            } else {
                                is_allowed_subframe_navigation_uri(&uri)
                            };
                            if !allowed {
                                tracing::warn!("Blocked non-loopback WebKitGTK navigation: {uri}");
                                decision.ignore();
                                return true;
                            }
                        }
                    }
                }
                false
            }
            PolicyDecisionType::Response => {
                if let Some(resp) = decision.dynamic_cast_ref::<ResponsePolicyDecision>() {
                    let is_main_frame = resp.is_main_frame_main_resource();
                    let allowed_origin = inner_policy.borrow().allowed_origin.clone();
                    let req_uri = resp
                        .request()
                        .and_then(|req| req.uri())
                        .map(|u| u.to_string());
                    let resp_uri = resp.response().and_then(|r| r.uri()).map(|u| u.to_string());
                    for uri in req_uri.into_iter().chain(resp_uri) {
                        if !is_allowed_response_uri(&uri, allowed_origin.as_deref(), is_main_frame)
                        {
                            tracing::warn!(
                                "Blocked disallowed WebKitGTK {} response: {uri}",
                                if is_main_frame {
                                    "main-frame"
                                } else {
                                    "subframe"
                                }
                            );
                            decision.ignore();
                            return true;
                        }
                    }
                }
                false
            }
            _ => false,
        });

        let inner_fail = Rc::clone(&inner);
        webview.connect_load_failed(move |_wv, _ev, failing_uri, _err| {
            let allowed_origin = inner_fail.borrow().allowed_origin.clone();
            if !is_allowed_navigation_uri(failing_uri, allowed_origin.as_deref()) {
                tracing::warn!(
                    "Suppressed WebKitGTK error page for disallowed main-frame URI: {failing_uri}"
                );
                return true;
            }
            false
        });

        // Auto-recover if WebKitWebProcess crashes (e.g. driver / GStreamer / OOM) so the
        // game window never stays permanently frozen on a dead UI overlay.
        let inner_term = Rc::clone(&inner);
        let recovery_url = config.initial_url.clone();
        let crash_times: Rc<RefCell<VecDeque<Instant>>> = Rc::new(RefCell::new(VecDeque::new()));
        webview.connect_web_process_terminated(move |wv, reason| {
            let label = match reason {
                WebProcessTerminationReason::Crashed => "crashed",
                WebProcessTerminationReason::ExceededMemoryLimit => "exceeded_memory_limit",
                WebProcessTerminationReason::TerminatedByApi => "terminated_by_api",
                _ => "unknown",
            };
            tracing::error!("WebKitGTK WebProcess terminated (reason={label})");
            inner_term
                .borrow_mut()
                .events
                .push_back(NativeWebViewEvent::Error(format!(
                    "WebKitWebProcess terminated ({label}); reloading UI overlay"
                )));
            if matches!(reason, WebProcessTerminationReason::TerminatedByApi) {
                return;
            }
            let now = Instant::now();
            let mut times = crash_times.borrow_mut();
            while times
                .front()
                .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(60))
            {
                times.pop_front();
            }
            if times.len() >= 6 {
                tracing::error!(
                    "WebKitGTK WebProcess crashed {} times within 60s; pausing auto-reload",
                    times.len()
                );
                return;
            }
            times.push_back(now);
            let delay_ms = (250u64 * times.len() as u64).min(1500);
            drop(times);

            let wv_clone = wv.clone();
            let url_clone = recovery_url.clone().or_else(|| wv.uri().map(|u| u.to_string()));
            gtk::glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
                if let Some(url) = url_clone {
                    tracing::warn!("Auto-reloading WebKitGTK overlay UI after crash: {url}");
                    wv_clone.load_uri(&url);
                } else {
                    wv_clone.reload();
                }
            });
        });

        let inner_btn = Rc::clone(&inner);
        webview.connect_button_press_event(move |_wv, ev| {
            if matches!(ev.button(), 8 | 9) {
                return gtk::glib::Propagation::Stop;
            }
            let (rx, ry) = ev.root();
            let mut guard = inner_btn.borrow_mut();
            guard.last_pointer_root = (rx.round() as i32, ry.round() as i32);
            guard.last_input_time = ev.time();
            gtk::glib::Propagation::Proceed
        });

        let inner_state = Rc::clone(&inner);
        window.connect_window_state_event(move |_win, ev| {
            let state = ev.new_window_state();
            let maximized = state.contains(gtk::gdk::WindowState::MAXIMIZED);
            let fullscreen = state.contains(gtk::gdk::WindowState::FULLSCREEN);
            let mut guard = inner_state.borrow_mut();
            if guard.maximized != maximized || guard.fullscreen != fullscreen {
                guard.maximized = maximized;
                guard.fullscreen = fullscreen;
                let focused = guard.focused;
                guard
                    .events
                    .push_back(NativeWebViewEvent::WindowStateChanged {
                        maximized,
                        fullscreen,
                        focused,
                    });
            }
            gtk::glib::Propagation::Proceed
        });

        let inner_fi = Rc::clone(&inner);
        window.connect_focus_in_event(move |_win, _| {
            let mut guard = inner_fi.borrow_mut();
            if !guard.focused {
                guard.focused = true;
                let (maximized, fullscreen) = (guard.maximized, guard.fullscreen);
                guard
                    .events
                    .push_back(NativeWebViewEvent::WindowStateChanged {
                        maximized,
                        fullscreen,
                        focused: true,
                    });
            }
            gtk::glib::Propagation::Proceed
        });

        let inner_fo = Rc::clone(&inner);
        window.connect_focus_out_event(move |_win, _| {
            let mut guard = inner_fo.borrow_mut();
            if guard.focused {
                guard.focused = false;
                let (maximized, fullscreen) = (guard.maximized, guard.fullscreen);
                guard
                    .events
                    .push_back(NativeWebViewEvent::WindowStateChanged {
                        maximized,
                        fullscreen,
                        focused: false,
                    });
            }
            gtk::glib::Propagation::Proceed
        });

        let inner_active = Rc::clone(&inner);
        window.connect_is_active_notify(move |win| {
            let active = win.is_active();
            let mut guard = inner_active.borrow_mut();
            if guard.focused != active {
                guard.focused = active;
                let (maximized, fullscreen) = (guard.maximized, guard.fullscreen);
                guard
                    .events
                    .push_back(NativeWebViewEvent::WindowStateChanged {
                        maximized,
                        fullscreen,
                        focused: active,
                    });
            }
        });

        let inner_close = Rc::clone(&inner);
        window.connect_delete_event(move |_, _| {
            inner_close.borrow_mut().close_requested = true;
            gtk::glib::Propagation::Stop
        });

        let inner_unmap = Rc::clone(&inner);
        window.connect_unmap(move |_| {
            if let Ok(mut guard) = inner_unmap.try_borrow_mut() {
                if let Some(wl) = guard.wayland.as_mut() {
                    wl.on_parent_unmap();
                }
            }
        });

        window.show_all();
        inner.borrow_mut().focused = window.is_active();
        webview.set_visible(config.initial_visible);
        if config.transparent && !super::linux_wayland::is_wayland_subsurface_disabled_by_env() {
            let alloc = window.allocation();
            let init_lw = alloc.width().max(logical_w).max(1);
            let init_lh = alloc.height().max(logical_h).max(1);
            let gtk_scale = window.scale_factor().max(1);
            match super::linux_wayland::WaylandSubsurfaceHost::try_mount(
                &window,
                init_lw,
                init_lh,
                gtk_scale,
            ) {
                Ok(Some(wl)) => {
                    tracing::info!(
                        "Mounted zero-copy Wayland wl_subsurface (viewporter={}, preferred_scale_120={:?}, effective_scale={:.3})",
                        wl.has_viewport(),
                        wl.preferred_scale_120(),
                        wl.effective_scale(gtk_scale as f64),
                    );
                    inner.borrow_mut().wayland = Some(wl);
                }
                Ok(None) => {
                    tracing::debug!(
                        "Wayland subsurface skipped (non-Wayland GDK backend or disabled); using Cairo readback"
                    );
                }
                Err(err) => {
                    tracing::warn!(
                        "Wayland subsurface mount failed ({err}); falling back to async Cairo readback"
                    );
                }
            }
        }
        if let Some(url) = config.initial_url.as_deref() {
            webview.load_uri(url);
        }

        Ok(Self {
            handle: LinuxGtkHostHandle { inner },
        })
    }

    pub fn handle(&self) -> LinuxGtkHostHandle {
        self.handle.clone()
    }

    pub fn run_with_frame_clock<F>(self, on_tick: F)
    where
        F: FnMut(&LinuxGtkHostHandle, bool) -> LinuxTickControl + 'static,
    {
        self.run_with_frame_clock_mode(true, on_tick);
    }

    pub fn run_with_frame_clock_mode<F>(self, enable_frame_clock: bool, mut on_tick: F)
    where
        F: FnMut(&LinuxGtkHostHandle, bool) -> LinuxTickControl + 'static,
    {
        let poll_ms = if enable_frame_clock { 4 } else { 16 };
        self.run_with_frame_timing(
            enable_frame_clock,
            Duration::from_millis(poll_ms),
            move |handle, timing| on_tick(handle, timing.is_some()),
        );
    }

    /// Game windows render and publish once per display VSync tick:
    /// - On Wayland with an active `wl_subsurface`: driven by our private Wayland `GSource` +
    ///   `wl_surface.frame()` callbacks (full native refresh rate e.g. 165 Hz + automatic
    ///   compositor occlusion pausing), paired with one-shot `timeout_add_local_once` for
    ///   `max_fps`/unfocused caps, `idle_add_local_once` (`Priority::DEFAULT_IDLE`) for uncapped
    ///   rendering, and the 16 ms housekeeping fallback timer when occluded.
    /// - On X11 / Cairo fallback / Launcher: driven by `canvas.add_tick_callback` + the 16 ms
    ///   housekeeping fallback timer.
    pub(crate) fn run_with_frame_timing<F>(
        self,
        enable_frame_clock: bool,
        poll_interval: Duration,
        on_tick: F,
    ) where
        F: FnMut(&LinuxGtkHostHandle, Option<LinuxFrameTiming>) -> LinuxTickControl + 'static,
    {
        struct TickDriver<F> {
            on_tick: F,
            last_vsync: Option<Instant>,
            wants_high_rate_poll: bool,
            stopped: bool,
        }

        fn cancel_pending_wakes(
            timer_id: &Cell<Option<gtk::glib::SourceId>>,
            idle_id: &Cell<Option<gtk::glib::SourceId>>,
        ) {
            if let Some(id) = timer_id.take() {
                id.remove();
            }
            if let Some(id) = idle_id.take() {
                id.remove();
            }
        }

        fn run_wayland_tick<F>(
            driver: &Rc<RefCell<TickDriver<F>>>,
            handle: &LinuxGtkHostHandle,
            timer_id: &Rc<Cell<Option<gtk::glib::SourceId>>>,
            idle_id: &Rc<Cell<Option<gtk::glib::SourceId>>>,
            timing: Option<LinuxFrameTiming>,
        ) -> bool
        where
            F: FnMut(&LinuxGtkHostHandle, Option<LinuxFrameTiming>) -> LinuxTickControl + 'static,
        {
            if handle.is_quit_requested() {
                if let Ok(mut d) = driver.try_borrow_mut() {
                    d.stopped = true;
                }
                cancel_pending_wakes(timer_id, idle_id);
                return false;
            }
            let Ok(mut d) = driver.try_borrow_mut() else {
                return true;
            };
            if d.stopped {
                drop(d);
                cancel_pending_wakes(timer_id, idle_id);
                return false;
            }
            handle.set_wayland_wake(LinuxWakeSchedule::VsyncOrFallback);
            if let Some(t) = timing {
                d.last_vsync = Some(t.edge);
            }
            let ctrl = (d.on_tick)(handle, timing);
            d.wants_high_rate_poll = ctrl.wants_high_rate_poll;
            if !ctrl.keep_running {
                d.stopped = true;
                drop(d);
                cancel_pending_wakes(timer_id, idle_id);
                handle.request_quit();
                return false;
            }
            drop(d);

            match handle.take_wayland_wake() {
                LinuxWakeSchedule::VsyncOrFallback => {
                    cancel_pending_wakes(timer_id, idle_id);
                }
                LinuxWakeSchedule::After(delay) => {
                    cancel_pending_wakes(timer_id, idle_id);
                    let wait = compute_glib_timer_delay(delay);
                    let d_cb = Rc::clone(driver);
                    let h_cb = handle.clone();
                    let t_cb = Rc::clone(timer_id);
                    let i_cb = Rc::clone(idle_id);
                    let id = gtk::glib::timeout_add_local_once(wait, move || {
                        t_cb.set(None);
                        let _ = run_wayland_tick(&d_cb, &h_cb, &t_cb, &i_cb, None);
                    });
                    timer_id.set(Some(id));
                }
                LinuxWakeSchedule::ImmediateIdle => {
                    cancel_pending_wakes(timer_id, idle_id);
                    let d_cb = Rc::clone(driver);
                    let h_cb = handle.clone();
                    let t_cb = Rc::clone(timer_id);
                    let i_cb = Rc::clone(idle_id);
                    let id = gtk::glib::idle_add_local_full(
                        gtk::glib::Priority::from(WAYLAND_UNCAPPED_IDLE_PRIORITY),
                        move || {
                            i_cb.set(None);
                            let _ = run_wayland_tick(&d_cb, &h_cb, &t_cb, &i_cb, None);
                            gtk::glib::ControlFlow::Break
                        },
                    );
                    idle_id.set(Some(id));
                }
            }
            true
        }

        let wayland_threaded = self.handle.is_wayland_render_clock_detached();
        let use_wayland_clock =
            enable_frame_clock && self.handle.has_wayland_subsurface() && !wayland_threaded;
        let driver = Rc::new(RefCell::new(TickDriver {
            on_tick,
            // On Wayland subsurface (inline or threaded), let the housekeeping timer service
            // network/UI immediately without waiting for GTK's frame clock.
            last_vsync: (enable_frame_clock && !use_wayland_clock && !wayland_threaded)
                .then(Instant::now),
            wants_high_rate_poll: wayland_threaded,
            stopped: false,
        }));

        let pending_timer_id: Rc<Cell<Option<gtk::glib::SourceId>>> = Rc::new(Cell::new(None));
        let pending_idle_id: Rc<Cell<Option<gtk::glib::SourceId>>> = Rc::new(Cell::new(None));

        if wayland_threaded {
            // Immediate frame-0 kick once `gtk::main()` starts so initial view/layout syncs
            // to the dedicated Wayland render thread without waiting for the first timer tick.
            let handle_kick = self.handle.clone();
            let driver_kick = Rc::clone(&driver);
            let kick_id = gtk::glib::idle_add_local_once(move || {
                if handle_kick.is_quit_requested() {
                    return;
                }
                let Ok(mut d) = driver_kick.try_borrow_mut() else {
                    return;
                };
                if d.stopped {
                    return;
                }
                let ctrl = (d.on_tick)(&handle_kick, None);
                d.wants_high_rate_poll = ctrl.wants_high_rate_poll;
                if !ctrl.keep_running {
                    d.stopped = true;
                    drop(d);
                    handle_kick.request_quit();
                }
            });
            pending_idle_id.set(Some(kick_id));
        } else if use_wayland_clock {
            let handle_wl = self.handle.clone();
            let driver_wl = Rc::clone(&driver);
            let timer_wl = Rc::clone(&pending_timer_id);
            let idle_wl = Rc::clone(&pending_idle_id);
            let _ = self.handle.attach_wayland_source(move || {
                let now = Instant::now();
                let (events, refresh) = handle_wl.dispatch_wayland_pending(now);
                if events.frame_done {
                    let timing = LinuxFrameTiming { edge: now, refresh };
                    run_wayland_tick(&driver_wl, &handle_wl, &timer_wl, &idle_wl, Some(timing))
                } else if events.scale_changed {
                    run_wayland_tick(&driver_wl, &handle_wl, &timer_wl, &idle_wl, None)
                } else {
                    !handle_wl.is_quit_requested()
                }
            });

            // Immediate frame-0 kick once `gtk::main()` starts so we don't wait 16 ms on launch.
            let handle_kick = self.handle.clone();
            let driver_kick = Rc::clone(&driver);
            let timer_kick = Rc::clone(&pending_timer_id);
            let idle_kick = Rc::clone(&pending_idle_id);
            let kick_id = gtk::glib::idle_add_local_once(move || {
                idle_kick.set(None);
                let _ = run_wayland_tick(&driver_kick, &handle_kick, &timer_kick, &idle_kick, None);
            });
            pending_idle_id.set(Some(kick_id));
        } else if enable_frame_clock {
            let canvas = self.handle.inner.borrow().canvas.clone();
            let handle_vsync = self.handle.clone();
            let driver_vsync = Rc::clone(&driver);
            canvas.add_tick_callback(move |_widget, clock| {
                if handle_vsync.is_quit_requested() {
                    if let Ok(mut d) = driver_vsync.try_borrow_mut() {
                        d.stopped = true;
                    }
                    return gtk::glib::ControlFlow::Break;
                }
                let Ok(mut d) = driver_vsync.try_borrow_mut() else {
                    return gtk::glib::ControlFlow::Continue;
                };
                if d.stopped {
                    return gtk::glib::ControlFlow::Break;
                }
                let frame_us = clock.frame_time();
                let (refresh_us, _) = clock.refresh_info(frame_us);
                let now = Instant::now();
                let timing =
                    LinuxFrameTiming::new(now, gtk::glib::monotonic_time(), frame_us, refresh_us);
                d.last_vsync = Some(now);
                let ctrl = (d.on_tick)(&handle_vsync, Some(timing));
                d.wants_high_rate_poll = ctrl.wants_high_rate_poll;
                if !ctrl.keep_running {
                    d.stopped = true;
                    drop(d);
                    handle_vsync.request_quit();
                    return gtk::glib::ControlFlow::Break;
                }
                gtk::glib::ControlFlow::Continue
            });
        }

        let handle_timer = self.handle.clone();
        let driver_timer = Rc::clone(&driver);
        let timer_fallback = Rc::clone(&pending_timer_id);
        let idle_fallback = Rc::clone(&pending_idle_id);
        gtk::glib::timeout_add_local_full(
            poll_interval,
            gtk::glib::Priority::DEFAULT,
            move || {
                if handle_timer.is_quit_requested() {
                    if let Ok(mut d) = driver_timer.try_borrow_mut() {
                        d.stopped = true;
                    }
                    cancel_pending_wakes(&timer_fallback, &idle_fallback);
                    return gtk::glib::ControlFlow::Break;
                }
                let (should_run, stopped) = {
                    let Ok(d) = driver_timer.try_borrow() else {
                        return gtk::glib::ControlFlow::Continue;
                    };
                    (
                        d.wants_high_rate_poll || fallback_due(d.last_vsync, Instant::now()),
                        d.stopped,
                    )
                };
                if stopped {
                    cancel_pending_wakes(&timer_fallback, &idle_fallback);
                    return gtk::glib::ControlFlow::Break;
                }
                if !should_run {
                    return gtk::glib::ControlFlow::Continue;
                }
                if use_wayland_clock {
                    if run_wayland_tick(
                        &driver_timer,
                        &handle_timer,
                        &timer_fallback,
                        &idle_fallback,
                        None,
                    ) {
                        gtk::glib::ControlFlow::Continue
                    } else {
                        gtk::glib::ControlFlow::Break
                    }
                } else {
                    let Ok(mut d) = driver_timer.try_borrow_mut() else {
                        return gtk::glib::ControlFlow::Continue;
                    };
                    if d.stopped {
                        return gtk::glib::ControlFlow::Break;
                    }
                    let ctrl = (d.on_tick)(&handle_timer, None);
                    d.wants_high_rate_poll = ctrl.wants_high_rate_poll;
                    if !ctrl.keep_running {
                        d.stopped = true;
                        drop(d);
                        handle_timer.request_quit();
                        return gtk::glib::ControlFlow::Break;
                    }
                    gtk::glib::ControlFlow::Continue
                }
            },
        );

        gtk::main();
        cancel_pending_wakes(&pending_timer_id, &pending_idle_id);
    }

    /// Run the native GTK3 event loop, invoking `on_tick` every `tick_ms` milliseconds
    /// (typically 8 ms for 120 Hz pacing) until `on_tick` returns `false` or the window closes.
    #[allow(dead_code)]
    pub fn run_with_tick<F>(self, tick_ms: u64, mut on_tick: F)
    where
        F: FnMut(&LinuxGtkHostHandle) -> bool + 'static,
    {
        let handle = self.handle.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(tick_ms.max(1)), move || {
            if handle.is_quit_requested() {
                return gtk::glib::ControlFlow::Break;
            }
            if !on_tick(&handle) {
                handle.request_quit();
                return gtk::glib::ControlFlow::Break;
            }
            gtk::glib::ControlFlow::Continue
        });
        gtk::main();
    }
}

/// Apply standard native-game hardening guards to any WebKitGTK `WebView` (used by both the
/// single-WebView `LinuxGtkOverlayHost` and `wry`-backed companion windows).
pub fn harden_webkit_webview(webview: &WebView, enable_devtools: bool) {
    if let Some(settings) = WebViewExt::settings(webview) {
        settings.set_enable_caret_browsing(false);
        settings.set_javascript_can_open_windows_automatically(false);
        settings.set_enable_page_cache(false);
        settings.set_enable_hyperlink_auditing(false);
    }
    apply_webkit_safe_media_settings(webview);

    // Allowlist editing context menu items only on editable fields or active text selections
    // (plus InspectElement when DevTools is enabled); suppress everywhere else.
    webview.connect_context_menu(move |_wv, menu, _event, hit| {
        let allow_edit = hit.context_is_editable() || hit.context_is_selection();
        if !allow_edit && !enable_devtools {
            return true;
        }
        let items = menu.items();
        let descriptors: Vec<(bool, bool)> = items
            .iter()
            .map(|item| {
                let is_sep = item.is_separator();
                let allowed = !is_sep
                    && is_allowed_webkit_context_action(
                        item.stock_action(),
                        allow_edit,
                        enable_devtools,
                    );
                (is_sep, allowed)
            })
            .collect();
        let keep_mask = compute_context_menu_keep_mask(&descriptors);
        let mut kept_count = 0usize;
        for (item, keep) in items.iter().zip(keep_mask) {
            if keep {
                kept_count += 1;
            } else {
                menu.remove(item);
            }
        }
        kept_count == 0
    });

    // Block native print dialog and popup WebView creation.
    webview.connect_print(|_, _| true);
    webview.connect_create(|_, _| None);

    // Pin WebView zoom level to 1.0 (Ctrl+Wheel is allowed through to DOM so TGUI iframes
    // can run per-window CSS zoom while `native-shell.ts` prevents zoom on shell chrome).
    webview.connect_zoom_level_notify(|wv| {
        if (wv.zoom_level() - 1.0).abs() > 1e-6 {
            wv.set_zoom_level(1.0);
        }
    });

    // Block ONLY dedicated browser hardware navigation/search keys; leave F1..F12 and
    // Ctrl/Alt/Shift hotkeys free for DOM / game keybindings.
    webview.connect_key_press_event(|_wv, ev| {
        if is_blocked_browser_gdk_key(ev.keyval()) {
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
}

#[inline]
fn is_allowed_webkit_context_action(
    action: ContextMenuAction,
    allow_edit: bool,
    enable_devtools: bool,
) -> bool {
    if enable_devtools && action == ContextMenuAction::InspectElement {
        return true;
    }
    if !allow_edit {
        return false;
    }
    matches!(
        action,
        ContextMenuAction::Cut
            | ContextMenuAction::Copy
            | ContextMenuAction::Paste
            | ContextMenuAction::Delete
            | ContextMenuAction::SelectAll
            | ContextMenuAction::InputMethods
    )
}

/// Compute which context-menu slots `(is_separator, is_allowed_item)` to retain while
/// stripping leading, trailing, and duplicate separators.
fn compute_context_menu_keep_mask(items: &[(bool, bool)]) -> Vec<bool> {
    let mut keep = vec![false; items.len()];
    let mut prev_kept_was_item = false;
    for (i, &(is_sep, allowed)) in items.iter().enumerate() {
        if is_sep {
            if prev_kept_was_item {
                keep[i] = true;
                prev_kept_was_item = false;
            }
        } else if allowed {
            keep[i] = true;
            prev_kept_was_item = true;
        }
    }
    for i in (0..items.len()).rev() {
        if keep[i] {
            if items[i].0 {
                keep[i] = false;
            } else {
                break;
            }
        }
    }
    keep
}

#[inline]
fn is_blocked_browser_gdk_key(key: gtk::gdk::keys::Key) -> bool {
    use gtk::gdk::keys::constants as k;
    key == k::Back || key == k::Forward || key == k::Refresh || key == k::Search
}

fn extract_loopback_origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    if parsed.scheme() != "http"
        || parsed.host_str() != Some("127.0.0.1")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    let port = parsed.port()?;
    Some(format!("http://127.0.0.1:{port}"))
}

fn extract_subframe_loopback_origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    if parsed.scheme() != "http" || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "127.0.0.1" && host != "localhost" && host != "[::1]" {
        return None;
    }
    let port = parsed.port()?;
    Some(format!("http://{host}:{port}"))
}

fn is_allowed_non_network_uri(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower == "about:blank"
        || lower.starts_with("about:blank?")
        || lower.starts_with("about:blank#")
        || lower == "about:srcdoc"
        || lower.starts_with("data:")
}

fn is_allowed_navigation_uri(uri: &str, allowed_origin: Option<&str>) -> bool {
    let trimmed = uri.trim();
    if is_allowed_non_network_uri(trimmed) {
        return true;
    }
    let Some(origin) = extract_loopback_origin(trimmed) else {
        return false;
    };
    match allowed_origin {
        Some(expected) => origin == expected,
        None => true,
    }
}

fn is_allowed_subframe_navigation_uri(uri: &str) -> bool {
    let trimmed = uri.trim();
    if is_allowed_non_network_uri(trimmed) {
        return true;
    }
    extract_subframe_loopback_origin(trimmed).is_some()
}

fn is_allowed_navigation_uri_for_frame(
    uri: &str,
    allowed_origin: Option<&str>,
    frame_name: Option<&str>,
) -> bool {
    let is_named_subframe = frame_name
        .map(str::trim)
        .is_some_and(|n| !n.is_empty() && !n.starts_with('_'));
    if is_named_subframe {
        return is_allowed_subframe_navigation_uri(uri);
    }
    is_allowed_navigation_uri(uri, allowed_origin)
}

fn is_allowed_response_uri(uri: &str, allowed_origin: Option<&str>, is_main_frame: bool) -> bool {
    if is_main_frame {
        return is_allowed_navigation_uri(uri, allowed_origin);
    }
    let trimmed = uri.trim();
    if let Some(inner) = trimmed
        .strip_prefix("blob:")
        .or_else(|| trimmed.strip_prefix("BLOB:"))
    {
        return extract_subframe_loopback_origin(inner).is_some();
    }
    is_allowed_subframe_navigation_uri(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_waits_for_a_stalled_clock_and_yields_on_resume() {
        let t = Instant::now();
        assert!(fallback_due(None, t));
        for ms in [4, 16, 17, 33, 49] {
            assert!(!fallback_due(Some(t), t + Duration::from_millis(ms)));
        }
        let resumed = t + Duration::from_millis(64);
        assert!(fallback_due(Some(t), resumed));
        assert!(!fallback_due(
            Some(resumed),
            resumed + Duration::from_millis(16)
        ));
    }

    #[test]
    fn callback_delay_does_not_move_the_next_readback_sample() {
        let origin = Instant::now();
        for period in [6_944, 8_333, 16_667] {
            for late in [0, 300, 4_000] {
                let tick = LinuxFrameTiming::new(
                    origin + Duration::from_micros(late),
                    900_000 + late as i64,
                    900_000,
                    period,
                );
                assert_eq!(
                    tick.edge + tick.refresh,
                    origin + Duration::from_micros(period as u64)
                );
            }
        }
        assert_eq!(
            LinuxFrameTiming::new(origin, 0, 0, 0).refresh,
            Duration::from_secs_f64(1.0 / 60.0)
        );
    }

    #[test]
    fn webkit_context_menu_allowlist_and_separator_pruning() {
        assert!(is_allowed_webkit_context_action(
            ContextMenuAction::Copy,
            true,
            false
        ));
        assert!(is_allowed_webkit_context_action(
            ContextMenuAction::InputMethods,
            true,
            false
        ));
        assert!(!is_allowed_webkit_context_action(
            ContextMenuAction::Reload,
            true,
            false
        ));
        assert!(!is_allowed_webkit_context_action(
            ContextMenuAction::InspectElement,
            true,
            false
        ));
        assert!(is_allowed_webkit_context_action(
            ContextMenuAction::InspectElement,
            false,
            true
        ));
        assert!(!is_allowed_webkit_context_action(
            ContextMenuAction::Copy,
            false,
            true
        ));

        // [sep, disallowed, sep, allowed(cut), sep, sep, allowed(copy), sep]
        let mask = compute_context_menu_keep_mask(&[
            (true, false),
            (false, false),
            (true, false),
            (false, true),
            (true, false),
            (true, false),
            (false, true),
            (true, false),
        ]);
        assert_eq!(
            mask,
            vec![false, false, false, true, true, false, true, false]
        );

        // All disallowed + separators -> empty
        let empty = compute_context_menu_keep_mask(&[(true, false), (false, false), (true, false)]);
        assert_eq!(empty, vec![false, false, false]);
    }

    #[test]
    fn webkit_blocked_keys_and_loopback_navigation_policy() {
        use gtk::gdk::keys::constants as k;
        assert!(is_blocked_browser_gdk_key(k::Back));
        assert!(is_blocked_browser_gdk_key(k::Forward));
        assert!(is_blocked_browser_gdk_key(k::Refresh));
        assert!(is_blocked_browser_gdk_key(k::Search));
        assert!(!is_blocked_browser_gdk_key(k::F5));
        assert!(!is_blocked_browser_gdk_key(k::F12));
        assert!(!is_blocked_browser_gdk_key(k::r));

        let origin =
            extract_loopback_origin("http://127.0.0.1:41234/native-shell.html?token=xyz").unwrap();
        assert_eq!(origin, "http://127.0.0.1:41234");
        assert!(is_allowed_navigation_uri(
            "http://127.0.0.1:41234/studio-proxy/",
            Some(&origin)
        ));
        assert!(is_allowed_navigation_uri("about:blank", Some(&origin)));
        assert!(is_allowed_navigation_uri("about:srcdoc", Some(&origin)));
        assert!(is_allowed_navigation_uri(
            "data:text/html,ok",
            Some(&origin)
        ));
        assert!(!is_allowed_navigation_uri(
            "http://127.0.0.1:9999/",
            Some(&origin)
        ));
        assert!(!is_allowed_navigation_uri(
            "https://example.com/",
            Some(&origin)
        ));

        // Main-frame cross-port loopback must remain strictly blocked.
        assert!(!is_allowed_navigation_uri_for_frame(
            "http://127.0.0.1:9999/?autoconnect=1",
            Some(&origin),
            None
        ));
        assert!(!is_allowed_navigation_uri_for_frame(
            "http://127.0.0.1:9999/?autoconnect=1",
            Some(&origin),
            Some("")
        ));
        assert!(!is_allowed_navigation_uri_for_frame(
            "http://127.0.0.1:9999/?autoconnect=1",
            Some(&origin),
            Some("_top")
        ));
        assert!(!is_allowed_response_uri(
            "http://127.0.0.1:9999/?autoconnect=1",
            Some(&origin),
            true
        ));
        assert!(is_allowed_response_uri(
            "http://127.0.0.1:41234/native-shell.html",
            Some(&origin),
            true
        ));

        // Subframe cross-port loopback (e.g. World Studio Live Mapping split-pane preview) is allowed.
        assert!(is_allowed_navigation_uri_for_frame(
            "http://127.0.0.1:45678/?autoconnect=1",
            Some(&origin),
            Some("dmrun-live-preview")
        ));
        assert!(is_allowed_navigation_uri_for_frame(
            "http://localhost:45678/?autoconnect=1",
            Some(&origin),
            Some("dmrun-live-preview")
        ));
        assert!(is_allowed_navigation_uri_for_frame(
            "http://[::1]:45678/?autoconnect=1",
            Some(&origin),
            Some("dmrun-live-preview")
        ));
        assert!(is_allowed_navigation_uri_for_frame(
            "about:blank",
            Some(&origin),
            Some("dmrun-live-preview")
        ));
        assert!(is_allowed_navigation_uri_for_frame(
            "about:srcdoc",
            Some(&origin),
            Some("dmrun-live-preview")
        ));
        assert!(is_allowed_navigation_uri_for_frame(
            "data:text/html,ok",
            Some(&origin),
            Some("dmrun-live-preview")
        ));
        assert!(is_allowed_response_uri(
            "http://127.0.0.1:45678/?autoconnect=1",
            Some(&origin),
            false
        ));
        assert!(is_allowed_response_uri(
            "http://localhost:45678/?autoconnect=1",
            Some(&origin),
            false
        ));
        assert!(is_allowed_response_uri(
            "blob:http://127.0.0.1:41234/draft-map-id",
            Some(&origin),
            false
        ));

        // Subframe non-loopback / credentialed / portless URLs must remain strictly blocked.
        for blocked in [
            "https://evil.example",
            "https://evil.example/?autoconnect=1",
            "file:///etc/passwd",
            "http://192.168.1.1:8080",
            "http://user:pass@127.0.0.1:45678/",
            "http://127.0.0.1/",
            "http://localhost/",
            "https://127.0.0.1:45678/",
            "blob:https://evil.example/id",
        ] {
            assert!(
                !is_allowed_navigation_uri_for_frame(
                    blocked,
                    Some(&origin),
                    Some("dmrun-live-preview")
                ),
                "expected subframe navigation to block {blocked}"
            );
            assert!(
                !is_allowed_response_uri(blocked, Some(&origin), false),
                "expected subframe response to block {blocked}"
            );
        }
    }

    #[test]
    fn native_bgra_with_padded_rows_preserves_order_and_stride() {
        let mut src = [0u8; 512];
        src[..4].copy_from_slice(&[20, 40, 90, 255]);
        src[256..260].copy_from_slice(&[45, 17, 12, 255]);
        let mut dst = [0u8; 16];
        copy_bgra_rows(1, 2, 256, &src, 8, &mut dst);
        assert_eq!(
            dst,
            [20, 40, 90, 255, 0, 0, 0, 0, 45, 17, 12, 255, 0, 0, 0, 0]
        );
    }

    #[test]
    fn rgba_to_bgra_stride_swizzle_handles_gpu_row_padding() {
        // 3x2 image with GPU copy padding (256 bytes/row) -> Cairo stride 16 bytes/row.
        let mut src = vec![0u8; 256 * 2];
        // Row 0: (10,20,30,255), (40,50,60,128), (70,80,90,64)
        src[0..12].copy_from_slice(&[10, 20, 30, 255, 40, 50, 60, 128, 70, 80, 90, 64]);
        // Row 1 at offset 256: (1,2,3,4), (5,6,7,8), (9,10,11,12)
        src[256..268].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);

        let mut dst = vec![0xAAu8; 16 * 2];
        copy_rgba_rows_to_bgra_stride(3, 2, 256, &src, 16, &mut dst);

        assert_eq!(
            &dst[0..12],
            &[30, 20, 10, 255, 60, 50, 40, 128, 90, 80, 70, 64]
        );
        // Padding tail untouched
        assert_eq!(&dst[12..16], &[0xAA; 4]);
        assert_eq!(&dst[16..28], &[3, 2, 1, 4, 7, 6, 5, 8, 11, 10, 9, 12]);
        assert_eq!(&dst[28..32], &[0xAA; 4]);

        // Also exercise the 16-byte word-wide chunk path + remainder (width = 5 pixels = 20 bytes).
        let src5: Vec<u8> = (0u8..20).collect();
        let mut dst5 = vec![0u8; 20];
        copy_rgba_rows_to_bgra_stride(5, 1, 20, &src5, 20, &mut dst5);
        assert_eq!(
            dst5,
            vec![
                2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15, 18, 17, 16, 19
            ]
        );
    }

    #[test]
    fn webkit_shm_force_policy_targets_game_window_and_respects_user_overrides() {
        assert!(should_force_webkit_shm_for_gtk_game_window(
            true, None, None
        ));
        assert!(should_force_webkit_shm_for_gtk_game_window(
            true,
            Some("   "),
            Some("")
        ));
        assert!(!should_force_webkit_shm_for_gtk_game_window(
            false, None, None
        ));
        assert!(!should_force_webkit_shm_for_gtk_game_window(
            true,
            Some("0"),
            None
        ));
        assert!(!should_force_webkit_shm_for_gtk_game_window(
            true,
            Some("1"),
            None
        ));
        assert!(!should_force_webkit_shm_for_gtk_game_window(
            true,
            None,
            Some("1")
        ));
        assert!(!should_force_webkit_shm_for_gtk_game_window(
            true,
            None,
            Some("0")
        ));
    }

    #[test]
    fn webkit_dmabuf_atlas_disable_policy_pairs_with_shm_and_respects_user_overrides() {
        assert!(should_disable_webkit_dmabuf_atlas_for_shm(Some("1"), None));
        assert!(should_disable_webkit_dmabuf_atlas_for_shm(
            Some("true"),
            Some("  ")
        ));
        assert!(!should_disable_webkit_dmabuf_atlas_for_shm(None, None));
        assert!(!should_disable_webkit_dmabuf_atlas_for_shm(Some(""), None));
        assert!(!should_disable_webkit_dmabuf_atlas_for_shm(Some("0"), None));
        assert!(!should_disable_webkit_dmabuf_atlas_for_shm(
            Some("false"),
            None
        ));
        assert!(!should_disable_webkit_dmabuf_atlas_for_shm(
            Some("1"),
            Some("0")
        ));
        assert!(!should_disable_webkit_dmabuf_atlas_for_shm(
            Some("1"),
            Some("1")
        ));
    }

    #[test]
    fn webkit_hw_accel_policy_splits_transparent_overlay_and_opaque_launcher_and_honors_overrides()
    {
        // Transparent Game Window overlay defaults to Always (avoids WebKitGTK 2.54
        // BackingStoreCairo transparent-overlay sidebar erasure & restores GPU UI compositing).
        assert_eq!(
            resolve_webkit_hw_accel_policy(None, true),
            HardwareAccelerationPolicy::Always
        );
        // Opaque Launcher / Embedded Studio defaults to OnDemand (normal 2D HTML views stay
        // off GPU DMABuf paths while WebGL2 canvases like World Studio activate GPU WebGL2).
        assert_eq!(
            resolve_webkit_hw_accel_policy(None, false),
            HardwareAccelerationPolicy::OnDemand
        );
        // Explicit env overrides always win regardless of `transparent`.
        for transparent in [false, true] {
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("always"), transparent),
                HardwareAccelerationPolicy::Always
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("1"), transparent),
                HardwareAccelerationPolicy::Always
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("true"), transparent),
                HardwareAccelerationPolicy::Always
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("ondemand"), transparent),
                HardwareAccelerationPolicy::OnDemand
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("on-demand"), transparent),
                HardwareAccelerationPolicy::OnDemand
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("on_demand"), transparent),
                HardwareAccelerationPolicy::OnDemand
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("auto"), transparent),
                HardwareAccelerationPolicy::OnDemand
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("never"), transparent),
                HardwareAccelerationPolicy::Never
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("0"), transparent),
                HardwareAccelerationPolicy::Never
            );
            assert_eq!(
                resolve_webkit_hw_accel_policy(Some("false"), transparent),
                HardwareAccelerationPolicy::Never
            );
        }
    }

    #[test]
    fn fractional_dpr_stage_rect_maps_to_exact_gtk_logical_area_and_unions_cleanly() {
        // Fractional Wayland DPR = 1.5 while integer GTK3 scale_factor() reports 2 (or 1):
        // Physical present rect [150, 54, 900, 900] -> exact logical CSS rect (100, 36, 600, 600).
        let rect = StageViewportRect::from_physical_and_dpr(150, 54, 900, 900, 1.5);
        assert_eq!(rect.logical_rect(2.0), Some((100.0, 36.0, 600.0, 600.0)));
        assert_eq!(rect.logical_rect(1.0), Some((100.0, 36.0, 600.0, 600.0)));
        assert_eq!(stage_rect_to_gtk_area(rect, 2.0), Some((100, 36, 600, 600)));

        // Non-integer fractional pixel edges floor start and ceil end so no border pixels leak.
        let frac = StageViewportRect::from_physical_and_dpr(151, 55, 901, 901, 1.5);
        // 151/1.5 = 100.666 -> floor 100; (151+901)/1.5 = 701.333 -> ceil 702 -> w = 602.
        // 55/1.5 = 36.666 -> floor 36; (55+901)/1.5 = 637.333 -> ceil 638 -> h = 602.
        assert_eq!(stage_rect_to_gtk_area(frac, 2.0), Some((100, 36, 602, 602)));

        // Unset DPR (0.0) cleanly falls back to GTK integer scale_factor().
        let fallback = StageViewportRect::from_physical_and_dpr(200, 72, 1200, 1200, 0.0);
        assert_eq!(
            fallback.logical_rect(2.0),
            Some((100.0, 36.0, 600.0, 600.0))
        );
        assert_eq!(
            stage_rect_to_gtk_area(fallback, 2.0),
            Some((100, 36, 600, 600))
        );

        // Union of old & new stage rects bounds only the stage delta, keeping `#side` untouched.
        let old_area = stage_rect_to_gtk_area(rect, 2.0).unwrap(); // (100, 36, 600, 600)
        let shrunk = StageViewportRect::from_physical_and_dpr(180, 54, 840, 900, 1.5);
        let new_area = stage_rect_to_gtk_area(shrunk, 2.0).unwrap(); // (120, 36, 560, 600)
        assert_eq!(union_gtk_areas(old_area, new_area), (100, 36, 600, 600));

        let shifted = StageViewportRect::from_physical_and_dpr(120, 48, 930, 915, 1.5);
        let shifted_area = stage_rect_to_gtk_area(shifted, 2.0).unwrap(); // (80, 32, 620, 610)
        assert_eq!(union_gtk_areas(old_area, shifted_area), (80, 32, 620, 610));

        // GNOME text-scaling-factor = 1.2 (gtk-xft-dpi = 117964) on Wayland 2560x1600 @ 1.25:
        // GTK allocation is 2032x1230 while WebKit CSS viewport is 1693.33x1025 (1/1.2).
        // `#stage` in WebKit CSS is (0, 30, 1395, 995) with dpr=2 -> scaled by 1.2 to exact
        // GTK logical rect (0, 36, 1674, 1194), filling the full `#stage` hole with zero drift.
        let scaled = StageViewportRect::from_physical_dpr_and_viewport(
            0,
            60,
            2790,
            1990,
            2.0,
            2032.0 / 1.2,
            1230.0 / 1.2,
        );
        let (lx, ly, lw, lh) = scaled
            .logical_rect_for_allocation(2.0, 2032.0, 1230.0)
            .unwrap();
        assert!((lx - 0.0).abs() < 1e-6);
        assert!((ly - 36.0).abs() < 1e-6);
        assert!((lw - 1674.0).abs() < 1e-6);
        assert!((lh - 1194.0).abs() < 1e-6);
        assert_eq!(
            stage_rect_to_gtk_area_for_allocation(scaled, 2.0, 2032.0, 1230.0),
            Some((0, 36, 1674, 1194))
        );
        // Unrealized 1x1 widget allocation must NOT shrink the CSS rect.
        assert_eq!(
            scaled.logical_rect_for_allocation(2.0, 1.0, 1.0),
            Some((0.0, 30.0, 1395.0, 995.0))
        );
    }

    #[test]
    fn glib_timer_delay_rounds_up_sub_millisecond_remainders_with_1ms_floor() {
        assert_eq!(compute_glib_timer_delay(Duration::ZERO), Duration::from_millis(1));
        assert_eq!(
            compute_glib_timer_delay(Duration::from_micros(250)),
            Duration::from_millis(1)
        );
        assert_eq!(
            compute_glib_timer_delay(Duration::from_micros(1_000)),
            Duration::from_millis(1)
        );
        assert_eq!(
            compute_glib_timer_delay(Duration::from_micros(1_001)),
            Duration::from_millis(2)
        );
        // 60 FPS = 16_667 us -> 17 ms (no early wakeup before phase-locked deadline)
        assert_eq!(
            compute_glib_timer_delay(Duration::from_micros(16_667)),
            Duration::from_millis(17)
        );
        // 120 FPS = 8_333 us -> 9 ms
        assert_eq!(
            compute_glib_timer_delay(Duration::from_micros(8_333)),
            Duration::from_millis(9)
        );
    }

    #[test]
    fn wayland_uncapped_idle_priority_never_starves_gtk_resize_or_redraw() {
        // GTK_PRIORITY_RESIZE = 110, GDK_PRIORITY_REDRAW = 120, G_PRIORITY_DEFAULT_IDLE = 200.
        assert!(
            WAYLAND_UNCAPPED_IDLE_PRIORITY > 120,
            "ImmediateIdle must run below GDK_PRIORITY_REDRAW (120) so uncapped FPS never freezes resize/UI"
        );
        assert!(
            WAYLAND_UNCAPPED_IDLE_PRIORITY < 200,
            "ImmediateIdle should stay above generic G_PRIORITY_DEFAULT_IDLE (200)"
        );
    }

    #[test]
    fn gstreamer_plugin_search_dirs_follows_gst_env_precedence_and_excludes_nixos_sw() {
        use std::ffi::OsString;
        use std::path::PathBuf;

        // With no env vars set, only standard FHS dirs are scanned — never NixOS /run/current-system/sw.
        let defaults = gstreamer_plugin_search_dirs(|_| None);
        assert!(
            defaults
                .iter()
                .all(|d| d != &PathBuf::from("/run/current-system/sw/lib/gstreamer-1.0")),
            "NixOS /run/current-system/sw/lib/gstreamer-1.0 is not searched by libgstreamer-1.0 by default"
        );
        assert!(defaults.contains(&PathBuf::from("/usr/lib/gstreamer-1.0")));

        // An explicit empty GST_PLUGIN_SYSTEM_PATH_1_0 disables default FHS system scanning.
        let disabled = gstreamer_plugin_search_dirs(|k| match k {
            "GST_PLUGIN_SYSTEM_PATH_1_0" => Some(OsString::from("")),
            _ => None,
        });
        assert!(disabled.is_empty());

        // Explicit GST_PLUGIN_PATH_1_0 + GST_PLUGIN_SYSTEM_PATH_1_0 replace FHS defaults.
        let custom = gstreamer_plugin_search_dirs(|k| match k {
            "GST_PLUGIN_PATH_1_0" => Some(OsString::from("/opt/gst-user")),
            "GST_PLUGIN_SYSTEM_PATH_1_0" => Some(OsString::from("/nix/store/base:/nix/store/good")),
            "GST_PLUGIN_SYSTEM_PATH" => Some(OsString::from("/should/not/be/used")),
            _ => None,
        });
        assert_eq!(
            custom,
            vec![
                PathBuf::from("/opt/gst-user"),
                PathBuf::from("/nix/store/base"),
                PathBuf::from("/nix/store/good"),
            ]
        );
    }

    #[test]
    fn gstreamer_audio_sink_check_requires_complete_pipeline_and_backend() {
        let base = std::env::temp_dir().join(format!(
            "dmrun_gst_audio_sink_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let dir_pipewire = base.join("pipewire_only");
        let dir_base = base.join("gst_base");
        let dir_good = base.join("gst_good");
        std::fs::create_dir_all(&dir_pipewire).unwrap();
        std::fs::create_dir_all(&dir_base).unwrap();
        std::fs::create_dir_all(&dir_good).unwrap();

        let touch = |dir: &std::path::Path, file: &str| {
            std::fs::write(dir.join(file), b"").unwrap();
        };

        // Regression case: NixOS /run/current-system/sw/lib/gstreamer-1.0 containing only
        // libgstpipewire.so (missing libgstautodetect.so / audioconvert / audioresample / volume).
        touch(&dir_pipewire, "libgstpipewire.so");
        assert!(!has_gstreamer_audio_sink_in_dirs(&[dir_pipewire.clone()]));

        // gst-plugins-base alone (no autoaudiosink / libgstautodetect.so) is insufficient.
        touch(&dir_base, "libgstaudioconvert.so");
        touch(&dir_base, "libgstaudioresample.so");
        touch(&dir_base, "libgstvolume.so");
        assert!(!has_gstreamer_audio_sink_in_dirs(&[dir_base.clone()]));

        // gst-plugins-base + libgstautodetect.so without any backend sink is still insufficient.
        touch(&dir_good, "libgstautodetect.so");
        assert!(!has_gstreamer_audio_sink_in_dirs(&[
            dir_base.clone(),
            dir_good.clone()
        ]));

        // Adding any concrete backend sink (pipewire, pulseaudio, or alsa) completes the pipeline.
        assert!(has_gstreamer_audio_sink_in_dirs(&[
            dir_base.clone(),
            dir_good.clone(),
            dir_pipewire.clone(),
        ]));

        touch(&dir_good, "libgstpulseaudio.so");
        assert!(has_gstreamer_audio_sink_in_dirs(&[
            dir_base.clone(),
            dir_good.clone()
        ]));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn webkit_enable_media_override_supports_explicit_enable_and_disable() {
        assert!(!resolve_webkit_enable_media(None, false));
        assert!(resolve_webkit_enable_media(None, true));
        assert!(resolve_webkit_enable_media(Some("1"), false));
        assert!(resolve_webkit_enable_media(Some("true"), false));
        assert!(resolve_webkit_enable_media(Some("YES"), false));
        assert!(resolve_webkit_enable_media(Some("on"), false));
        assert!(!resolve_webkit_enable_media(Some("0"), true));
        assert!(!resolve_webkit_enable_media(Some("false"), true));
        assert!(!resolve_webkit_enable_media(Some("NO"), true));
        assert!(!resolve_webkit_enable_media(Some("off"), true));
        assert!(resolve_webkit_enable_media(Some("auto"), true));
        assert!(!resolve_webkit_enable_media(Some(""), false));
    }
}
