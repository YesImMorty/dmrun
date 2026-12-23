//! Cross-platform hardware-composited transparent single-WebView host.
//!
//! Architecture:
//! - **Windows 11 (`windows_dcomp.rs`)**: Uses DirectComposition (`IDCompositionDevice` +
//!   `IDCompositionTarget`) on the single `winit` top-level `HWND` with a 2-visual tree:
//!   - Bottom `IDCompositionVisual` bound directly to `wgpu`'s DX12 swapchain via
//!     `wgpu::SurfaceTargetUnsafe::CompositionVisual`.
//!   - Top `IDCompositionVisual` bound to ONE `ICoreWebView2CompositionController` with
//!     `DefaultBackgroundColor = (0, 0, 0, 0)` for zero-airspace hardware per-pixel alpha.
//! - **Linux (`linux_gtk.rs` + `linux_wayland.rs`)**: Uses a native `gtk::Window` +
//!   `gtk::Overlay` (works on both Wayland and X11 with zero `winit`/GTK conflict). On Wayland,
//!   mounts a zero-copy `wl_subsurface` (`place_below` + `set_desync` + empty input region +
//!   `wp_viewporter` + `wp_fractional_scale_v1`) bound directly to a `wgpu` Vulkan swapchain
//!   underneath ONE transparent `webkit2gtk::WebView`, with automatic fallback on X11 or
//!   non-Vulkan systems to the async 3-slot BGRA Cairo readback path.
//! - **Stub (`stub.rs`)**: Compile-time fallback when built with `--no-default-features`
//!   (headless CI / server-side tests).

use std::ffi::c_void;
use std::path::{Path, PathBuf};

pub mod stub;

#[cfg(all(target_os = "windows", feature = "webview"))]
pub mod windows_dcomp;

#[cfg(all(target_os = "linux", feature = "webview"))]
pub mod linux_gtk;

#[cfg(all(target_os = "linux", feature = "webview"))]
pub mod linux_wayland;

/// Active OS WebView composition backend compiled into this binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeWebViewBackend {
    WindowsDirectComposition,
    LinuxGtkOverlay,
    Stub,
}

impl NativeWebViewBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WindowsDirectComposition => "windows-directcomposition-webview2",
            Self::LinuxGtkOverlay => "linux-gtk-overlay-webkitgtk",
            Self::Stub => "stub-disabled",
        }
    }
}

/// Static capability metadata reported to telemetry / diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeWebViewCapabilities {
    pub backend: NativeWebViewBackend,
    pub compiled: bool,
    pub transparent_overlay: bool,
    pub hardware_composited: bool,
    pub description: &'static str,
}

/// Configuration for creating a `NativeWebViewHost` or `LinuxGtkOverlayHost`.
#[derive(Debug, Clone)]
pub struct NativeWebViewConfig {
    /// Persistent profile/cache directory (defaults to OS app-local data dir).
    pub user_data_dir: Option<PathBuf>,
    /// Optional short mode tag (`"launcher"` or `"game"`) used ONLY if the shared
    /// Windows WebView2 `user_data_dir` hits `ERROR_INVALID_STATE` (`0x8007139F`) and falls
    /// back to an isolated `<user_data_dir>/<tag>-<pid>` profile folder.
    pub fallback_profile_tag: Option<String>,
    /// Optional initial URL to load once WebView initialization completes
    /// (e.g. `http://127.0.0.1:<port>/native-shell.html?token=<tok>`).
    pub initial_url: Option<String>,
    /// Initial visibility (`false` in Launcher mode, `true` in In-Game mode).
    pub initial_visible: bool,
    /// Initial physical pixel width.
    pub width: u32,
    /// Initial physical pixel height.
    pub height: u32,
    /// Initial display scale factor (`1.0`, `1.25`, `1.5`, `2.0`, ...).
    pub scale_factor: f64,
    /// Allow browser DevTools inspection (auto-enabled in debug builds or `DMRUN_WEBVIEW_DEVTOOLS=1`).
    pub enable_devtools: bool,
    /// When `true` (In-Game mode), host WebView with a transparent background over the bottom
    /// `wgpu` canvas. When `false` (Launcher mode), pack an opaque WebView directly to avoid
    /// unnecessary alpha-overlay compositing overhead (critical on Linux GTK3/WebKitGTK).
    pub transparent: bool,
}

impl Default for NativeWebViewConfig {
    fn default() -> Self {
        Self {
            user_data_dir: None,
            fallback_profile_tag: None,
            initial_url: None,
            initial_visible: false,
            width: 1280,
            height: 800,
            scale_factor: 1.0,
            enable_devtools: devtools_enabled_from_env(),
            transparent: true,
        }
    }
}

/// Physical and logical (GTK/CSS) pixel rectangle for the transparent `#stage` viewport hole.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StageViewportRect {
    pub phys_x: i32,
    pub phys_y: i32,
    pub phys_w: u32,
    pub phys_h: u32,
    /// Exact logical CSS/GTK coordinates (`phys / dpr`). Populated when `dpr > 0.0`;
    /// when unset (`css_w <= 0.0` or `css_h <= 0.0`), [`Self::logical_rect`] falls back
    /// to dividing `phys_*` by the host's integer scale factor.
    pub css_x: f64,
    pub css_y: f64,
    pub css_w: f64,
    pub css_h: f64,
    /// WebView CSS viewport dimensions (`window.innerWidth`, `window.innerHeight`) when
    /// `css_*` was sampled. On Linux WebKitGTK, GTK `text-scaling-factor` / `gtk-xft-dpi`
    /// or page zoom can decouple WebKit CSS pixels from GTK logical widget coordinates,
    /// so mapping via `(alloc_w / viewport_css_w, alloc_h / viewport_css_h)` aligns the
    /// bottom wgpu canvas 1:1 with the transparent `#stage` cutout.
    pub viewport_css_w: f64,
    pub viewport_css_h: f64,
}

impl StageViewportRect {
    /// Construct a `StageViewportRect` from physical pixel coordinates and device pixel ratio.
    ///
    /// Computing logical coordinates with the exact fractional `dpr` (e.g. `1.5` on Wayland)
    /// avoids coordinate drift against GTK3's integer `scale_factor()`.
    pub fn from_physical_and_dpr(
        phys_x: i32,
        phys_y: i32,
        phys_w: u32,
        phys_h: u32,
        dpr: f64,
    ) -> Self {
        Self::from_physical_dpr_and_viewport(phys_x, phys_y, phys_w, phys_h, dpr, 0.0, 0.0)
    }

    /// Construct a `StageViewportRect` with both exact `dpr` and WebView CSS viewport dimensions.
    pub fn from_physical_dpr_and_viewport(
        phys_x: i32,
        phys_y: i32,
        phys_w: u32,
        phys_h: u32,
        dpr: f64,
        viewport_css_w: f64,
        viewport_css_h: f64,
    ) -> Self {
        let viewport_css_w = if viewport_css_w.is_finite() && viewport_css_w > 0.0 {
            viewport_css_w
        } else {
            0.0
        };
        let viewport_css_h = if viewport_css_h.is_finite() && viewport_css_h > 0.0 {
            viewport_css_h
        } else {
            0.0
        };
        if dpr.is_finite() && dpr > 0.0 {
            Self {
                phys_x,
                phys_y,
                phys_w,
                phys_h,
                css_x: (phys_x as f64) / dpr,
                css_y: (phys_y as f64) / dpr,
                css_w: (phys_w as f64) / dpr,
                css_h: (phys_h as f64) / dpr,
                viewport_css_w,
                viewport_css_h,
            }
        } else {
            Self {
                phys_x,
                phys_y,
                phys_w,
                phys_h,
                css_x: 0.0,
                css_y: 0.0,
                css_w: 0.0,
                css_h: 0.0,
                viewport_css_w,
                viewport_css_h,
            }
        }
    }

    /// Resolve `(x, y, w, h)` in logical GTK/CSS coordinates, preferring exact `css_*`
    /// coordinates when populated and falling back to `phys_* / fallback_scale` otherwise.
    pub fn logical_rect(&self, fallback_scale: f64) -> Option<(f64, f64, f64, f64)> {
        if self.phys_w == 0 || self.phys_h == 0 {
            return None;
        }
        if self.css_x.is_finite()
            && self.css_y.is_finite()
            && self.css_w.is_finite()
            && self.css_h.is_finite()
            && self.css_w > 0.0
            && self.css_h > 0.0
        {
            Some((self.css_x, self.css_y, self.css_w, self.css_h))
        } else {
            let scale = if fallback_scale.is_finite() && fallback_scale >= 1.0 {
                fallback_scale
            } else {
                1.0
            };
            Some((
                (self.phys_x as f64) / scale,
                (self.phys_y as f64) / scale,
                (self.phys_w as f64) / scale,
                (self.phys_h as f64) / scale,
            ))
        }
    }

    /// Resolve `(x, y, w, h)` in GTK logical widget coordinates for an overlay child whose
    /// live GTK allocation is `(alloc_w, alloc_h)`.
    ///
    /// When WebKitGTK applies an internal DPI/text scale (e.g. GNOME `text-scaling-factor = 1.2`
    /// -> `gtk-xft-dpi = 117964`), `window.innerWidth/innerHeight` (`viewport_css_w/h`) shrink
    /// by `1/1.2` relative to the GTK widget allocation. Scaling CSS coordinates by
    /// `(alloc_w / viewport_css_w, alloc_h / viewport_css_h)` eliminates both the bottom-right
    /// map gap and progressive map click drift.
    pub fn logical_rect_for_allocation(
        &self,
        fallback_scale: f64,
        alloc_w: f64,
        alloc_h: f64,
    ) -> Option<(f64, f64, f64, f64)> {
        let (lx, ly, lw, lh) = self.logical_rect(fallback_scale)?;
        if self.viewport_css_w.is_finite()
            && self.viewport_css_h.is_finite()
            && self.viewport_css_w > 0.0
            && self.viewport_css_h > 0.0
            && alloc_w.is_finite()
            && alloc_h.is_finite()
            && alloc_w >= 32.0
            && alloc_h >= 32.0
        {
            let sx = alloc_w / self.viewport_css_w;
            let sy = alloc_h / self.viewport_css_h;
            if (0.25..=4.0).contains(&sx) && (0.25..=4.0).contains(&sy) {
                return Some((lx * sx, ly * sy, lw * sx, lh * sy));
            }
        }
        Some((lx, ly, lw, lh))
    }
}

/// Mouse button forwarded from `winit` to a composition-hosted WebView.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebViewMouseButton {
    Left,
    Right,
    Middle,
    XButton1,
    XButton2,
}

/// Mouse input event forwarded from the host window to WebView2 `SendMouseInput`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WebViewMouseEventKind {
    Move,
    Down(WebViewMouseButton),
    Up(WebViewMouseButton),
    DoubleClick(WebViewMouseButton),
    Leave,
    Wheel { delta_x: f32, delta_y: f32 },
}

/// Active modifier / button mask for forwarded pointer events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WebViewModifierKeys {
    pub left_button: bool,
    pub right_button: bool,
    pub middle_button: bool,
    pub xbutton1: bool,
    pub xbutton2: bool,
    pub shift: bool,
    pub ctrl: bool,
}

/// Window edge/corner resize direction for frameless custom titlebars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowResizeEdge {
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

impl WindowResizeEdge {
    pub fn from_dir_str(dir: &str) -> Option<Self> {
        match dir.trim().to_ascii_lowercase().as_str() {
            "n" | "north" | "top" => Some(Self::North),
            "s" | "south" | "bottom" => Some(Self::South),
            "e" | "east" | "right" => Some(Self::East),
            "w" | "west" | "left" => Some(Self::West),
            "ne" | "northeast" | "top-right" | "topright" => Some(Self::NorthEast),
            "nw" | "northwest" | "top-left" | "topleft" => Some(Self::NorthWest),
            "se" | "southeast" | "bottom-right" | "bottomright" => Some(Self::SouthEast),
            "sw" | "southwest" | "bottom-left" | "bottomleft" => Some(Self::SouthWest),
            _ => None,
        }
    }

    pub fn to_winit(self) -> winit::window::ResizeDirection {
        use winit::window::ResizeDirection;
        match self {
            Self::North => ResizeDirection::North,
            Self::South => ResizeDirection::South,
            Self::East => ResizeDirection::East,
            Self::West => ResizeDirection::West,
            Self::NorthEast => ResizeDirection::NorthEast,
            Self::NorthWest => ResizeDirection::NorthWest,
            Self::SouthEast => ResizeDirection::SouthEast,
            Self::SouthWest => ResizeDirection::SouthWest,
        }
    }

    pub fn to_winit_cursor(self) -> winit::window::CursorIcon {
        use winit::window::CursorIcon;
        match self {
            Self::North => CursorIcon::NResize,
            Self::South => CursorIcon::SResize,
            Self::East => CursorIcon::EResize,
            Self::West => CursorIcon::WResize,
            Self::NorthEast => CursorIcon::NeResize,
            Self::NorthWest => CursorIcon::NwResize,
            Self::SouthEast => CursorIcon::SeResize,
            Self::SouthWest => CursorIcon::SwResize,
        }
    }
}

/// Hit-test whether a physical cursor coordinate falls inside the frameless window's
/// outer resize border (`border_phys` pixels wide, e.g. `6.0 * scale_factor`).
pub fn hit_test_resize_edge(
    phys_x: f32,
    phys_y: f32,
    phys_w: u32,
    phys_h: u32,
    border_phys: f32,
) -> Option<WindowResizeEdge> {
    if phys_w < 32 || phys_h < 32 || border_phys <= 0.0 {
        return None;
    }
    let w = phys_w as f32;
    let h = phys_h as f32;
    if phys_x < 0.0 || phys_y < 0.0 || phys_x > w || phys_y > h {
        return None;
    }
    let left = phys_x < border_phys;
    let right = phys_x >= w - border_phys;
    let top = phys_y < border_phys;
    let bottom = phys_y >= h - border_phys;
    match (left, right, top, bottom) {
        (true, false, true, false) => Some(WindowResizeEdge::NorthWest),
        (false, true, true, false) => Some(WindowResizeEdge::NorthEast),
        (true, false, false, true) => Some(WindowResizeEdge::SouthWest),
        (false, true, false, true) => Some(WindowResizeEdge::SouthEast),
        (true, false, false, false) => Some(WindowResizeEdge::West),
        (false, true, false, false) => Some(WindowResizeEdge::East),
        (false, false, true, false) => Some(WindowResizeEdge::North),
        (false, false, false, true) => Some(WindowResizeEdge::South),
        _ => None,
    }
}

/// Apply platform-specific frameless chrome attributes (Windows 11 DWM rounded corners,
/// immersive dark border, and subtle drop shadow without breaking DirectComposition).
pub fn apply_frameless_chrome(window: &winit::window::Window) {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    windows_dcomp::apply_frameless_dwm_chrome(window);
    #[cfg(not(all(target_os = "windows", feature = "webview")))]
    let _ = window;
}

/// Reset platform-specific frameless DWM frame extensions after restoring standard OS window
/// decorations (e.g., when WebView2 falls back to a decorated `egui` window).
pub fn reset_frameless_chrome(window: &winit::window::Window) {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    windows_dcomp::reset_frameless_dwm_chrome(window);
    #[cfg(not(all(target_os = "windows", feature = "webview")))]
    let _ = window;
}

/// Clear platform maximized state before entering borderless fullscreen so the OS non-client
/// calculation (`WM_NCCALCSIZE` on Windows) never clamps the client rect to `rcWork` above the
/// taskbar while the outer window covers the full monitor.
pub fn prepare_window_for_fullscreen(window: &winit::window::Window) {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    windows_dcomp::clear_maximized_before_fullscreen(window);
    #[cfg(not(all(target_os = "windows", feature = "webview")))]
    let _ = window;
}

/// Synchronize platform DWM chrome & full-monitor client bounds when toggling fullscreen.
pub fn apply_fullscreen_chrome(window: &winit::window::Window, fullscreen: bool) {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    windows_dcomp::sync_fullscreen_dwm_chrome(window, fullscreen);
    #[cfg(not(all(target_os = "windows", feature = "webview")))]
    let _ = (window, fullscreen);
}

/// Asynchronous lifecycle & UI feedback events emitted by the native WebView host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeWebViewEvent {
    /// Underlying WebView controller finished initialization and is bound to its visual/overlay.
    Ready,
    /// Top-level navigation completed.
    NavigationCompleted { ok: bool },
    /// WebView requested a cursor change (Win32 `IDC_*` system cursor ID on Windows).
    CursorChanged { system_cursor_id: u32 },
    /// Host window maximized / fullscreen / focus state changed (Linux GTK3 overlay).
    WindowStateChanged {
        maximized: bool,
        fullscreen: bool,
        focused: bool,
    },
    /// Embedded browser/renderer/GPU process exited or hung (Windows WebView2 `ProcessFailed`).
    ProcessFailed { kind: String, recreated: bool },
    /// Non-fatal or fatal host error diagnostic.
    Error(String),
}

/// Sliding-window crash recovery rate limiter (at most `max_count` recoveries within `window`).
#[derive(Debug, Clone)]
#[cfg_attr(not(all(target_os = "windows", feature = "webview")), allow(dead_code))]
pub(crate) struct ProcessCrashRateLimiter {
    window: std::time::Duration,
    max_count: usize,
    timestamps: std::collections::VecDeque<std::time::Instant>,
}

#[cfg_attr(not(all(target_os = "windows", feature = "webview")), allow(dead_code))]
impl ProcessCrashRateLimiter {
    pub(crate) fn new(window: std::time::Duration, max_count: usize) -> Self {
        Self {
            window,
            max_count,
            timestamps: std::collections::VecDeque::new(),
        }
    }

    /// Record a crash at `now` and return `true` if auto-recovery is permitted.
    pub(crate) fn record_and_allow(&mut self, now: std::time::Instant) -> bool {
        while self
            .timestamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > self.window)
        {
            self.timestamps.pop_front();
        }
        if self.timestamps.len() >= self.max_count {
            return false;
        }
        self.timestamps.push_back(now);
        true
    }

    pub(crate) fn recent_count(&self) -> usize {
        self.timestamps.len()
    }
}

/// Return whether DevTools should be enabled by default for this process.
pub fn devtools_enabled_from_env() -> bool {
    if let Ok(v) = std::env::var("DMRUN_WEBVIEW_DEVTOOLS") {
        let trimmed = v.trim();
        return trimmed == "1"
            || trimmed.eq_ignore_ascii_case("true")
            || trimmed.eq_ignore_ascii_case("yes");
    }
    cfg!(debug_assertions)
}

/// Default additional Chromium flags passed to Windows WebView2 environments.
///
/// Kept identical across Launcher and Game Windows so both share ONE WebView2 browser/GPU
/// process tree on the unified `user_data_dir`, without disabling Chromium's built-in
/// occlusion/background throttling (so an occluded Launcher window throttles naturally while
/// the visible Game Window runs unthrottled). `--no-proxy-server` isolates the local loopback
/// UI bridge (`http://127.0.0.1:<port>` / `ws://127.0.0.1:<port>`) from Windows VPN / PAC /
/// WinHTTP WPAD proxy hijacking or startup stalls (remote assets are proxied by Rust `ui_bridge`).
pub const WINDOWS_WEBVIEW2_DEFAULT_ARGS: &str =
    "--no-proxy-server --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --overscroll-history-navigation=0";

/// Resolve the default persistent WebView profile directory under OS app-local storage.
pub fn default_user_data_dir(subdir: &str) -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("dmrun-client")
        .join(subdir)
}

/// Compute a mode/PID-scoped fallback WebView2 `user_data_dir` (`<base>/<mode>-<pid>`) when
/// the shared directory fails with `ERROR_INVALID_STATE` (`0x8007139F`).
pub fn fallback_isolated_user_data_dir(base: &Path, mode_tag: &str, pid: u32) -> PathBuf {
    let clean_tag: String = mode_tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let tag = if clean_tag.is_empty() {
        "window"
    } else {
        clean_tag.as_str()
    };
    base.join(format!("{tag}-{pid}"))
}

/// Convert a `winit::event::MouseScrollDelta` into Win32 `WHEEL_DELTA` (120/detent) units
/// expected by `ICoreWebView2CompositionController::SendMouseInput`.
pub fn scroll_delta_to_wheel_units(delta: winit::event::MouseScrollDelta) -> (f32, f32) {
    match delta {
        winit::event::MouseScrollDelta::LineDelta(x, y) => (x * 120.0, y * 120.0),
        winit::event::MouseScrollDelta::PixelDelta(pos) => (pos.x as f32, pos.y as f32),
    }
}

/// Map a Win32 system cursor resource ID (`ICoreWebView2CompositionController::SystemCursorId`)
/// to a cross-platform `winit::window::CursorIcon`.
pub fn system_cursor_id_to_winit(system_cursor_id: u32) -> winit::window::CursorIcon {
    use winit::window::CursorIcon;
    match system_cursor_id {
        32512 => CursorIcon::Default,     // IDC_ARROW
        32513 => CursorIcon::Text,        // IDC_IBEAM
        32514 => CursorIcon::Wait,        // IDC_WAIT
        32515 => CursorIcon::Crosshair,   // IDC_CROSS
        32516 => CursorIcon::NResize,     // IDC_UPARROW
        32642 => CursorIcon::NwseResize,  // IDC_SIZENWSE
        32643 => CursorIcon::NeswResize,  // IDC_SIZENESW
        32644 => CursorIcon::EwResize,    // IDC_SIZEWE
        32645 => CursorIcon::NsResize,    // IDC_SIZENS
        32646 => CursorIcon::Move,        // IDC_SIZEALL
        32648 => CursorIcon::NotAllowed,  // IDC_NO
        32649 => CursorIcon::Pointer,     // IDC_HAND
        32650 => CursorIcon::Progress,    // IDC_APPSTARTING
        32651 => CursorIcon::Help,        // IDC_HELP
        _ => CursorIcon::Default,
    }
}

/// Query static native WebView capabilities for the current build target & features.
pub fn capabilities() -> NativeWebViewCapabilities {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    {
        NativeWebViewCapabilities {
            backend: NativeWebViewBackend::WindowsDirectComposition,
            compiled: true,
            transparent_overlay: true,
            hardware_composited: true,
            description: "Windows DirectComposition + WebView2 CompositionController (zero-airspace DWM alpha)",
        }
    }
    #[cfg(all(target_os = "linux", feature = "webview"))]
    {
        NativeWebViewCapabilities {
            backend: NativeWebViewBackend::LinuxGtkOverlay,
            compiled: true,
            transparent_overlay: true,
            hardware_composited: true,
            description: "Linux GTK3 Overlay + transparent WebKitGTK 4.1 (Wayland & X11)",
        }
    }
    #[cfg(not(all(feature = "webview", any(target_os = "windows", target_os = "linux"))))]
    {
        NativeWebViewCapabilities {
            backend: NativeWebViewBackend::Stub,
            compiled: false,
            transparent_overlay: false,
            hardware_composited: false,
            description: "Stub WebView host (compiled without webview feature or unsupported OS)",
        }
    }
}

enum NativeWebViewInner {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    Windows(windows_dcomp::WindowsDCompHost),
    Stub(stub::StubWebViewHost),
}

/// Unified cross-platform handle for attaching a transparent single-WebView UI shell
/// over a `winit` + `wgpu` window.
///
/// On Windows (`feature = "webview"`), this constructs a DirectComposition visual tree
/// immediately on attach and exposes `map_composition_visual_ptr()` for `wgpu`'s DX12
/// `SurfaceTargetUnsafe::CompositionVisual(...)`.
///
/// On Linux interactive desktop (`feature = "webview"`), prefer [`linux_gtk::LinuxGtkOverlayHost`]
/// which runs GTK3's native Wayland/X11 event loop with `gtk::Overlay` + `webkit2gtk::WebView`;
/// `NativeWebViewHost::attach_to_winit_window` cleanly falls back to the stub handle when
/// running headless/winit modes.
pub struct NativeWebViewHost {
    inner: NativeWebViewInner,
}

impl NativeWebViewHost {
    /// Attach to an existing `winit::window::Window`.
    ///
    /// On Windows with `--features webview`, this synchronously creates the DirectComposition
    /// device, target, and 2-visual tree (bottom map visual + top UI visual) so the caller can
    /// immediately obtain [`Self::map_composition_visual_ptr`] for `wgpu`, and kicks off
    /// non-blocking WebView2 environment/composition-controller initialization on the UI thread.
    pub fn attach_to_winit_window(
        window: &winit::window::Window,
        config: NativeWebViewConfig,
    ) -> Result<Self, String> {
        #[cfg(all(target_os = "windows", feature = "webview"))]
        {
            let host = windows_dcomp::WindowsDCompHost::attach_to_winit_window(window, config)?;
            Ok(Self {
                inner: NativeWebViewInner::Windows(host),
            })
        }
        #[cfg(not(all(target_os = "windows", feature = "webview")))]
        {
            let _ = window;
            Ok(Self {
                inner: NativeWebViewInner::Stub(stub::StubWebViewHost::new(config)),
            })
        }
    }

    /// Create an inert stub host (useful for headless/test harnesses).
    pub fn new_stub(config: NativeWebViewConfig) -> Self {
        Self {
            inner: NativeWebViewInner::Stub(stub::StubWebViewHost::new(config)),
        }
    }

    /// Return the raw `IDCompositionVisual*` pointer for the bottom `wgpu` map visual on Windows.
    ///
    /// Pass this to `wgpu::Instance::create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(ptr))`,
    /// then call [`Self::commit`] immediately after `surface.configure(...)`.
    pub fn map_composition_visual_ptr(&self) -> Option<*mut c_void> {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => Some(w.map_composition_visual_ptr()),
            NativeWebViewInner::Stub(_) => None,
        }
    }

    /// Commit pending DirectComposition visual tree changes (required after `wgpu::Surface::configure`).
    pub fn commit(&self) -> Result<(), String> {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.commit(),
            NativeWebViewInner::Stub(_) => Ok(()),
        }
    }

    /// Returns `true` (and clears the latch) if the platform WebView reported a GPU process exit
    /// or composition failure warranting an immediate GPU device health check.
    pub fn take_gpu_health_check_needed(&self) -> bool {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.take_gpu_health_check_needed(),
            NativeWebViewInner::Stub(_) => false,
        }
    }

    /// Returns `true` (and clears the latch) if DirectComposition `Commit()` failed since the
    /// last poll (indicating a DWM reset or composition device loss).
    pub fn take_dcomp_commit_failed(&self) -> bool {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.take_dcomp_commit_failed(),
            NativeWebViewInner::Stub(_) => false,
        }
    }

    /// Detach the bound swapchain from the DirectComposition map visual prior to dropping a lost
    /// GPU device and recreating the DX12 swapchain.
    pub fn detach_map_visual_content(&self) -> Result<(), String> {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.detach_map_visual_content(),
            NativeWebViewInner::Stub(_) => Ok(()),
        }
    }

    /// Rebuild the underlying DirectComposition visual tree after a DWM / `Commit()` failure.
    pub fn rebuild_dcomp_tree(&mut self) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.rebuild_dcomp_tree(),
            NativeWebViewInner::Stub(_) => Ok(()),
        }
    }

    /// Retry a stalled Windows WebView2 startup once using an isolated per-process
    /// `user_data_dir` (`<base>/<mode>-<pid>`). Returns `Ok(true)` if an isolated retry was
    /// started, or `Ok(false)` if the backend is already ready, unsupported, or already isolated.
    pub fn retry_with_isolated_profile(&mut self) -> Result<bool, String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.retry_with_isolated_profile(),
            NativeWebViewInner::Stub(_) => Ok(false),
        }
    }

    /// Scale the underlying DirectComposition map visual during debounced live window resizing
    /// (no-op on platforms without a DirectComposition visual tree).
    pub fn set_map_scale(&self, sx: f32, sy: f32) {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.set_map_scale(sx, sy),
            NativeWebViewInner::Stub(_) => {
                let _ = (sx, sy);
            }
        }
    }

    /// Navigate the WebView to a URL (e.g. `http://127.0.0.1:<port>/native-shell.html?token=<tok>`).
    /// Safe to call before [`NativeWebViewEvent::Ready`] — queued and applied automatically once ready.
    pub fn navigate(&mut self, url: &str) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.navigate(url),
            NativeWebViewInner::Stub(s) => s.navigate(url),
        }
    }

    /// Navigate directly to an inline HTML string (for diagnostics or offline error screens).
    pub fn navigate_html(&mut self, html: &str) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.navigate_html(html),
            NativeWebViewInner::Stub(s) => s.navigate_html(html),
        }
    }

    /// Execute a JavaScript snippet in the WebView main frame.
    pub fn eval_js(&mut self, script: &str) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.eval_js(script),
            NativeWebViewInner::Stub(s) => s.eval_js(script),
        }
    }

    /// Show or hide the transparent UI overlay (`false` in Launcher mode, `true` in In-Game mode).
    pub fn set_visible(&mut self, visible: bool) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.set_visible(visible),
            NativeWebViewInner::Stub(s) => s.set_visible(visible),
        }
    }

    /// Request WebView renderer suspension while a Launcher window is minimized (Windows WebView2
    /// `ICoreWebView2_3::TrySuspend`; no-op on other backends).
    pub fn try_suspend(&mut self) {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.try_suspend(),
            NativeWebViewInner::Stub(_) => {}
        }
    }

    /// Resume a previously suspended WebView renderer when the window is restored or focused.
    pub fn resume(&mut self) {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.resume(),
            NativeWebViewInner::Stub(_) => {}
        }
    }

    /// Current requested overlay visibility.
    pub fn is_visible(&self) -> bool {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.is_visible(),
            NativeWebViewInner::Stub(s) => s.is_visible(),
        }
    }

    /// Whether the underlying WebView controller is initialized and ready.
    pub fn is_ready(&self) -> bool {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.is_ready(),
            NativeWebViewInner::Stub(s) => s.is_ready(),
        }
    }

    /// Return whether the host's top-level OS window is currently the active foreground window,
    /// when the platform backend can observe top-level activation independently of child WebView
    /// keyboard focus (Windows DirectComposition + WebView2).
    pub fn is_parent_window_foreground(&self) -> Option<bool> {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => Some(w.is_parent_window_foreground()),
            NativeWebViewInner::Stub(_) => None,
        }
    }

    /// Resize the WebView overlay to match the window physical pixel dimensions and DPI scale.
    pub fn resize(&mut self, phys_w: u32, phys_h: u32, scale_factor: f64) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.resize(phys_w, phys_h, scale_factor),
            NativeWebViewInner::Stub(s) => s.resize(phys_w, phys_h, scale_factor),
        }
    }

    /// Notify the host WebView that its parent window moved (keeps IME/select popups aligned).
    pub fn notify_window_moved(&self) {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.notify_window_moved(),
            NativeWebViewInner::Stub(_) => {}
        }
    }

    /// Forward a mouse event (physical pixel coordinates relative to client area) to WebView2.
    pub fn forward_mouse_input(
        &mut self,
        kind: WebViewMouseEventKind,
        phys_x: f32,
        phys_y: f32,
        mods: WebViewModifierKeys,
    ) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.forward_mouse_input(kind, phys_x, phys_y, mods),
            NativeWebViewInner::Stub(s) => s.forward_mouse_input(kind, phys_x, phys_y, mods),
        }
    }

    /// Convenience wrapper for forwarding mouse wheel deltas (lines or pixel scroll).
    pub fn forward_wheel(
        &mut self,
        delta_x: f32,
        delta_y: f32,
        phys_x: f32,
        phys_y: f32,
        mods: WebViewModifierKeys,
    ) -> Result<(), String> {
        self.forward_mouse_input(
            WebViewMouseEventKind::Wheel { delta_x, delta_y },
            phys_x,
            phys_y,
            mods,
        )
    }

    /// Forward window activation / focus transitions to the WebView controller.
    pub fn forward_focus(&mut self, focused: bool) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.forward_focus(focused),
            NativeWebViewInner::Stub(s) => s.forward_focus(focused),
        }
    }

    /// Switch the active OS IME back to alphanumeric/English mode when keyboard focus returns
    /// to the non-editable game map stage (Windows IME/TSF; no-op on other platforms).
    pub fn switch_ime_to_alphanumeric(&self) {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.switch_ime_to_alphanumeric(),
            NativeWebViewInner::Stub(_) => {}
        }
    }

    /// Synthesize a left-button release before handing control to the OS modal window drag loop,
    /// preventing WebView2 from staying stuck with a pressed pointer state after dragging.
    pub fn release_pointer_for_window_drag(&mut self, phys_x: f32, phys_y: f32) {
        let _ = self.forward_mouse_input(
            WebViewMouseEventKind::Up(WebViewMouseButton::Left),
            phys_x,
            phys_y,
            WebViewModifierKeys::default(),
        );
    }

    /// Drain pending asynchronous lifecycle / cursor events.
    pub fn poll_events(&mut self) -> Vec<NativeWebViewEvent> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.poll_events(),
            NativeWebViewInner::Stub(s) => s.poll_events(),
        }
    }

    /// Return the latest Win32 `IDC_*` system cursor ID reported by WebView2, if any.
    pub fn last_system_cursor_id(&self) -> Option<u32> {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.last_system_cursor_id(),
            NativeWebViewInner::Stub(_) => None,
        }
    }

    /// Return which backend this host instance is using.
    pub fn backend(&self) -> NativeWebViewBackend {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(_) => NativeWebViewBackend::WindowsDirectComposition,
            NativeWebViewInner::Stub(_) => NativeWebViewBackend::Stub,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_has_sane_dimensions_and_hidden_initial_state() {
        let cfg = NativeWebViewConfig::default();
        assert_eq!(cfg.width, 1280);
        assert_eq!(cfg.height, 800);
        assert_eq!(cfg.scale_factor, 1.0);
        assert!(!cfg.initial_visible);
        assert!(cfg.initial_url.is_none());
    }

    #[test]
    fn cursor_id_mapping_covers_standard_win32_cursors() {
        use winit::window::CursorIcon;
        assert_eq!(system_cursor_id_to_winit(32512), CursorIcon::Default);
        assert_eq!(system_cursor_id_to_winit(32513), CursorIcon::Text);
        assert_eq!(system_cursor_id_to_winit(32644), CursorIcon::EwResize);
        assert_eq!(system_cursor_id_to_winit(32645), CursorIcon::NsResize);
        assert_eq!(system_cursor_id_to_winit(32649), CursorIcon::Pointer);
        assert_eq!(system_cursor_id_to_winit(99999), CursorIcon::Default);
    }

    #[test]
    fn stub_host_tracks_state_and_emits_no_errors() {
        let mut host = NativeWebViewHost::new_stub(NativeWebViewConfig {
            initial_url: Some("http://127.0.0.1:45123/native-shell.html?token=abc".into()),
            initial_visible: false,
            width: 1400,
            height: 900,
            scale_factor: 1.25,
            ..Default::default()
        });
        assert_eq!(host.backend(), NativeWebViewBackend::Stub);
        assert!(host.map_composition_visual_ptr().is_none());
        assert!(!host.is_visible());
        assert!(!host.is_ready());
        host.set_visible(true).unwrap();
        assert!(host.is_visible());
        host.resize(1600, 960, 1.5).unwrap();
        host.navigate("http://127.0.0.1:45123/native-shell.html?token=def")
            .unwrap();
        host.forward_mouse_input(
            WebViewMouseEventKind::Move,
            100.0,
            200.0,
            WebViewModifierKeys::default(),
        )
        .unwrap();
        host.forward_wheel(0.0, -120.0, 100.0, 200.0, WebViewModifierKeys::default())
            .unwrap();
        host.forward_focus(true).unwrap();
        host.notify_window_moved();
        host.commit().unwrap();
        assert!(host.poll_events().is_empty());
    }

    #[test]
    fn frameless_resize_edge_hit_test_and_parser() {
        assert_eq!(WindowResizeEdge::from_dir_str("nw"), Some(WindowResizeEdge::NorthWest));
        assert_eq!(WindowResizeEdge::from_dir_str("SE"), Some(WindowResizeEdge::SouthEast));
        assert_eq!(WindowResizeEdge::from_dir_str("unknown"), None);

        assert_eq!(
            hit_test_resize_edge(2.0, 2.0, 1280, 800, 6.0),
            Some(WindowResizeEdge::NorthWest)
        );
        assert_eq!(
            hit_test_resize_edge(1278.0, 798.0, 1280, 800, 6.0),
            Some(WindowResizeEdge::SouthEast)
        );
        assert_eq!(
            hit_test_resize_edge(640.0, 2.0, 1280, 800, 6.0),
            Some(WindowResizeEdge::North)
        );
        assert_eq!(hit_test_resize_edge(640.0, 400.0, 1280, 800, 6.0), None);
    }

    #[test]
    fn process_crash_rate_limiter_enforces_6_per_60s_window() {
        let mut limiter = ProcessCrashRateLimiter::new(std::time::Duration::from_secs(60), 6);
        let t0 = std::time::Instant::now();
        for i in 0..6u64 {
            assert!(
                limiter.record_and_allow(t0 + std::time::Duration::from_secs(i * 5)),
                "crash #{i} should be allowed"
            );
        }
        assert_eq!(limiter.recent_count(), 6);
        // 7th crash within 60s window must pause auto-recovery.
        assert!(!limiter.record_and_allow(t0 + std::time::Duration::from_secs(55)));
        assert_eq!(limiter.recent_count(), 6);
        // Once oldest crash expires past 60s, recovery is permitted again.
        assert!(limiter.record_and_allow(t0 + std::time::Duration::from_secs(61)));
        assert_eq!(limiter.recent_count(), 6);
    }

    #[test]
    fn windows_webview2_shared_profile_args_and_fallback_dir() {
        // Occlusion / background throttling flags must NOT be present so occluded Launcher
        // windows throttle naturally while sharing one WebView2 environment with Game Windows.
        assert!(!WINDOWS_WEBVIEW2_DEFAULT_ARGS.contains("--disable-backgrounding-occluded-windows"));
        assert!(!WINDOWS_WEBVIEW2_DEFAULT_ARGS.contains("--disable-renderer-backgrounding"));
        assert!(!WINDOWS_WEBVIEW2_DEFAULT_ARGS.contains("--disable-background-timer-throttling"));
        assert!(WINDOWS_WEBVIEW2_DEFAULT_ARGS.contains("--no-proxy-server"));
        assert!(WINDOWS_WEBVIEW2_DEFAULT_ARGS.contains("--overscroll-history-navigation=0"));

        let base = PathBuf::from("/tmp/dmrun-client/webview2");
        assert_eq!(
            fallback_isolated_user_data_dir(&base, "game", 4242),
            base.join("game-4242")
        );
        assert_eq!(
            fallback_isolated_user_data_dir(&base, "launcher", 99),
            base.join("launcher-99")
        );
        assert_eq!(
            fallback_isolated_user_data_dir(&base, "../../bad!tag", 7),
            base.join("badtag-7")
        );
        assert_eq!(
            fallback_isolated_user_data_dir(&base, "!!!", 7),
            base.join("window-7")
        );
    }
}
