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
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::AtomicBool};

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
    /// Whether managed standalone owned OS game windows (`window.open` pool) are enabled.
    /// When `false`, background WebView2 controller pre-warming is skipped.
    pub standalone_game_windows: bool,
    /// Initial dark (`true`) or light (`false`) theme preference for native window chrome
    /// (Windows DWM dark mode, border color, class brush, popout background, Linux GTK fills).
    pub dark_theme: bool,
    /// Shared flag owned by the embedded BYOND `LoopbackBridge` (`ad_active()`).
    /// Subframe `https://` navigation for the BYOND ad splash is allowed ONLY while `true`.
    pub ad_frame_active: Arc<AtomicBool>,
    /// Build-time configured BYOND ad splash URL (from `AdPolicy::compiled().ad_url`).
    pub ad_url: String,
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
            standalone_game_windows: true,
            dark_theme: true,
            ad_frame_active: Arc::new(AtomicBool::new(false)),
            ad_url: dmrun_bridge::ad_gate::AdPolicy::compiled().ad_url,
        }
    }
}

/// Extract a canonical `https://<host>[:port]` origin from `url` (rejecting non-HTTPS
/// schemes, embedded credentials, or missing host).
pub fn extract_https_origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let origin = match parsed.port() {
        Some(p) if p != 443 => format!("https://{host}:{p}"),
        _ => format!("https://{host}"),
    };
    Some(origin)
}

fn is_disallowed_ad_host(host: &str) -> bool {
    let clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    let lower = clean.to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
    {
        return true;
    }
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return match ip.to_canonical() {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || matches!(
                        v4.octets(),
                        [0, ..] | [100, 64..=127, ..] | [192, 0, 0, _] | [240..=255, ..]
                    )
            }
            IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                let is_ula = (seg0 & 0xfe00) == 0xfc00;
                let is_link_local = (seg0 & 0xffc0) == 0xfe80;
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || is_ula
                    || is_link_local
                    || (seg0 & 0xe000) != 0x2000
            }
        };
    }
    false
}

/// Decide whether a subframe (`!is_main_frame`) URI is permitted under the scoped BYOND ad
/// gate.
///
/// Rules:
/// - Returns `false` unconditionally whenever `ad_active` is `false` or `ad_origin` is `None`.
/// - Strictly requires `https://` with no embedded credentials (blocks `http://`, `file://`,
///   `javascript:`, `blob:`, `ws:`, etc.).
/// - Never permits navigating to the local DMRun `app_origin` or loopback/private/LAN hosts
///   (unless explicitly equal to a configured HTTPS `ad_origin`).
pub fn is_allowed_ad_subframe_uri(
    uri: &str,
    ad_origin: Option<&str>,
    app_origin: Option<&str>,
    ad_active: bool,
) -> bool {
    if !ad_active {
        return false;
    }
    let Some(configured_ad_origin) = ad_origin.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(uri_origin) = extract_https_origin(uri) else {
        return false;
    };
    if let Some(app) = app_origin {
        if uri_origin.eq_ignore_ascii_case(app) {
            return false;
        }
    }
    if uri_origin.eq_ignore_ascii_case(configured_ad_origin) {
        return true;
    }
    let Ok(parsed) = url::Url::parse(uri.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    !is_disallowed_ad_host(host)
}

/// Build the WebKitGTK `UserScript` URL allow-list pattern (`"<ad_url>*"`) when `ad_url` is a
/// valid HTTPS URL.
pub fn byond_ad_webkit_allow_pattern(ad_url: &str) -> Option<String> {
    let trimmed = ad_url.trim();
    extract_https_origin(trimmed)?;
    let base = trimmed.split('#').next().unwrap_or(trimmed);
    Some(format!("{base}*"))
}

/// Tiny isolated `gamesplash.html` shim for BOTH Linux WebKitGTK and Windows WebView2.
///
/// Official BYOND `gamesplash.html` posts `'loaded'` to `window.chrome.webview` on
/// `DOMContentLoaded` and waits for the host to invoke `window.loadsplash()`. This self-contained
/// script injects ZERO DMRun tokens and ZERO host IPC: it checks `location.href` against the
/// configured `ad_url`, installs a minimal `window.chrome.webview.postMessage` stub when absent,
/// and invokes `window.loadsplash()` once on load.
pub fn build_byond_gamesplash_shim_js(ad_url: &str) -> Option<String> {
    let trimmed = ad_url.trim();
    extract_https_origin(trimmed)?;
    let base = trimmed.split('#').next().unwrap_or(trimmed);
    let escaped = serde_json::to_string(base).ok()?;
    Some(format!(
        "(function(){{\
try{{\
var p={escaped};\
if(String(location.href||'').indexOf(p)!==0)return;\
var ran=false;\
var fire=function(){{\
if(ran)return;\
try{{if(typeof window.loadsplash==='function'){{ran=true;window.loadsplash();}}}}catch(_){{}}\
}};\
if(!(window.chrome&&window.chrome.webview)){{\
window.chrome=window.chrome||{{}};\
window.chrome.webview={{postMessage:function(m){{if(String(m||'').indexOf('loaded')===0)setTimeout(fire,0);}}}};\
}}\
if(document.readyState==='loading'){{\
document.addEventListener('DOMContentLoaded',function(){{setTimeout(fire,0);}},{{once:true}});\
}}else{{setTimeout(fire,0);}}\
}}catch(_){{}}\
}})();"
    ))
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

/// Authoritative OS-queried pointer button and keyboard modifier snapshot
/// (queried on Windows via `GetAsyncKeyState` with `SM_SWAPBUTTON` for logical mouse buttons
/// and `GetKeyState` for `VK_SHIFT` / `VK_CONTROL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OsPointerState {
    pub left_button: bool,
    pub right_button: bool,
    pub middle_button: bool,
    pub xbutton1: bool,
    pub xbutton2: bool,
    pub shift: bool,
    pub ctrl: bool,
}

/// Build an [`OsPointerState`] from raw physical button states, respecting Windows
/// `GetSystemMetrics(SM_SWAPBUTTON) != 0` so logical left/right buttons match user settings.
#[inline]
pub const fn os_pointer_state_from_raw(
    raw_vk_lbutton_down: bool,
    raw_vk_rbutton_down: bool,
    raw_vk_mbutton_down: bool,
    raw_vk_xbutton1_down: bool,
    raw_vk_xbutton2_down: bool,
    buttons_swapped: bool,
    shift_down: bool,
    ctrl_down: bool,
) -> OsPointerState {
    let (left_button, right_button) = if buttons_swapped {
        (raw_vk_rbutton_down, raw_vk_lbutton_down)
    } else {
        (raw_vk_lbutton_down, raw_vk_rbutton_down)
    };
    OsPointerState {
        left_button,
        right_button,
        middle_button: raw_vk_mbutton_down,
        xbutton1: raw_vk_xbutton1_down,
        xbutton2: raw_vk_xbutton2_down,
        shift: shift_down,
        ctrl: ctrl_down,
    }
}

/// Reconcile cached `winit` pointer button & modifier flags against an authoritative OS snapshot
/// before forwarding a mouse event to WebView2 `SendMouseInput`.
///
/// - Mouse buttons are AND-reconciled (`mods.<btn> && os.<btn>`), immediately clearing any button
///   whose release occurred outside the host HWND (e.g. over a standalone TGUI popout, taskbar,
///   or another monitor) without leaking a held button from an unrelated window or into a queued
///   pre-click `Move`.
/// - The event's own button transition is always preserved: `Down(btn)` / `DoubleClick(btn)` sets
///   `btn = true` (protecting synthetic/RDP or rapid press-release sequences), while `Up(btn)`
///   forces `btn = false` (matching Win32 `WM_*BUTTONUP` `wParam` semantics and synthetic
///   `release_pointer_for_window_drag`).
/// - Keyboard modifiers (`shift`, `ctrl`) trust the authoritative OS queue state directly
///   (`os.shift`, `os.ctrl`) rather than OR'ing with stale cached `winit` flags.
pub fn reconcile_pointer_mods_with_os(
    mods: WebViewModifierKeys,
    kind: WebViewMouseEventKind,
    os: OsPointerState,
) -> WebViewModifierKeys {
    let mut reconciled = WebViewModifierKeys {
        left_button: mods.left_button && os.left_button,
        right_button: mods.right_button && os.right_button,
        middle_button: mods.middle_button && os.middle_button,
        xbutton1: mods.xbutton1 && os.xbutton1,
        xbutton2: mods.xbutton2 && os.xbutton2,
        shift: os.shift,
        ctrl: os.ctrl,
    };
    match kind {
        WebViewMouseEventKind::Down(btn) | WebViewMouseEventKind::DoubleClick(btn) => match btn {
            WebViewMouseButton::Left => reconciled.left_button = true,
            WebViewMouseButton::Right => reconciled.right_button = true,
            WebViewMouseButton::Middle => reconciled.middle_button = true,
            WebViewMouseButton::XButton1 => reconciled.xbutton1 = true,
            WebViewMouseButton::XButton2 => reconciled.xbutton2 = true,
        },
        WebViewMouseEventKind::Up(btn) => match btn {
            WebViewMouseButton::Left => reconciled.left_button = false,
            WebViewMouseButton::Right => reconciled.right_button = false,
            WebViewMouseButton::Middle => reconciled.middle_button = false,
            WebViewMouseButton::XButton1 => reconciled.xbutton1 = false,
            WebViewMouseButton::XButton2 => reconciled.xbutton2 = false,
        },
        WebViewMouseEventKind::Move
        | WebViewMouseEventKind::Leave
        | WebViewMouseEventKind::Wheel { .. } => {}
    }
    reconciled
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

    /// Win32 `WMSZ_*` sub-code combined with `SC_SIZE` in `WM_SYSCOMMAND`.
    pub const fn to_win32_wmsz(self) -> u32 {
        match self {
            Self::West => 1,      // WMSZ_LEFT
            Self::East => 2,      // WMSZ_RIGHT
            Self::North => 3,     // WMSZ_TOP
            Self::NorthWest => 4, // WMSZ_TOPLEFT
            Self::NorthEast => 5, // WMSZ_TOPRIGHT
            Self::South => 6,     // WMSZ_BOTTOM
            Self::SouthWest => 7, // WMSZ_BOTTOMLEFT
            Self::SouthEast => 8, // WMSZ_BOTTOMRIGHT
        }
    }
}

/// Logical min/max bounds for managed standalone game windows (CSS/logical pixels).
pub const MIN_MANAGED_POPOUT_WIDTH: u32 = 240;
pub const MAX_MANAGED_POPOUT_WIDTH: u32 = 2400;
pub const MIN_MANAGED_POPOUT_HEIGHT: u32 = 160;
pub const MAX_MANAGED_POPOUT_HEIGHT: u32 = 1600;

/// Clamp a managed standalone game window's requested logical dimensions to sane bounds.
#[inline]
pub fn clamp_managed_popout_dimensions(width: u32, height: u32) -> (u32, u32) {
    (
        width.clamp(MIN_MANAGED_POPOUT_WIDTH, MAX_MANAGED_POPOUT_WIDTH),
        height.clamp(MIN_MANAGED_POPOUT_HEIGHT, MAX_MANAGED_POPOUT_HEIGHT),
    )
}

/// Parsed creation request from `window.open("about:blank?dmrun_slot=...&token=...")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedPopoutSpec {
    pub slot_id: String,
    pub hidden: bool,
    pub prewarm: bool,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

/// Pure guard controlling whether the host may pre-warm one background standalone popout
/// controller (only in game-overlay mode when `standalone_game_windows` is enabled and no
/// pre-warmed or in-flight controller already exists).
#[inline]
pub const fn should_prewarm_owned_popout(
    ready: bool,
    is_game_overlay: bool,
    standalone_game_windows: bool,
    existing_plus_in_flight: usize,
) -> bool {
    ready && is_game_overlay && standalone_game_windows && existing_plus_in_flight < 1
}

/// Pure guard deciding whether an async pre-warm completion should be retained in the pool
/// or immediately destroyed because generation/mode/setting changed while in flight.
#[inline]
pub const fn should_accept_prewarm_completion(
    init_gen_matches: bool,
    prewarm_gen_matches: bool,
    ready: bool,
    is_game_overlay: bool,
    standalone_game_windows: bool,
) -> bool {
    init_gen_matches
        && prewarm_gen_matches
        && ready
        && is_game_overlay
        && standalone_game_windows
}

/// Pure guard preventing double pre-warming: explicit JS `prewarm=1` slots must NOT trigger a
/// redundant second Rust background pre-warm controller, while live `acquire()` slots (which
/// still pass `hidden=1` until DOM injection + `popout_window_show`) DO replenish the hot spare.
#[inline]
pub const fn should_replenish_prewarm_after_bind(prewarm: bool) -> bool {
    !prewarm
}

/// Compute the centered + cascaded physical screen position `(x, y)` for a managed standalone
/// popout window relative to its owner window's physical rectangle `(left, top, right, bottom)`
/// and DPI scale, offset by `(cascade_index % 6) * 28` logical pixels and clamped inside
/// `virtual_screen = (vx, vy, vw, vh)`.
pub fn compute_cascaded_popout_position(
    owner_rect: (i32, i32, i32, i32),
    owner_scale: f64,
    popout_w_phys: i32,
    popout_h_phys: i32,
    cascade_index: Option<u32>,
    virtual_screen: (i32, i32, i32, i32),
) -> (i32, i32) {
    let scale = if owner_scale.is_finite() && owner_scale > 0.0 {
        owner_scale
    } else {
        1.0
    };
    let (ol, ot, or_, ob) = owner_rect;
    let owner_w = (or_ - ol).max(1);
    let owner_h = (ob - ot).max(1);
    let w = popout_w_phys.max(1);
    let h = popout_h_phys.max(1);
    let step = (cascade_index.unwrap_or(0) % 6) * 28;
    let offset_phys = ((step as f64) * scale).round() as i32;
    let raw_x = ol + (owner_w - w) / 2 + offset_phys;
    let raw_y = ot + (owner_h - h) / 2 + offset_phys;
    let (vx, vy, vw, vh) = virtual_screen;
    if vw <= 0 || vh <= 0 {
        return (raw_x, raw_y);
    }
    let max_x = (vx + vw - w.min(vw)).max(vx);
    let max_y = (vy + vh - h.min(vh)).max(vy);
    (raw_x.clamp(vx, max_x), raw_y.clamp(vy, max_y))
}

/// Win32 `WM_SYSCOMMAND` `wParam` combining `SC_SIZE` (`0xF000`) with `WMSZ_*` for native resize.
#[inline]
pub const fn win32_resize_syscommand(edge: WindowResizeEdge) -> u32 {
    0xF000 | edge.to_win32_wmsz()
}

/// Host commands controlling managed standalone owned game windows (`slot_id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopoutWindowCommand {
    Show {
        slot_id: String,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        focus: bool,
        title: Option<String>,
        cascade_index: Option<u32>,
    },
    Hide {
        slot_id: String,
    },
    SetBounds {
        slot_id: String,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
    },
    SetTitle {
        slot_id: String,
        title: String,
    },
    Focus {
        slot_id: String,
    },
    StartDrag {
        slot_id: String,
    },
    StartResize {
        slot_id: String,
        edge: WindowResizeEdge,
    },
    Close {
        slot_id: String,
    },
    CloseAll,
}

fn is_valid_popout_slot_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 48
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn parse_opt_i32(v: Option<&serde_json::Value>) -> Option<i32> {
    let n = v?.as_f64()?;
    if !n.is_finite() || n.abs() > 32768.0 {
        return None;
    }
    Some(n.round() as i32)
}

fn parse_opt_u32(v: Option<&serde_json::Value>) -> Option<u32> {
    let n = v?.as_f64()?;
    if !n.is_finite() || n <= 0.0 || n > 10000.0 {
        return None;
    }
    Some(n.round() as u32)
}

fn parse_opt_nonneg_u32(v: Option<&serde_json::Value>) -> Option<u32> {
    let n = v?.as_f64()?;
    if !n.is_finite() || n < 0.0 || n > 10000.0 {
        return None;
    }
    Some(n.round() as u32)
}

impl PopoutWindowCommand {
    /// Parse a `native_action` `(action, payload)` emitted by the trusted UI shell.
    pub fn from_action_payload(action: &str, payload: &serde_json::Value) -> Option<Self> {
        let slot_id = payload
            .get("slotId")
            .or_else(|| payload.get("slot_id"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| is_valid_popout_slot_id(s))
            .map(ToOwned::to_owned);
        match action {
            "popout_window_show" => Some(Self::Show {
                slot_id: slot_id?,
                x: parse_opt_i32(payload.get("x")),
                y: parse_opt_i32(payload.get("y")),
                width: parse_opt_u32(payload.get("width")),
                height: parse_opt_u32(payload.get("height")),
                focus: payload
                    .get("focus")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true),
                title: payload
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .map(|s| s.chars().take(160).collect()),
                cascade_index: parse_opt_nonneg_u32(
                    payload
                        .get("cascadeIndex")
                        .or_else(|| payload.get("cascade_index")),
                ),
            }),
            "popout_window_hide" => Some(Self::Hide { slot_id: slot_id? }),
            "popout_window_bounds" => Some(Self::SetBounds {
                slot_id: slot_id?,
                x: parse_opt_i32(payload.get("x")),
                y: parse_opt_i32(payload.get("y")),
                width: parse_opt_u32(payload.get("width")),
                height: parse_opt_u32(payload.get("height")),
            }),
            "popout_window_title" => Some(Self::SetTitle {
                slot_id: slot_id?,
                title: payload
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .chars()
                    .take(160)
                    .collect(),
            }),
            "popout_window_focus" => Some(Self::Focus { slot_id: slot_id? }),
            "popout_window_drag" => Some(Self::StartDrag { slot_id: slot_id? }),
            "popout_window_resize" => {
                let dir = payload
                    .get("dir")
                    .or_else(|| payload.get("edge"))
                    .and_then(serde_json::Value::as_str)?;
                Some(Self::StartResize {
                    slot_id: slot_id?,
                    edge: WindowResizeEdge::from_dir_str(dir)?,
                })
            }
            "popout_window_close" => Some(Self::Close { slot_id: slot_id? }),
            "popout_window_close_all" => Some(Self::CloseAll),
            _ => None,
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
/// immersive dark/light mode, flat border, and subtle drop shadow without breaking DirectComposition).
pub fn apply_frameless_chrome_themed(window: &winit::window::Window, dark: bool) {
    #[cfg(all(target_os = "windows", feature = "webview"))]
    windows_dcomp::apply_frameless_dwm_chrome_themed(window, dark);
    #[cfg(not(all(target_os = "windows", feature = "webview")))]
    let _ = (window, dark);
}

/// Apply platform-specific frameless chrome attributes using dark theme defaults.
pub fn apply_frameless_chrome(window: &winit::window::Window) {
    apply_frameless_chrome_themed(window, true);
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

/// Initiate an OS native window move drag without triggering `winit 0.30`'s Win32
/// `Window::drag_window()` lockup bug (`guard.dragging = true` never cleared when
/// `WM_EXITSIZEMOVE` fails to fire, plus a dangling stack `POINTS` pointer in `PostMessageW`).
///
/// On Windows, checks live primary mouse button state via `GetAsyncKeyState`, calls
/// `ReleaseCapture()`, and posts `WM_SYSCOMMAND(SC_MOVE | HTCAPTION, 0)` directly to the `HWND`.
#[cfg(target_os = "windows")]
pub fn start_native_window_drag(window: &winit::window::Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, ReleaseCapture, VK_LBUTTON, VK_RBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, HTCAPTION, PostMessageW, SC_MOVE, SM_SWAPBUTTON, WM_SYSCOMMAND,
    };

    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    unsafe {
        let primary_vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        if GetAsyncKeyState(i32::from(primary_vk.0)) >= 0 {
            return false;
        }
        let _ = ReleaseCapture();
        PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM((SC_MOVE | HTCAPTION) as usize),
            LPARAM(0),
        )
        .is_ok()
    }
}

/// Initiate an OS native window move drag on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub fn start_native_window_drag(window: &winit::window::Window) -> bool {
    window.drag_window().is_ok()
}

/// Initiate an OS native window edge/corner resize without triggering `winit 0.30`'s Win32
/// `Window::drag_resize_window()` lockup / stale-state bug.
///
/// On Windows, checks live primary mouse button state via `GetSystemMetrics(SM_SWAPBUTTON)` +
/// `GetAsyncKeyState`, calls `ReleaseCapture()`, and posts `WM_SYSCOMMAND(SC_SIZE | WMSZ_*, 0)`
/// directly to the `HWND`.
#[cfg(target_os = "windows")]
pub fn start_native_window_resize(
    window: &winit::window::Window,
    edge: WindowResizeEdge,
) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, ReleaseCapture, VK_LBUTTON, VK_RBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, PostMessageW, SC_SIZE, SM_SWAPBUTTON, WM_SYSCOMMAND,
    };

    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    unsafe {
        let primary_vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        if GetAsyncKeyState(i32::from(primary_vk.0)) >= 0 {
            return false;
        }
        let _ = ReleaseCapture();
        PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM((SC_SIZE | edge.to_win32_wmsz()) as usize),
            LPARAM(0),
        )
        .is_ok()
    }
}

/// Initiate an OS native window edge/corner resize on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub fn start_native_window_resize(
    window: &winit::window::Window,
    edge: WindowResizeEdge,
) -> bool {
    window.drag_resize_window(edge.to_winit()).is_ok()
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
    /// User closed a managed standalone popout OS window (OS close button or Alt+F4).
    /// The OS window has already been hidden (and kept warm in the pool); the UI shell
    /// should close the corresponding game window cleanly.
    PopoutCloseRequested { slot_id: String },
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

/// Extract canonical `http://127.0.0.1:<port>` origin from an initial loopback bridge URL.
#[cfg_attr(not(feature = "webview"), allow(dead_code))]
pub(crate) fn extract_loopback_origin(url: &str) -> Option<String> {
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

/// Extract the per-process loopback bridge auth `token` from an initial shell URL
/// (`http://127.0.0.1:<port>/native-shell.html?token=<tok>`).
#[cfg_attr(not(feature = "webview"), allow(dead_code))]
pub(crate) fn extract_loopback_bridge_token(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    if parsed.scheme() != "http"
        || parsed.host_str() != Some("127.0.0.1")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_none()
    {
        return None;
    }
    parsed
        .query_pairs()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.trim().to_string())
        .filter(|tok| !tok.is_empty())
}

/// Authenticate and parse a shell-initiated managed standalone popout URI:
/// `about:blank?dmrun_slot=<slot_id>&token=<bridge_token>[&hidden=1][&prewarm=1][&w=640&h=520&x=100&y=100]`.
///
/// Only the trusted loopback shell knows `expected_token`, so sandboxed game iframes cannot
/// trigger script-initiated popup windows even when programmatic popouts are enabled.
#[cfg_attr(not(feature = "webview"), allow(dead_code))]
pub(crate) fn parse_managed_popout_slot(
    uri: &str,
    expected_token: Option<&str>,
) -> Option<ManagedPopoutSpec> {
    let expected = expected_token.map(str::trim).filter(|s| !s.is_empty())?;
    let trimmed = uri.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("about:blank?") {
        return None;
    }
    let query_part = trimmed.split_once('?')?.1;
    let query = query_part.split_once('#').map_or(query_part, |(q, _)| q);
    let mut slot_id: Option<String> = None;
    let mut token: Option<String> = None;
    let mut hidden = false;
    let mut prewarm = false;
    let mut width: u32 = 640;
    let mut height: u32 = 520;
    let mut x: Option<i32> = None;
    let mut y: Option<i32> = None;
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "dmrun_slot" => {
                let s = v.trim();
                if is_valid_popout_slot_id(s) {
                    slot_id = Some(s.to_string());
                }
            }
            "token" => {
                token = Some(v.trim().to_string());
            }
            "hidden" => {
                hidden = v == "1" || v.eq_ignore_ascii_case("true");
            }
            "prewarm" => {
                prewarm = v == "1" || v.eq_ignore_ascii_case("true");
            }
            "w" => {
                if let Ok(n) = v.trim().parse::<u32>() {
                    width = n;
                }
            }
            "h" => {
                if let Ok(n) = v.trim().parse::<u32>() {
                    height = n;
                }
            }
            "x" => {
                if let Ok(n) = v.trim().parse::<i32>() {
                    if n.abs() <= 32768 {
                        x = Some(n);
                    }
                }
            }
            "y" => {
                if let Ok(n) = v.trim().parse::<i32>() {
                    if n.abs() <= 32768 {
                        y = Some(n);
                    }
                }
            }
            _ => {}
        }
    }
    let provided = token?;
    if provided.len() != expected.len()
        || provided
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            != 0
    {
        return None;
    }
    let (width, height) = clamp_managed_popout_dimensions(width, height);
    Some(ManagedPopoutSpec {
        slot_id: slot_id?,
        hidden,
        prewarm,
        width,
        height,
        x,
        y,
    })
}

/// Allow same-origin loopback or `about:blank` pop-out windows opened by the trusted DMRun shell
/// (for detaching floating TGUI/browse windows onto a second monitor), while strictly blocking
/// empty, external, cross-port, `file://`, `javascript:`, `data:`, and `about:srcdoc` popups.
#[cfg_attr(not(feature = "webview"), allow(dead_code))]
pub(crate) fn is_allowed_popout_uri(uri: &str, allowed_origin: Option<&str>) -> bool {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "about:blank"
        || lower.starts_with("about:blank?")
        || lower.starts_with("about:blank#")
    {
        return true;
    }
    let Some(expected) = allowed_origin.and_then(extract_loopback_origin) else {
        return false;
    };
    let Some(origin) = extract_loopback_origin(trimmed) else {
        return false;
    };
    origin == expected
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

    /// Update the underlying DirectComposition map visual scale transform without committing,
    /// allowing the caller to coalesce with an immediately following `commit()`.
    pub fn set_map_scale_without_commit(&self, sx: f32, sy: f32) {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => {
                let _ = w.set_map_scale_without_commit(sx, sy);
            }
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

    /// Return whether EITHER the main DMRun window OR any managed owned standalone game window
    /// is currently Windows' active foreground window (used for audio ducking/mute policy so
    /// clicking an owned TGUI window never ducks in-game audio).
    pub fn is_app_window_foreground(&self) -> Option<bool> {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => Some(w.is_app_window_foreground()),
            NativeWebViewInner::Stub(_) => None,
        }
    }

    /// Execute a lifecycle, geometry, or native drag/resize command on a managed standalone
    /// owned game window (`slot_id`).
    pub fn execute_popout_command(&mut self, cmd: PopoutWindowCommand) {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.execute_popout_command(cmd),
            NativeWebViewInner::Stub(_) => {
                let _ = cmd;
            }
        }
    }

    /// Update whether managed standalone owned OS game windows are enabled at runtime.
    /// When disabled, tears down any background pre-warmed popout controller and prevents future
    /// pre-warming; when enabled in game-overlay mode, ensures one pre-warmed slot is ready.
    pub fn set_standalone_game_windows(&mut self, enabled: bool) {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.set_standalone_game_windows(enabled),
            NativeWebViewInner::Stub(s) => s.set_standalone_game_windows(enabled),
        }
    }

    /// Synchronize native OS chrome and owned popout background colors with the active dark/light
    /// theme (`true` = dark, `false` = light).
    pub fn set_theme_dark(&mut self, dark: bool) {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.set_theme_dark(dark),
            NativeWebViewInner::Stub(s) => s.set_theme_dark(dark),
        }
    }

    /// Wire the live BYOND ad-gate active flag (`LoopbackBridge::ad_active()`) so external HTTPS
    /// ad subframes are permitted ONLY while the ad splash is showing.
    pub fn set_ad_frame_active(&mut self, active: Arc<AtomicBool>) {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.set_ad_frame_active(active),
            NativeWebViewInner::Stub(s) => s.set_ad_frame_active(active),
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

    /// Update both the map visual scale transform and WebView overlay bounds in a single
    /// coalesced DirectComposition `Commit()` (falls back to `resize()` on stub backends).
    pub fn resize_with_map_scale(
        &mut self,
        phys_w: u32,
        phys_h: u32,
        scale_factor: f64,
        sx: f32,
        sy: f32,
        force_commit: bool,
    ) -> Result<(), String> {
        match &mut self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => {
                w.resize_with_map_scale(phys_w, phys_h, scale_factor, sx, sy, force_commit)
            }
            NativeWebViewInner::Stub(s) => {
                let _ = (sx, sy, force_commit);
                s.resize(phys_w, phys_h, scale_factor)
            }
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

    /// Query the OS's authoritative mouse button & modifier key state when supported
    /// (Windows `GetAsyncKeyState` with `SM_SWAPBUTTON` + `GetKeyState`; `None` on stub).
    pub fn query_os_pointer_state(&self) -> Option<OsPointerState> {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => Some(w.query_os_pointer_state()),
            NativeWebViewInner::Stub(_) => None,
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

    /// Restore any non-alphanumeric OS IME state previously saved by
    /// [`Self::switch_ime_to_alphanumeric`] when focus moves into a text input or TGUI iframe
    /// (Windows IME/TSF; no-op on other platforms).
    pub fn restore_ime_state(&self) {
        match &self.inner {
            #[cfg(all(target_os = "windows", feature = "webview"))]
            NativeWebViewInner::Windows(w) => w.restore_ime_state(),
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
        assert!(cfg.transparent);
        assert!(cfg.standalone_game_windows);
        assert!(cfg.dark_theme);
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

    #[test]
    fn popout_uri_allowlist_permits_only_about_blank_and_exact_loopback_origin() {
        let origin = "http://127.0.0.1:45123";

        // Allowed: about:blank (trimmed, case-insensitive) and exact same loopback origin.
        assert!(is_allowed_popout_uri("about:blank", Some(origin)));
        assert!(is_allowed_popout_uri("  ABOUT:BLANK  ", Some(origin)));
        assert!(is_allowed_popout_uri("about:blank", None));
        assert!(is_allowed_popout_uri("about:blank?popout=1", Some(origin)));
        assert!(is_allowed_popout_uri("about:blank#tgui", Some(origin)));
        assert!(is_allowed_popout_uri(
            "http://127.0.0.1:45123/native-shell.html?popout=1",
            Some(origin)
        ));
        assert!(is_allowed_popout_uri(
            "http://127.0.0.1:45123/",
            Some("http://127.0.0.1:45123/native-shell.html?token=abc")
        ));

        // Blocked: empty, cross-port, non-loopback host, https, credentials, external, dangerous schemes.
        assert!(!is_allowed_popout_uri("", Some(origin)));
        assert!(!is_allowed_popout_uri("   ", Some(origin)));
        assert!(!is_allowed_popout_uri("http://127.0.0.1:45123/", None));
        assert!(!is_allowed_popout_uri("http://127.0.0.1:9999/", Some(origin)));
        assert!(!is_allowed_popout_uri("http://localhost:45123/", Some(origin)));
        assert!(!is_allowed_popout_uri("http://[::1]:45123/", Some(origin)));
        assert!(!is_allowed_popout_uri("https://127.0.0.1:45123/", Some(origin)));
        assert!(!is_allowed_popout_uri("http://user:pass@127.0.0.1:45123/", Some(origin)));
        assert!(!is_allowed_popout_uri("https://example.com/", Some(origin)));
        assert!(!is_allowed_popout_uri("http://example.com/", Some(origin)));
        assert!(!is_allowed_popout_uri("file:///etc/passwd", Some(origin)));
        assert!(!is_allowed_popout_uri("file:///C:/Windows/win.ini", Some(origin)));
        assert!(!is_allowed_popout_uri("javascript:alert(1)", Some(origin)));
        assert!(!is_allowed_popout_uri("data:text/html,<script>alert(1)</script>", Some(origin)));
        assert!(!is_allowed_popout_uri("about:srcdoc", Some(origin)));
        assert!(!is_allowed_popout_uri("about:blankx", Some(origin)));
        assert!(!is_allowed_popout_uri("blob:http://127.0.0.1:45123/uuid", Some(origin)));
    }

    #[test]
    fn managed_popout_slot_requires_exact_bridge_token_and_valid_slot_id() {
        let token = extract_loopback_bridge_token(
            "http://127.0.0.1:45123/native-shell.html?token=sec_tok_99&mode=ingame",
        )
        .unwrap();
        assert_eq!(token, "sec_tok_99");
        assert!(extract_loopback_bridge_token("https://127.0.0.1:45123/?token=abc").is_none());
        assert!(extract_loopback_bridge_token("http://example.com/?token=abc").is_none());

        let spec = parse_managed_popout_slot(
            "about:blank?dmrun_slot=slot_1&token=sec_tok_99&hidden=1&w=500&h=420&x=120&y=-40",
            Some(&token),
        )
        .unwrap();
        assert_eq!(spec.slot_id, "slot_1");
        assert!(spec.hidden);
        assert!(!spec.prewarm);
        assert_eq!((spec.width, spec.height), (500, 420));
        assert_eq!((spec.x, spec.y), (Some(120), Some(-40)));

        let prewarm_spec = parse_managed_popout_slot(
            "about:blank?dmrun_slot=slot_2&token=sec_tok_99&hidden=1&prewarm=1&w=640&h=520",
            Some(&token),
        )
        .unwrap();
        assert_eq!(prewarm_spec.slot_id, "slot_2");
        assert!(prewarm_spec.hidden);
        assert!(prewarm_spec.prewarm);

        let prewarm_true = parse_managed_popout_slot(
            "about:blank?dmrun_slot=slot_3&token=sec_tok_99&hidden=true&prewarm=TRUE",
            Some(&token),
        )
        .unwrap();
        assert!(prewarm_true.hidden);
        assert!(prewarm_true.prewarm);

        let prewarm_false = parse_managed_popout_slot(
            "about:blank?dmrun_slot=slot_4&token=sec_tok_99&hidden=1&prewarm=0",
            Some(&token),
        )
        .unwrap();
        assert!(prewarm_false.hidden);
        assert!(!prewarm_false.prewarm);

        // Wrong token, missing token, bad slot id, or wrong scheme are strictly rejected.
        assert!(parse_managed_popout_slot(
            "about:blank?dmrun_slot=slot_1&token=wrong_tok!",
            Some(&token)
        )
        .is_none());
        assert!(parse_managed_popout_slot("about:blank?dmrun_slot=slot_1", Some(&token)).is_none());
        assert!(parse_managed_popout_slot(
            "about:blank?dmrun_slot=../bad&token=sec_tok_99",
            Some(&token)
        )
        .is_none());
        assert!(parse_managed_popout_slot(
            "http://127.0.0.1:45123/?dmrun_slot=slot_1&token=sec_tok_99",
            Some(&token)
        )
        .is_none());
    }

    #[test]
    fn popout_window_command_parses_all_actions_and_rejects_invalid_slots() {
        let show = PopoutWindowCommand::from_action_payload(
            "popout_window_show",
            &serde_json::json!({
                "slotId": "slot_2",
                "x": 100,
                "y": 80,
                "width": 520,
                "height": 440,
                "focus": false,
                "title": "Chem Dispenser",
                "cascadeIndex": 3
            }),
        )
        .unwrap();
        assert_eq!(
            show,
            PopoutWindowCommand::Show {
                slot_id: "slot_2".into(),
                x: Some(100),
                y: Some(80),
                width: Some(520),
                height: Some(440),
                focus: false,
                title: Some("Chem Dispenser".into()),
                cascade_index: Some(3),
            }
        );

        let show_zero_cascade = PopoutWindowCommand::from_action_payload(
            "popout_window_show",
            &serde_json::json!({
                "slotId": "slot_3",
                "cascade_index": 0
            }),
        )
        .unwrap();
        assert_eq!(
            show_zero_cascade,
            PopoutWindowCommand::Show {
                slot_id: "slot_3".into(),
                x: None,
                y: None,
                width: None,
                height: None,
                focus: true,
                title: None,
                cascade_index: Some(0),
            }
        );

        let resize = PopoutWindowCommand::from_action_payload(
            "popout_window_resize",
            &serde_json::json!({ "slotId": "slot_2", "dir": "se" }),
        )
        .unwrap();
        assert_eq!(
            resize,
            PopoutWindowCommand::StartResize {
                slot_id: "slot_2".into(),
                edge: WindowResizeEdge::SouthEast,
            }
        );
        assert_eq!(WindowResizeEdge::SouthEast.to_win32_wmsz(), 8);
        assert_eq!(
            PopoutWindowCommand::from_action_payload("popout_window_close_all", &serde_json::json!({})),
            Some(PopoutWindowCommand::CloseAll)
        );
        assert!(PopoutWindowCommand::from_action_payload(
            "popout_window_drag",
            &serde_json::json!({ "slotId": "bad/slot" })
        )
        .is_none());
    }

    #[test]
    fn win32_resize_syscommand_maps_all_eight_edges_to_sc_size_wmsz() {
        let cases = [
            (WindowResizeEdge::West, 0xF001),
            (WindowResizeEdge::East, 0xF002),
            (WindowResizeEdge::North, 0xF003),
            (WindowResizeEdge::NorthWest, 0xF004),
            (WindowResizeEdge::NorthEast, 0xF005),
            (WindowResizeEdge::South, 0xF006),
            (WindowResizeEdge::SouthWest, 0xF007),
            (WindowResizeEdge::SouthEast, 0xF008),
        ];
        for (edge, expected) in cases {
            assert_eq!(win32_resize_syscommand(edge), expected);
        }
    }

    #[test]
    fn cascaded_popout_position_centers_on_owner_monitor_with_dpi_and_virtual_clamp() {
        // Secondary 150%-DPI monitor placed to the right of primary 1080p monitor.
        let virtual_screen = (0, 0, 4480, 1440);
        let owner_rect = (2000, 100, 3920, 1180); // 1920x1080 phys on secondary monitor
        // 640x520 logical @ 1.5x = 960x780 phys.
        assert_eq!(
            compute_cascaded_popout_position(owner_rect, 1.5, 960, 780, None, virtual_screen),
            (2480, 250)
        );
        assert_eq!(
            compute_cascaded_popout_position(owner_rect, 1.5, 960, 780, Some(0), virtual_screen),
            (2480, 250)
        );
        // Step 1: 28 * 1.5 = 42 phys px offset.
        assert_eq!(
            compute_cascaded_popout_position(owner_rect, 1.5, 960, 780, Some(1), virtual_screen),
            (2522, 292)
        );
        // Step 6 wraps mod 6 back to 0.
        assert_eq!(
            compute_cascaded_popout_position(owner_rect, 1.5, 960, 780, Some(6), virtual_screen),
            (2480, 250)
        );
        // Negative-coordinate monitor to the left of primary stays on left monitor.
        let left_vs = (-1920, 0, 3840, 1080);
        let left_owner = (-1820, 100, -100, 980); // 1720x880
        assert_eq!(
            compute_cascaded_popout_position(left_owner, 1.0, 640, 520, Some(2), left_vs),
            (-1280 + 56, 280 + 56)
        );
        // Oversized cascade near right/bottom edge clamps within virtual screen.
        let near_edge = (3800, 900, 4480, 1440);
        let (cx, cy) =
            compute_cascaded_popout_position(near_edge, 1.5, 960, 780, Some(5), virtual_screen);
        assert!(cx <= 4480 - 960);
        assert!(cy <= 1440 - 780);
    }

    #[test]
    fn prewarm_guards_block_launcher_disabled_stale_gen_and_hidden_double_prewarm() {
        // Launcher (`is_game_overlay == false`) never pre-warms.
        assert!(!should_prewarm_owned_popout(true, false, true, 0));
        // Disabled standalone windows never pre-warm.
        assert!(!should_prewarm_owned_popout(true, true, false, 0));
        // Not ready or already having a pre-warmed / in-flight slot never pre-warms.
        assert!(!should_prewarm_owned_popout(false, true, true, 0));
        assert!(!should_prewarm_owned_popout(true, true, true, 1));
        // Game overlay + enabled + ready + empty pool -> pre-warm!
        assert!(should_prewarm_owned_popout(true, true, true, 0));

        // Pre-warm completion rejects generation mismatch, disablement, or teardown.
        assert!(should_accept_prewarm_completion(true, true, true, true, true));
        assert!(!should_accept_prewarm_completion(false, true, true, true, true));
        assert!(!should_accept_prewarm_completion(true, false, true, true, true));
        assert!(!should_accept_prewarm_completion(true, true, true, true, false));
        assert!(!should_accept_prewarm_completion(true, true, true, false, true));

        // Explicit JS `prewarm=1` slot does NOT replenish a redundant 2nd Rust prewarm controller,
        // whereas a live `acquire()` slot (`hidden=1`, `prewarm=false`) DOES replenish the hot spare!
        assert!(!should_replenish_prewarm_after_bind(true));
        assert!(should_replenish_prewarm_after_bind(false));
        let live_spec = parse_managed_popout_slot(
            "about:blank?dmrun_slot=slot_live&token=tok1&hidden=1&w=640&h=520",
            Some("tok1"),
        )
        .unwrap();
        assert!(live_spec.hidden);
        assert!(!live_spec.prewarm);
        assert!(should_replenish_prewarm_after_bind(live_spec.prewarm));
        let js_prewarm_spec = parse_managed_popout_slot(
            "about:blank?dmrun_slot=slot_warm&token=tok1&hidden=1&prewarm=1&w=640&h=520",
            Some("tok1"),
        )
        .unwrap();
        assert!(js_prewarm_spec.hidden);
        assert!(js_prewarm_spec.prewarm);
        assert!(!should_replenish_prewarm_after_bind(js_prewarm_spec.prewarm));

        // Stub host tracks standalone_game_windows & dark_theme runtime toggles cleanly.
        let mut host = NativeWebViewHost::new_stub(NativeWebViewConfig {
            standalone_game_windows: false,
            dark_theme: false,
            ..Default::default()
        });
        host.set_standalone_game_windows(true);
        host.set_theme_dark(true);
        let flag = Arc::new(AtomicBool::new(true));
        host.set_ad_frame_active(Arc::clone(&flag));
        assert!(flag.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn scoped_ad_subframe_policy_blocks_when_inactive_and_enforces_https_only() {
        let ad_origin = extract_https_origin("https://www.byond.com/rsc/gamesplash.html");
        assert_eq!(ad_origin.as_deref(), Some("https://www.byond.com"));
        let app_origin = Some("http://127.0.0.1:41234");

        // Strictly blocked whenever ad_active == false.
        assert!(!is_allowed_ad_subframe_uri(
            "https://www.byond.com/rsc/gamesplash.html?time=1&url=byond%3A%2F%2F1.2.3.4%3A7777",
            ad_origin.as_deref(),
            app_origin,
            false
        ));

        // Allowed for configured HTTPS ad origin and HTTPS ad subframes while ad_active == true.
        assert!(is_allowed_ad_subframe_uri(
            "https://www.byond.com/rsc/gamesplash.html?time=1&url=byond%3A%2F%2F1.2.3.4%3A7777",
            ad_origin.as_deref(),
            app_origin,
            true
        ));
        assert!(is_allowed_ad_subframe_uri(
            "https://cdn.example-ads.net/banner.html",
            ad_origin.as_deref(),
            app_origin,
            true
        ));

        // Always block non-HTTPS, file, javascript, loopback, private LAN, and credentials.
        for bad in [
            "http://www.byond.com/rsc/gamesplash.html",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://127.0.0.1:8080/secret",
            "https://localhost:443/local",
            "https://192.168.1.1/router",
            "https://10.0.0.1/internal",
            "https://user:pass@www.byond.com/rsc/gamesplash.html",
        ] {
            assert!(
                !is_allowed_ad_subframe_uri(bad, ad_origin.as_deref(), app_origin, true),
                "expected {bad} to be blocked"
            );
        }

        // Shim generator produces isolated JS scoped strictly to ad_url with zero DMRun tokens.
        let shim =
            build_byond_gamesplash_shim_js("https://www.byond.com/rsc/gamesplash.html").unwrap();
        assert!(shim.contains("https://www.byond.com/rsc/gamesplash.html"));
        assert!(shim.contains("loadsplash"));
        assert!(!shim.contains("dmrun_tok"));
        assert_eq!(
            byond_ad_webkit_allow_pattern("https://www.byond.com/rsc/gamesplash.html").as_deref(),
            Some("https://www.byond.com/rsc/gamesplash.html*")
        );
        assert!(build_byond_gamesplash_shim_js("http://insecure.example/ad.html").is_none());
    }

    #[test]
    fn os_pointer_state_respects_windows_swapped_mouse_buttons() {
        let normal = os_pointer_state_from_raw(true, false, true, false, true, false, true, false);
        assert!(normal.left_button);
        assert!(!normal.right_button);
        assert!(normal.middle_button);
        assert!(!normal.xbutton1);
        assert!(normal.xbutton2);
        assert!(normal.shift);
        assert!(!normal.ctrl);

        // When SM_SWAPBUTTON != 0 (left-handed mouse), physical VK_LBUTTON maps to logical right
        // and physical VK_RBUTTON maps to logical left.
        let swapped = os_pointer_state_from_raw(true, false, false, true, false, true, false, true);
        assert!(!swapped.left_button);
        assert!(swapped.right_button);
        assert!(!swapped.middle_button);
        assert!(swapped.xbutton1);
        assert!(!swapped.xbutton2);
        assert!(!swapped.shift);
        assert!(swapped.ctrl);
    }

    #[test]
    fn reconcile_pointer_mods_clears_stale_buttons_and_modifiers_while_preserving_transitions() {
        // Stale right_button, left_button, ctrl, shift left behind after outside release.
        let stale = WebViewModifierKeys {
            left_button: true,
            right_button: true,
            middle_button: true,
            xbutton1: true,
            xbutton2: true,
            shift: true,
            ctrl: true,
        };
        let os_none = OsPointerState::default();

        // 1. Move / Wheel / Leave immediately clear all stale buttons and modifiers.
        assert_eq!(
            reconcile_pointer_mods_with_os(stale, WebViewMouseEventKind::Move, os_none),
            WebViewModifierKeys::default()
        );
        assert_eq!(
            reconcile_pointer_mods_with_os(
                stale,
                WebViewMouseEventKind::Wheel {
                    delta_x: 0.0,
                    delta_y: 120.0,
                },
                os_none,
            ),
            WebViewModifierKeys::default()
        );
        assert_eq!(
            reconcile_pointer_mods_with_os(stale, WebViewMouseEventKind::Leave, os_none),
            WebViewModifierKeys::default()
        );

        // 2. Down(Left) preserves left_button even if OS async state lags, while clearing stale
        //    right_button/middle_button/ctrl/shift so left-click is never swallowed or Ctrl-clicked.
        let on_left_down = reconcile_pointer_mods_with_os(
            stale,
            WebViewMouseEventKind::Down(WebViewMouseButton::Left),
            os_none,
        );
        assert_eq!(
            on_left_down,
            WebViewModifierKeys {
                left_button: true,
                ..Default::default()
            }
        );

        // 3. Genuine chorded press (right_button is actually held in both mods and OS) stays held.
        let chorded = reconcile_pointer_mods_with_os(
            WebViewModifierKeys {
                left_button: true,
                right_button: true,
                ..Default::default()
            },
            WebViewMouseEventKind::Down(WebViewMouseButton::Left),
            OsPointerState {
                left_button: true,
                right_button: true,
                ..Default::default()
            },
        );
        assert!(chorded.left_button);
        assert!(chorded.right_button);

        // 4. Up(Left) always clears left_button even when physical LMB is still down
        //    (e.g. synthetic release_pointer_for_window_drag or rapid re-press).
        let on_left_up = reconcile_pointer_mods_with_os(
            WebViewModifierKeys {
                left_button: true,
                ..Default::default()
            },
            WebViewMouseEventKind::Up(WebViewMouseButton::Left),
            OsPointerState {
                left_button: true,
                ..Default::default()
            },
        );
        assert!(!on_left_up.left_button);

        // 5. Queued pre-click Move (mods.left_button = false) does not prematurely inject LMB
        //    when flushed right before Down(Left), while live OS Shift/Ctrl still propagate when
        //    WebView2 owns keyboard focus (cached mods.shift/ctrl = false).
        let pre_click_move = reconcile_pointer_mods_with_os(
            WebViewModifierKeys::default(),
            WebViewMouseEventKind::Move,
            OsPointerState {
                left_button: true,
                shift: true,
                ctrl: true,
                ..Default::default()
            },
        );
        assert!(!pre_click_move.left_button);
        assert!(pre_click_move.shift);
        assert!(pre_click_move.ctrl);
    }
}
