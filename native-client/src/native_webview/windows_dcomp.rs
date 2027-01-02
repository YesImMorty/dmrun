//! Windows 11 Hardware-Composited Transparent Single-WebView Host via DirectComposition
//! (`IDCompositionDevice` + `ICoreWebView2CompositionController`).
//!
//! Visual tree attached to the single `winit` top-level `HWND` (ZERO child HWNDs, ZERO airspace):
//! ```text
//! IDCompositionTarget (CreateTargetForHwnd(hwnd, true))
//!   └── root_visual (IDCompositionVisual)
//!         ├── [bottom] map_visual  ──► wgpu DX12 SurfaceTargetUnsafe::CompositionVisual
//!         └── [top]    ui_visual   ──► ICoreWebView2CompositionController::SetRootVisualTarget
//!                                      DefaultBackgroundColor = (0, 0, 0, 0) (DWM per-pixel alpha)
//! ```
//!
//! Input model:
//! - **Launcher mode (`visible = false`)**: WebView2 is hidden and Win32 focus stays on the
//!   parent `winit` HWND so `egui` receives 100% of keyboard/mouse events on the bottom visual.
//! - **In-Game mode (`visible = true`)**: `winit` forwards pointer/wheel events via
//!   [`WindowsDCompHost::forward_mouse_input`] (`SendMouseInput`) in physical pixels matching
//!   `COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS`. WebView2 natively owns IME/keyboard focus for
//!   chat/TGUI inputs, while `#stage` in `native-shell.ts` forwards bare-map clicks/hover/keys
//!   back to Rust over the loopback WebSocket bridge.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    ContextMenuRequestedEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    CursorChangedEventHandler, FocusChangedEventHandler, MoveFocusRequestedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, ProcessFailedEventHandler, TrySuspendCompletedHandler,
    WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionScaleTransform,
    IDCompositionTarget, IDCompositionTransform, IDCompositionVisual, IDCompositionVisual2,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::Ime::{
    IMC_SETCONVERSIONMODE, IMC_SETOPENSTATUS, IME_CMODE_FULLSHAPE, IME_CMODE_NATIVE,
    ImmGetDefaultIMEWnd,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, ReleaseCapture, SetFocus, VK_CONTROL, VK_LBUTTON, VK_MBUTTON,
    VK_MENU, VK_RBUTTON, VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2,
};
#[cfg(target_pointer_width = "64")]
use windows::Win32::UI::WindowsAndMessaging::SetClassLongPtrW;
#[cfg(target_pointer_width = "32")]
use windows::Win32::UI::WindowsAndMessaging::SetClassLongW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumChildWindows, GCLP_HBRBACKGROUND,
    GUITHREADINFO, GWL_STYLE, GWLP_USERDATA, GetClientRect, GetForegroundWindow, GetGUIThreadInfo,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    HTCAPTION, HWND_TOP, IDC_ARROW, IsZoomed, LoadCursorW, MINMAXINFO, PostMessageW,
    RegisterClassExW, SC_MOVE, SC_SIZE, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SMTO_ABORTIFHUNG, SMTO_NORMAL, SW_HIDE, SW_RESTORE,
    SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageTimeoutW, SendNotifyMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowLongW, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE,
    WM_CLOSE,
    WM_DPICHANGED, WM_GETMINMAXINFO, WM_IME_CONTROL, WM_MOVE, WM_NCCALCSIZE, WM_NCDESTROY,
    WM_SIZE, WM_SYSCOMMAND, WNDCLASSEXW, WS_CLIPCHILDREN, WS_MAXIMIZE, WS_POPUP, WS_SYSMENU,
    WS_THICKFRAME,
};
use windows_core::{BOOL, HSTRING, IUnknown, Interface, PCWSTR, PWSTR};

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> *mut c_void;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lpmodulename: *const u16) -> *mut c_void;
}

/// Process-lifetime Win32 solid brush matching the dark flat game canvas (`#181818` -> `0x00181818`).
fn dark_game_background_brush() -> isize {
    static BRUSH: OnceLock<isize> = OnceLock::new();
    *BRUSH.get_or_init(|| {
        const COLORREF: u32 = 0x0018_1818;
        unsafe { CreateSolidBrush(COLORREF) as isize }
    })
}

/// Process-lifetime Win32 solid brush matching the dark launcher surface (`#12151e` -> `0x001E1512`).
fn dark_launcher_background_brush() -> isize {
    static BRUSH: OnceLock<isize> = OnceLock::new();
    *BRUSH.get_or_init(|| {
        // Win32 COLORREF is 0x00BBGGRR -> `#12151e`.
        const COLORREF: u32 = 0x001E_1512;
        unsafe { CreateSolidBrush(COLORREF) as isize }
    })
}

/// Process-lifetime Win32 solid brush matching the light flat surface (`#dedede` -> `0x00DEDEDE`).
fn light_window_background_brush() -> isize {
    static BRUSH: OnceLock<isize> = OnceLock::new();
    *BRUSH.get_or_init(|| {
        const COLORREF: u32 = 0x00DE_DEDE;
        unsafe { CreateSolidBrush(COLORREF) as isize }
    })
}

#[inline]
fn window_background_brush(dark: bool, is_game: bool) -> isize {
    if !dark {
        light_window_background_brush()
    } else if is_game {
        dark_game_background_brush()
    } else {
        dark_launcher_background_brush()
    }
}

#[inline]
const fn dwm_flat_border_color(dark: bool) -> u32 {
    if dark {
        // `#3c3c3c` in Win32 COLORREF (`0x00BBGGRR`).
        0x003C_3C3C
    } else {
        // `#b5b5b5` in Win32 COLORREF (`0x00BBGGRR`).
        0x00B5_B5B5
    }
}

#[inline]
const fn owned_popout_bg_color(dark: bool) -> COREWEBVIEW2_COLOR {
    if dark {
        // `#181818`
        COREWEBVIEW2_COLOR {
            A: 255,
            R: 24,
            G: 24,
            B: 24,
        }
    } else {
        // `#dedede`
        COREWEBVIEW2_COLOR {
            A: 255,
            R: 222,
            G: 222,
            B: 222,
        }
    }
}

fn install_window_class_background(hwnd: HWND, dark: bool, is_game: bool) {
    let brush = window_background_brush(dark, is_game);
    if brush == 0 {
        return;
    }
    unsafe {
        #[cfg(target_pointer_width = "64")]
        {
            let _ = SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush);
        }
        #[cfg(target_pointer_width = "32")]
        {
            let _ = SetClassLongW(hwnd, GCLP_HBRBACKGROUND, brush as i32);
        }
    }
}

fn apply_dwm_theme_attributes(hwnd: HWND, dark: bool) {
    unsafe {
        let dark_mode = BOOL(i32::from(dark));
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark_mode).cast(),
            std::mem::size_of::<BOOL>() as u32,
        );
        let border_color: u32 = dwm_flat_border_color(dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::from_ref(&border_color).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Query the live Win32 client-area physical pixel dimensions via `GetClientRect(hwnd)`.
pub fn client_rect_physical_size(hwnd: HWND) -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect).ok()?;
    }
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w > 0 && h > 0 {
        Some((w, h))
    } else {
        None
    }
}

/// Query the live Win32 client-area physical pixel dimensions for a `winit` window.
pub fn client_rect_physical_size_for_window(window: &winit::window::Window) -> Option<(u32, u32)> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return None;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    let (w, h) = client_rect_physical_size(hwnd)?;
    Some((w as u32, h as u32))
}

/// Immediately hide a Win32 HWND via `ShowWindow(hwnd, SW_HIDE)` before tearing down
/// DirectComposition / WebView2 visuals so the raw HWND background can never flash white.
pub fn hide_hwnd_before_close(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Immediately hide a `winit` Win32 window before fast quit / close teardown.
pub fn hide_window_before_close(window: &winit::window::Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    hide_hwnd_before_close(HWND(h.hwnd.get() as *mut c_void));
}

/// Configure Windows 11 class background brush, DWM rounded corners, immersive dark/light
/// frame, flat 1px border (`#3c3c3c` dark / `#b5b5b5` light), and subtle drop shadow on a
/// frameless (`with_decorations(false)`) `winit` HWND.
pub fn apply_frameless_dwm_chrome_themed(window: &winit::window::Window, dark: bool) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    install_window_class_background(hwnd, dark, true);
    apply_dwm_theme_attributes(hwnd, dark);
    unsafe {
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            std::mem::size_of_val(&corner) as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

/// Configure Windows 11 frameless DWM chrome using dark theme defaults.
pub fn apply_frameless_dwm_chrome(window: &winit::window::Window) {
    apply_frameless_dwm_chrome_themed(window, true);
}

/// Reset frameless DWM frame-extension margins when restoring a standard decorated Win32 window
/// (e.g., when WebView2 initialization fails and the app falls back to a decorated `egui` window).
pub fn reset_frameless_dwm_chrome(window: &winit::window::Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    unsafe {
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 0,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Clear `WS_MAXIMIZE` before entering borderless fullscreen on a frameless (`with_decorations(false)`)
/// `winit` window. Without this, `winit`'s `WM_NCCALCSIZE` still sees `IsZoomed(hwnd) == true` and
/// clamps the client rect to `rcWork` (screen minus taskbar) while the outer HWND covers `rcMonitor`
/// above the taskbar — making the taskbar visible through a transparent strip yet unclickable.
pub fn clear_maximized_before_fullscreen(window: &winit::window::Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        let max_bit = WS_MAXIMIZE.0 as i32;
        if (style & max_bit) != 0 {
            let _ = SetWindowLongW(hwnd, GWL_STYLE, style & !max_bit);
        }
    }
}

/// Synchronize Windows 11 DWM rounded corners, frame extension margins, and full-monitor client
/// bounds when entering or leaving borderless fullscreen on a frameless DirectComposition HWND.
pub fn sync_fullscreen_dwm_chrome(window: &winit::window::Window, fullscreen: bool) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    unsafe {
        let corner = if fullscreen {
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            std::mem::size_of_val(&corner) as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: if fullscreen { 0 } else { 1 },
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        if fullscreen {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let max_bit = WS_MAXIMIZE.0 as i32;
            if (style & max_bit) != 0 {
                let _ = SetWindowLongW(hwnd, GWL_STYLE, style & !max_bit);
            }
            if let Some(monitor) = window.current_monitor().or_else(|| window.primary_monitor()) {
                let pos = monitor.position();
                let size = monitor.size();
                if size.width > 0 && size.height > 0 {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOP),
                        pos.x,
                        pos.y,
                        size.width as i32,
                        size.height as i32,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                }
            }
        } else {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

use super::{
    MIN_MANAGED_POPOUT_HEIGHT, MIN_MANAGED_POPOUT_WIDTH, ManagedPopoutSpec, NativeWebViewConfig,
    NativeWebViewEvent, OsPointerState, PopoutWindowCommand, ProcessCrashRateLimiter,
    WINDOWS_WEBVIEW2_DEFAULT_ARGS, WebViewModifierKeys, WebViewMouseButton, WebViewMouseEventKind,
    clamp_managed_popout_dimensions, compute_cascaded_popout_position, default_user_data_dir,
    extract_loopback_bridge_token, fallback_isolated_user_data_dir, os_pointer_state_from_raw,
    parse_managed_popout_slot, reconcile_pointer_mods_with_os, should_accept_prewarm_completion,
    should_prewarm_owned_popout, should_replenish_prewarm_after_bind,
};

/// `HRESULT_FROM_WIN32(ERROR_INVALID_STATE)` (`0x8007139F`): returned when another running
/// WebView2 instance holds the shared `user_data_dir` with incompatible environment options
/// or runtime version.
const HRESULT_ERROR_INVALID_STATE_RAW: i32 = 0x8007_139Fu32 as i32;

const XBUTTON1_DATA: u32 = 1;
const XBUTTON2_DATA: u32 = 2;

// Win32 `immdev.h` `WM_IME_CONTROL` query commands (not re-exported by `windows` crate metadata;
// `IMC_SETCONVERSIONMODE = 0x0002` and `IMC_SETOPENSTATUS = 0x0006` come from `Win32::UI::Input::Ime`).
const IMC_GETCONVERSIONMODE: usize = 0x0001;
const IMC_GETOPENSTATUS: usize = 0x0005;
const IME_SEND_TIMEOUT_MS: u32 = 3;

const PROCESS_FAILED_WINDOW: Duration = Duration::from_secs(60);
const PROCESS_FAILED_MAX_RECOVERIES: usize = 6;
/// Safety upper bound for suppressing synchronous `SendMouseInput`/`MoveFocus` calls while
/// WebView2 is reloading after a GPU/renderer `ProcessFailed` event (cleared immediately on
/// `NavigationCompleted` or `finish_composition_setup`).
const PROCESS_RECOVERY_INPUT_SUPPRESS: Duration = Duration::from_secs(5);

enum PendingContent {
    Url(String),
    Html(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SavedImeState {
    open_status: Option<usize>,
    conv_mode: Option<usize>,
}

struct PrewarmedPopout {
    hwnd: HWND,
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    last_bounds: (i32, i32),
}

struct ManagedPopoutWindow {
    #[allow(dead_code)]
    slot_id: String,
    hwnd: HWND,
    controller: ICoreWebView2Controller,
    #[allow(dead_code)]
    webview: ICoreWebView2,
    last_bounds: (i32, i32),
    destroying: bool,
}

struct PopoutWndUserData {
    state: Weak<RefCell<AsyncWebViewState>>,
    hwnd_key: isize,
}

struct AsyncWebViewState {
    owner_hwnd: HWND,
    dcomp_device: IDCompositionDesktopDevice,
    ui_visual: IDCompositionVisual,
    env: Option<ICoreWebView2Environment>,
    comp_controller: Option<ICoreWebView2CompositionController>,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    user_data_dir: PathBuf,
    fallback_profile_tag: String,
    used_isolated_user_data_fallback: bool,
    init_generation: u64,
    browser_args: String,
    last_url: Option<String>,
    allowed_origin: Option<String>,
    bridge_token: Option<String>,
    ad_frame_active: Arc<AtomicBool>,
    ad_url: String,
    ad_origin: Option<String>,
    is_game_overlay: bool,
    standalone_game_windows: bool,
    dark_theme: bool,
    prewarm_generation: u64,
    pending_content: Option<PendingContent>,
    pending_scripts: VecDeque<String>,
    visible: bool,
    suspend_requested: bool,
    webview_has_focus: bool,
    width: u32,
    height: u32,
    scale_factor: f64,
    applied_bounds_and_scale: Option<(u32, u32, u64)>,
    enable_devtools: bool,
    ready: bool,
    recovering: bool,
    input_suppressed_until: Option<Instant>,
    gpu_health_check_needed: Arc<AtomicBool>,
    dcomp_commit_failed: Arc<AtomicBool>,
    crash_limiter: ProcessCrashRateLimiter,
    last_system_cursor_id: Option<u32>,
    saved_ime_states: Vec<(isize, SavedImeState)>,
    ime_forced_alphanumeric: bool,
    events: VecDeque<NativeWebViewEvent>,
    managed_popouts: HashMap<String, ManagedPopoutWindow>,
    hwnd_to_slot: HashMap<isize, String>,
    prewarmed_popouts: VecDeque<PrewarmedPopout>,
    prewarm_in_flight: usize,
}

/// Hardware-composited Windows 11 DirectComposition + WebView2 CompositionController host.
pub struct WindowsDCompHost {
    hwnd: HWND,
    dcomp_device: IDCompositionDesktopDevice,
    dcomp_target: Option<IDCompositionTarget>,
    _root_visual: IDCompositionVisual,
    map_visual: IDCompositionVisual,
    map_scale_transform: Option<IDCompositionScaleTransform>,
    last_map_scale: Cell<(u32, u32)>,
    _ui_visual: IDCompositionVisual,
    gpu_health_check_needed: Arc<AtomicBool>,
    dcomp_commit_failed: Arc<AtomicBool>,
    state: Rc<RefCell<AsyncWebViewState>>,
}

impl WindowsDCompHost {
    /// Synchronously build the DirectComposition 2-visual tree on `window`'s HWND and
    /// kick off non-blocking WebView2 CompositionController initialization on the UI thread.
    pub fn attach_to_winit_window(
        window: &winit::window::Window,
        config: NativeWebViewConfig,
    ) -> Result<Self, String> {
        let hwnd = match window
            .window_handle()
            .map_err(|e| format!("winit window_handle failed: {e}"))?
            .as_raw()
        {
            RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as *mut c_void),
            other => return Err(format!("expected Win32 RawWindowHandle, got {other:?}")),
        };
        Self::attach_to_hwnd(hwnd, config)
    }

    /// Lower-level entry point taking a raw Win32 `HWND`.
    pub fn attach_to_hwnd(hwnd: HWND, config: NativeWebViewConfig) -> Result<Self, String> {
        // WebView2 requires STA COM on the UI thread; ignore RPC_E_CHANGED_MODE if already initialized.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }

        // Ensure class background brush and DWM theme match the configured theme & window mode.
        install_window_class_background(hwnd, config.dark_theme, config.transparent);
        apply_dwm_theme_attributes(hwnd, config.dark_theme);

        // 1. DirectComposition2 desktop device, HWND target, and 2-visual tree (bottom=map, top=UI).
        let dcomp_device: IDCompositionDesktopDevice = unsafe {
            DCompositionCreateDevice2(None::<&IUnknown>)
                .map_err(|e| format!("DCompositionCreateDevice2 failed: {e}"))?
        };
        let dcomp_target: IDCompositionTarget = unsafe {
            dcomp_device
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("IDCompositionDesktopDevice::CreateTargetForHwnd failed: {e}"))?
        };
        let root_v2: IDCompositionVisual2 = unsafe {
            dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual(root) failed: {e}"))?
        };
        let map_v2: IDCompositionVisual2 = unsafe {
            dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual(map) failed: {e}"))?
        };
        let ui_v2: IDCompositionVisual2 = unsafe {
            dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual(ui) failed: {e}"))?
        };
        let root_visual: IDCompositionVisual = root_v2
            .cast()
            .map_err(|e| format!("cast root visual failed: {e}"))?;
        let map_visual: IDCompositionVisual = map_v2
            .cast()
            .map_err(|e| format!("cast map visual failed: {e}"))?;
        let ui_visual: IDCompositionVisual = ui_v2
            .cast()
            .map_err(|e| format!("cast ui visual failed: {e}"))?;

        unsafe {
            root_visual
                .AddVisual(&map_visual, false, None::<&IDCompositionVisual>)
                .map_err(|e| format!("AddVisual(map) failed: {e}"))?;
            root_visual
                .AddVisual(&ui_visual, true, &map_visual)
                .map_err(|e| format!("AddVisual(ui) failed: {e}"))?;
            dcomp_target
                .SetRoot(&root_visual)
                .map_err(|e| format!("IDCompositionTarget::SetRoot failed: {e}"))?;
            dcomp_device
                .Commit()
                .map_err(|e| format!("IDCompositionDesktopDevice::Commit(init) failed: {e}"))?;
        }

        let user_data_dir = config
            .user_data_dir
            .clone()
            .unwrap_or_else(|| default_user_data_dir("webview2"));
        let _ = fs::create_dir_all(&user_data_dir);

        // Disable Edge browser chrome features (Mini-Menu on selection, PDF chrome, SmartScreen,
        // overscroll back/forward history gestures). Keep browser arguments identical across
        // Launcher and Game Windows so both share ONE WebView2 browser/GPU process tree on the
        // unified `user_data_dir`, and let Chromium throttle occluded Launcher windows naturally.
        let mut browser_args = String::from(WINDOWS_WEBVIEW2_DEFAULT_ARGS);
        if let Ok(extra) = std::env::var("DMRUN_WEBVIEW_EXTRA_ARGS") {
            let trimmed = extra.trim();
            if !trimmed.is_empty() {
                browser_args.push(' ');
                browser_args.push_str(trimmed);
            }
        }

        let (init_w, init_h) = client_rect_physical_size(hwnd)
            .map(|(w, h)| (w as u32, h as u32))
            .unwrap_or((config.width.max(1), config.height.max(1)));
        let allowed_origin = config
            .initial_url
            .as_deref()
            .and_then(extract_loopback_origin);
        let bridge_token = config
            .initial_url
            .as_deref()
            .and_then(extract_loopback_bridge_token);
        let ad_origin = super::extract_https_origin(&config.ad_url);
        let fallback_profile_tag = config
            .fallback_profile_tag
            .clone()
            .unwrap_or_else(|| "window".to_string());
        let gpu_health_check_needed = Arc::new(AtomicBool::new(false));
        let dcomp_commit_failed = Arc::new(AtomicBool::new(false));
        let state = Rc::new(RefCell::new(AsyncWebViewState {
            owner_hwnd: hwnd,
            dcomp_device: dcomp_device.clone(),
            ui_visual: ui_visual.clone(),
            env: None,
            comp_controller: None,
            controller: None,
            webview: None,
            user_data_dir,
            fallback_profile_tag,
            used_isolated_user_data_fallback: false,
            init_generation: 0,
            browser_args,
            last_url: config.initial_url.clone(),
            allowed_origin,
            bridge_token,
            ad_frame_active: config.ad_frame_active,
            ad_url: config.ad_url,
            ad_origin,
            is_game_overlay: config.transparent,
            standalone_game_windows: config.standalone_game_windows,
            dark_theme: config.dark_theme,
            prewarm_generation: 0,
            pending_content: config.initial_url.map(PendingContent::Url),
            pending_scripts: VecDeque::new(),
            visible: config.initial_visible,
            suspend_requested: false,
            webview_has_focus: false,
            width: init_w.max(1),
            height: init_h.max(1),
            scale_factor: config.scale_factor.max(0.5),
            applied_bounds_and_scale: None,
            enable_devtools: config.enable_devtools,
            ready: false,
            recovering: false,
            input_suppressed_until: None,
            gpu_health_check_needed: Arc::clone(&gpu_health_check_needed),
            dcomp_commit_failed: Arc::clone(&dcomp_commit_failed),
            crash_limiter: ProcessCrashRateLimiter::new(
                PROCESS_FAILED_WINDOW,
                PROCESS_FAILED_MAX_RECOVERIES,
            ),
            last_system_cursor_id: None,
            saved_ime_states: Vec::new(),
            ime_forced_alphanumeric: false,
            events: VecDeque::new(),
            managed_popouts: HashMap::new(),
            hwnd_to_slot: HashMap::new(),
            prewarmed_popouts: VecDeque::new(),
            prewarm_in_flight: 0,
        }));

        // 2. Non-blocking WebView2 Environment -> CompositionController creation on STA message loop.
        start_webview2_environment_creation(hwnd, &state)?;

        let map_scale_transform = unsafe { dcomp_device.CreateScaleTransform().ok() };
        Ok(Self {
            hwnd,
            dcomp_device,
            dcomp_target: Some(dcomp_target),
            _root_visual: root_visual,
            map_visual,
            map_scale_transform,
            last_map_scale: Cell::new((1.0f32.to_bits(), 1.0f32.to_bits())),
            _ui_visual: ui_visual,
            gpu_health_check_needed,
            dcomp_commit_failed,
            state,
        })
    }

    /// Raw `IDCompositionVisual*` pointer for `wgpu::SurfaceTargetUnsafe::CompositionVisual`.
    pub fn map_composition_visual_ptr(&self) -> *mut c_void {
        self.map_visual.as_raw()
    }

    /// Wire the live BYOND ad-gate active flag (`LoopbackBridge::ad_active()`) so external HTTPS
    /// ad subframes are permitted ONLY while the ad splash is showing.
    pub fn set_ad_frame_active(&mut self, active: Arc<AtomicBool>) {
        self.state.borrow_mut().ad_frame_active = active;
    }

    /// Returns `true` (and clears the latch) if WebView2 reported a GPU process exit or
    /// DirectComposition commit failure warranting an immediate DX12/DComp health check.
    pub fn take_gpu_health_check_needed(&self) -> bool {
        self.gpu_health_check_needed.swap(false, Ordering::AcqRel)
    }

    /// Returns `true` (and clears the latch) if any `IDCompositionDesktopDevice::Commit()` call
    /// returned an `HRESULT` error since the last check.
    pub fn take_dcomp_commit_failed(&self) -> bool {
        self.dcomp_commit_failed.swap(false, Ordering::AcqRel)
    }

    /// Detach the bound DX12 swapchain from `map_visual` and reset any live-resize scale
    /// transform before dropping/recreating the DX12 device after GPU device loss.
    pub fn detach_map_visual_content(&self) -> Result<(), String> {
        unsafe {
            let _ = self.map_visual.SetContent(None::<&IUnknown>);
            let _ = self
                .map_visual
                .SetTransform(None::<&IDCompositionTransform>);
        }
        self.last_map_scale
            .set((1.0f32.to_bits(), 1.0f32.to_bits()));
        self.commit()
    }

    /// Rebuild the DirectComposition desktop device, HWND target, and 2-visual tree in place
    /// after a DWM reset or `Commit()` failure without hiding the top-level HWND.
    pub fn rebuild_dcomp_tree(&mut self) -> Result<(), String> {
        let comp_opt = self.state.borrow().comp_controller.clone();
        if let Some(ref comp) = comp_opt {
            unsafe {
                let _ = comp.SetRootVisualTarget(None::<&IUnknown>);
            }
        }
        unsafe {
            let _ = self.map_visual.SetContent(None::<&IUnknown>);
        }
        // Release the existing HWND composition target BEFORE creating a new one for `self.hwnd`
        // so DirectComposition does not fail with DCOMPOSITION_ERROR_WINDOW_ALREADY_COMPOSED.
        let _ = self.dcomp_target.take();
        unsafe {
            let _ = self.dcomp_device.Commit();
        }

        let new_dcomp_device: IDCompositionDesktopDevice = unsafe {
            DCompositionCreateDevice2(None::<&IUnknown>)
                .map_err(|e| format!("DCompositionCreateDevice2(rebuild) failed: {e}"))?
        };
        let new_dcomp_target: IDCompositionTarget = unsafe {
            new_dcomp_device
                .CreateTargetForHwnd(self.hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd(rebuild) failed: {e}"))?
        };
        let root_v2: IDCompositionVisual2 = unsafe {
            new_dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual(root, rebuild) failed: {e}"))?
        };
        let map_v2: IDCompositionVisual2 = unsafe {
            new_dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual(map, rebuild) failed: {e}"))?
        };
        let ui_v2: IDCompositionVisual2 = unsafe {
            new_dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual(ui, rebuild) failed: {e}"))?
        };
        let new_root_visual: IDCompositionVisual = root_v2
            .cast()
            .map_err(|e| format!("cast root visual(rebuild) failed: {e}"))?;
        let new_map_visual: IDCompositionVisual = map_v2
            .cast()
            .map_err(|e| format!("cast map visual(rebuild) failed: {e}"))?;
        let new_ui_visual: IDCompositionVisual = ui_v2
            .cast()
            .map_err(|e| format!("cast ui visual(rebuild) failed: {e}"))?;

        unsafe {
            new_root_visual
                .AddVisual(&new_map_visual, false, None::<&IDCompositionVisual>)
                .map_err(|e| format!("AddVisual(map, rebuild) failed: {e}"))?;
            new_root_visual
                .AddVisual(&new_ui_visual, true, &new_map_visual)
                .map_err(|e| format!("AddVisual(ui, rebuild) failed: {e}"))?;
            new_dcomp_target
                .SetRoot(&new_root_visual)
                .map_err(|e| format!("IDCompositionTarget::SetRoot(rebuild) failed: {e}"))?;
            new_dcomp_device
                .Commit()
                .map_err(|e| format!("IDCompositionDesktopDevice::Commit(rebuild) failed: {e}"))?;
        }

        let new_map_scale_transform = unsafe { new_dcomp_device.CreateScaleTransform().ok() };
        self.dcomp_device = new_dcomp_device.clone();
        self.dcomp_target = Some(new_dcomp_target);
        self._root_visual = new_root_visual;
        self.map_visual = new_map_visual;
        self.map_scale_transform = new_map_scale_transform;
        self.last_map_scale
            .set((1.0f32.to_bits(), 1.0f32.to_bits()));
        self._ui_visual = new_ui_visual.clone();
        self.dcomp_commit_failed.store(false, Ordering::Release);

        {
            let mut st = self.state.borrow_mut();
            st.dcomp_device = new_dcomp_device;
            st.ui_visual = new_ui_visual.clone();
        }

        if let Some(comp) = comp_opt {
            let target_unk: IUnknown = new_ui_visual
                .cast()
                .map_err(|e| format!("Cast rebuilt ui_visual to IUnknown failed: {e}"))?;
            unsafe {
                if let Err(e) = comp.SetRootVisualTarget(&target_unk) {
                    tracing::warn!("SetRootVisualTarget on rebuilt DComp visual failed: {e}");
                }
            }
            self.commit()?;
        }
        tracing::info!("Rebuilt DirectComposition visual tree cleanly");
        Ok(())
    }

    fn set_map_scale_inner(&self, sx: f32, sy: f32) -> bool {
        let sx = if sx.is_finite() && sx > 0.01 { sx } else { 1.0 };
        let sy = if sy.is_finite() && sy > 0.01 { sy } else { 1.0 };
        let is_identity = (sx - 1.0).abs() < 1e-4 && (sy - 1.0).abs() < 1e-4;
        let key = if is_identity {
            (1.0f32.to_bits(), 1.0f32.to_bits())
        } else {
            (sx.to_bits(), sy.to_bits())
        };
        if self.last_map_scale.get() == key {
            return false;
        }
        if is_identity {
            unsafe {
                let _ = self
                    .map_visual
                    .SetTransform(None::<&IDCompositionTransform>);
            }
            self.last_map_scale.set(key);
            return true;
        }
        if let Some(ref tx) = self.map_scale_transform {
            unsafe {
                let _ = tx.SetCenterX2(0.0);
                let _ = tx.SetCenterY2(0.0);
                let _ = tx.SetScaleX2(sx);
                let _ = tx.SetScaleY2(sy);
                let _ = self.map_visual.SetTransform(tx);
            }
            self.last_map_scale.set(key);
            return true;
        }
        false
    }

    /// Apply a hardware DirectComposition scale transform to the bottom `wgpu` swapchain visual.
    ///
    /// Used during live drag-resize so DWM stretches the existing swapchain smoothly to the live
    /// client rect at full FPS with ZERO `IDXGISwapChain3::ResizeBuffers()` / `wait_for_idle`
    /// stalls, then resets cleanly back to `(1.0, 1.0)` once resize settles.
    pub fn set_map_scale(&self, sx: f32, sy: f32) {
        if self.set_map_scale_inner(sx, sy) {
            if let Err(err) = self.commit() {
                tracing::warn!("{err}");
            }
        }
    }

    /// Update the bottom `wgpu` swapchain visual's scale transform without committing DComp,
    /// allowing the caller to coalesce with a subsequent `commit()` / `resize()`.
    pub fn set_map_scale_without_commit(&self, sx: f32, sy: f32) -> bool {
        self.set_map_scale_inner(sx, sy)
    }

    /// Commit pending DirectComposition visual tree changes (call immediately after `surface.configure`).
    ///
    /// Propagates `HRESULT` errors and latches `dcomp_commit_failed` so the host can trigger
    /// clean DirectComposition / DX12 recovery instead of silently ignoring DWM failures.
    pub fn commit(&self) -> Result<(), String> {
        unsafe {
            self.dcomp_device.Commit().map_err(|e| {
                self.dcomp_commit_failed.store(true, Ordering::Release);
                self.gpu_health_check_needed.store(true, Ordering::Release);
                format!("IDCompositionDesktopDevice::Commit failed: {e}")
            })
        }
    }

    /// Retry a stalled WebView2 startup once using an isolated `<user_data_dir>/<tag>-<pid>`
    /// profile (guarding against a wedged or locked shared WebView2 environment on Win11).
    /// Bumps `init_generation` so any late callback from the superseded attempt is ignored.
    pub fn retry_with_isolated_profile(&mut self) -> Result<bool, String> {
        let (dir, old_comp, old_ctrl, old_wv, old_env) = {
            let mut st = self.state.borrow_mut();
            if st.ready || st.used_isolated_user_data_fallback {
                return Ok(false);
            }
            st.used_isolated_user_data_fallback = true;
            st.recovering = true;
            st.prewarm_generation = st.prewarm_generation.wrapping_add(1);
            st.suspend_requested = false;
            st.webview_has_focus = false;
            st.applied_bounds_and_scale = None;
            st.input_suppressed_until = None;
            let dir = fallback_isolated_user_data_dir(
                &st.user_data_dir,
                &st.fallback_profile_tag,
                std::process::id(),
            );
            st.user_data_dir = dir.clone();
            if st.pending_content.is_none() {
                st.pending_content = st.last_url.clone().map(PendingContent::Url);
            }
            (
                dir,
                st.comp_controller.take(),
                st.controller.take(),
                st.webview.take(),
                st.env.take(),
            )
        };
        if let Some(comp_old) = old_comp {
            unsafe {
                let _ = comp_old.SetRootVisualTarget(None::<&IUnknown>);
            }
            drop(comp_old);
        }
        if let Some(ctrl_old) = old_ctrl {
            unsafe {
                let _ = ctrl_old.Close();
            }
            drop(ctrl_old);
        }
        drop(old_wv);
        drop(old_env);
        tracing::warn!(
            "WebView2 startup stalled on shared profile; retrying with isolated profile {}",
            dir.display()
        );
        start_webview2_environment_creation(self.hwnd, &self.state)?;
        Ok(true)
    }

    pub fn navigate(&mut self, url: &str) -> Result<(), String> {
        // Clone COM interface and release `RefCell` borrow BEFORE calling into WebView2 so
        // synchronous re-entrant callbacks (e.g. NavigationStarting) can never panic with BorrowMutError.
        let wv_opt = {
            let mut st = self.state.borrow_mut();
            st.last_url = Some(url.to_string());
            if st.allowed_origin.is_none() {
                st.allowed_origin = extract_loopback_origin(url);
            }
            if let Some(tok) = extract_loopback_bridge_token(url) {
                st.bridge_token = Some(tok);
            }
            if let Some(wv) = st.webview.clone() {
                Some(wv)
            } else {
                st.pending_content = Some(PendingContent::Url(url.to_string()));
                None
            }
        };
        if let Some(wv) = wv_opt {
            let url_h = HSTRING::from(url);
            unsafe {
                wv.Navigate(PCWSTR(url_h.as_ptr()))
                    .map_err(|e| format!("ICoreWebView2::Navigate failed: {e}"))?;
            }
            self.state.borrow_mut().pending_content = None;
        }
        Ok(())
    }

    pub fn navigate_html(&mut self, html: &str) -> Result<(), String> {
        let wv_opt = {
            let mut st = self.state.borrow_mut();
            if let Some(wv) = st.webview.clone() {
                Some(wv)
            } else {
                st.pending_content = Some(PendingContent::Html(html.to_string()));
                None
            }
        };
        if let Some(wv) = wv_opt {
            let html_h = HSTRING::from(html);
            unsafe {
                wv.NavigateToString(PCWSTR(html_h.as_ptr()))
                    .map_err(|e| format!("ICoreWebView2::NavigateToString failed: {e}"))?;
            }
            self.state.borrow_mut().pending_content = None;
        }
        Ok(())
    }

    pub fn eval_js(&mut self, script: &str) -> Result<(), String> {
        let wv_opt = {
            let mut st = self.state.borrow_mut();
            if let Some(wv) = st.webview.clone() {
                Some(wv)
            } else {
                if st.pending_scripts.len() < 64 {
                    st.pending_scripts.push_back(script.to_string());
                }
                None
            }
        };
        if let Some(wv) = wv_opt {
            let js_h = HSTRING::from(script);
            unsafe {
                wv.ExecuteScript(
                    PCWSTR(js_h.as_ptr()),
                    None::<&ICoreWebView2ExecuteScriptCompletedHandler>,
                )
                .map_err(|e| format!("ICoreWebView2::ExecuteScript failed: {e}"))?;
            }
        }
        Ok(())
    }

    pub fn set_visible(&mut self, visible: bool) -> Result<(), String> {
        let (controller, webview, was_suspended, w, h, scale, last_applied) = {
            let mut st = self.state.borrow_mut();
            st.visible = visible;
            let was_suspended = visible && st.suspend_requested;
            if was_suspended {
                st.suspend_requested = false;
            }
            (
                st.controller.clone(),
                st.webview.clone(),
                was_suspended,
                st.width,
                st.height,
                st.scale_factor,
                st.applied_bounds_and_scale,
            )
        };
        if was_suspended {
            if let Some(wv) = webview {
                if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
                    let _ = unsafe { wv3.Resume() };
                }
            }
        }
        if let Some(ctrl) = controller {
            if visible {
                if let Ok(((applied_w, applied_h), changed)) =
                    apply_bounds_and_scale(self.hwnd, &ctrl, w, h, scale, last_applied)
                {
                    if changed {
                        let mut st = self.state.borrow_mut();
                        st.width = applied_w;
                        st.height = applied_h;
                        st.applied_bounds_and_scale = Some((applied_w, applied_h, scale.to_bits()));
                    }
                }
            }
            unsafe {
                ctrl.SetIsVisible(visible)
                    .map_err(|e| format!("ICoreWebView2Controller::SetIsVisible failed: {e}"))?;
                if visible {
                    let _ = ctrl.NotifyParentWindowPositionChanged();
                    if self.is_parent_window_foreground() {
                        let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                } else {
                    // Restore keyboard focus back to the main winit HWND for egui Launcher inputs.
                    let _ = SetFocus(Some(self.hwnd));
                }
            }
            self.commit()?;
        }
        Ok(())
    }

    /// Request WebView2 renderer suspension via `ICoreWebView2_3::TrySuspend` while a Launcher
    /// window is minimized, releasing renderer CPU/RAM without affecting Game Windows.
    pub fn try_suspend(&mut self) {
        let (controller, webview) = {
            let mut st = self.state.borrow_mut();
            if !st.ready || st.recovering || st.suspend_requested {
                return;
            }
            let (Some(ctrl), Some(wv)) = (st.controller.clone(), st.webview.clone()) else {
                return;
            };
            st.suspend_requested = true;
            (ctrl, wv)
        };
        let Ok(wv3) = webview.cast::<ICoreWebView2_3>() else {
            self.state.borrow_mut().suspend_requested = false;
            return;
        };
        // `ICoreWebView2_3::TrySuspend` requires `IsVisible == FALSE`; intentionally omit
        // `SetFocus` so minimizing a background Launcher never steals focus from a game window.
        if let Err(err) = unsafe { controller.SetIsVisible(false) } {
            tracing::debug!("WebView2 SetIsVisible(false) before TrySuspend failed: {err}");
            self.state.borrow_mut().suspend_requested = false;
            return;
        }
        let state_cb = Rc::clone(&self.state);
        let wv3_cb = wv3.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, is_successful| {
            let still_wanted = state_cb.borrow().suspend_requested;
            if let Err(err) = hr {
                tracing::debug!("WebView2 TrySuspend completed with error: {err}");
            } else if is_successful {
                if !still_wanted {
                    let _ = unsafe { wv3_cb.Resume() };
                } else {
                    tracing::debug!("WebView2 Launcher renderer suspended cleanly");
                }
            } else {
                tracing::debug!("WebView2 TrySuspend declined (active media or still visible)");
            }
            Ok(())
        }));
        if let Err(err) = unsafe { wv3.TrySuspend(&handler) } {
            tracing::debug!("ICoreWebView2_3::TrySuspend call failed: {err}");
        }
    }

    /// Resume a previously suspended WebView2 renderer and restore its visual bounds/visibility.
    pub fn resume(&mut self) {
        let (controller, webview, visible, w, h, scale, last_applied) = {
            let mut st = self.state.borrow_mut();
            if !st.suspend_requested {
                return;
            }
            st.suspend_requested = false;
            (
                st.controller.clone(),
                st.webview.clone(),
                st.visible,
                st.width,
                st.height,
                st.scale_factor,
                st.applied_bounds_and_scale,
            )
        };
        if let Some(wv) = webview {
            if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
                if let Err(err) = unsafe { wv3.Resume() } {
                    tracing::debug!("ICoreWebView2_3::Resume failed: {err}");
                }
            }
        }
        if let Some(ctrl) = controller {
            if visible {
                if let Ok(((applied_w, applied_h), changed)) =
                    apply_bounds_and_scale(self.hwnd, &ctrl, w, h, scale, last_applied)
                {
                    if changed {
                        let mut st = self.state.borrow_mut();
                        st.width = applied_w;
                        st.height = applied_h;
                        st.applied_bounds_and_scale = Some((applied_w, applied_h, scale.to_bits()));
                    }
                }
                unsafe {
                    let _ = ctrl.SetIsVisible(true);
                    let _ = ctrl.NotifyParentWindowPositionChanged();
                }
                let _ = self.commit();
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        self.state.borrow().visible
    }

    pub fn is_ready(&self) -> bool {
        self.state.borrow().ready
    }

    pub fn resize(&mut self, phys_w: u32, phys_h: u32, scale_factor: f64) -> Result<(), String> {
        let w = phys_w.max(1);
        let h = phys_h.max(1);
        let scale = scale_factor.max(0.5);
        let (controller, last_applied) = {
            let mut st = self.state.borrow_mut();
            st.width = w;
            st.height = h;
            st.scale_factor = scale;
            (st.controller.clone(), st.applied_bounds_and_scale)
        };
        if let Some(ctrl) = controller {
            let ((applied_w, applied_h), changed) =
                apply_bounds_and_scale(self.hwnd, &ctrl, w, h, scale, last_applied)?;
            if changed {
                {
                    let mut st = self.state.borrow_mut();
                    st.width = applied_w;
                    st.height = applied_h;
                    st.applied_bounds_and_scale = Some((applied_w, applied_h, scale.to_bits()));
                }
                unsafe {
                    let _ = ctrl.NotifyParentWindowPositionChanged();
                }
                self.commit()?;
            }
        }
        Ok(())
    }

    /// Update the bottom map visual scale transform AND WebView2 bounds/scale, issuing at most
    /// ONE DirectComposition `Commit()` instead of two back-to-back commits.
    pub fn resize_with_map_scale(
        &mut self,
        phys_w: u32,
        phys_h: u32,
        scale_factor: f64,
        sx: f32,
        sy: f32,
        force_commit: bool,
    ) -> Result<(), String> {
        let map_scale_changed = self.set_map_scale_inner(sx, sy);
        let w = phys_w.max(1);
        let h = phys_h.max(1);
        let scale = scale_factor.max(0.5);
        let (controller, last_applied) = {
            let mut st = self.state.borrow_mut();
            st.width = w;
            st.height = h;
            st.scale_factor = scale;
            (st.controller.clone(), st.applied_bounds_and_scale)
        };
        let mut bounds_changed = false;
        if let Some(ctrl) = controller {
            let ((applied_w, applied_h), changed) =
                apply_bounds_and_scale(self.hwnd, &ctrl, w, h, scale, last_applied)?;
            if changed {
                bounds_changed = true;
                {
                    let mut st = self.state.borrow_mut();
                    st.width = applied_w;
                    st.height = applied_h;
                    st.applied_bounds_and_scale = Some((applied_w, applied_h, scale.to_bits()));
                }
                unsafe {
                    let _ = ctrl.NotifyParentWindowPositionChanged();
                }
            }
        }
        if map_scale_changed || bounds_changed || force_commit {
            self.commit()?;
        }
        Ok(())
    }

    /// Notify WebView2 that the parent top-level HWND moved (keeps IME/select popups aligned).
    pub fn notify_window_moved(&self) {
        let ctrl = self.state.borrow().controller.clone();
        if let Some(ctrl) = ctrl {
            unsafe {
                let _ = ctrl.NotifyParentWindowPositionChanged();
            }
        }
    }

    pub fn query_os_pointer_state(&self) -> OsPointerState {
        query_win32_os_pointer_state()
    }

    pub fn forward_mouse_input(
        &mut self,
        kind: WebViewMouseEventKind,
        phys_x: f32,
        phys_y: f32,
        mods: WebViewModifierKeys,
    ) -> Result<(), String> {
        let (comp_opt, ctrl_opt, visible, webview_has_focus, suppressed) = {
            let st = self.state.borrow();
            let suppressed = st.recovering
                || st
                    .input_suppressed_until
                    .is_some_and(|until| Instant::now() < until);
            (
                st.comp_controller.clone(),
                st.controller.clone(),
                st.visible,
                st.webview_has_focus,
                suppressed,
            )
        };
        if !visible || suppressed {
            return Ok(());
        }
        let Some(comp) = comp_opt else {
            return Ok(());
        };
        if matches!(kind, WebViewMouseEventKind::Down(_))
            && !webview_has_focus
            && self.is_parent_window_foreground()
        {
            if let Some(ctrl) = ctrl_opt {
                unsafe {
                    let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
        }
        let point = POINT {
            x: phys_x.round() as i32,
            y: phys_y.round() as i32,
        };
        let effective_mods =
            reconcile_pointer_mods_with_os(mods, kind, query_win32_os_pointer_state());
        let vkeys = modifiers_to_virtual_keys(effective_mods);

        match kind {
            WebViewMouseEventKind::Wheel { delta_x, delta_y } => {
                if delta_y.abs() > f32::EPSILON {
                    let data = (delta_y.round() as i32) as u32;
                    unsafe {
                        comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL, vkeys, data, point)
                            .map_err(|e| format!("SendMouseInput(WHEEL) failed: {e}"))?;
                    }
                }
                if delta_x.abs() > f32::EPSILON {
                    let data = (delta_x.round() as i32) as u32;
                    unsafe {
                        comp.SendMouseInput(
                            COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL,
                            vkeys,
                            data,
                            point,
                        )
                        .map_err(|e| format!("SendMouseInput(HWHEEL) failed: {e}"))?;
                    }
                }
                Ok(())
            }
            other => {
                let (ev_kind, mouse_data) = match other {
                    WebViewMouseEventKind::Move => (COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE, 0),
                    WebViewMouseEventKind::Leave => (COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, 0),
                    WebViewMouseEventKind::Down(WebViewMouseButton::Left) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN, 0)
                    }
                    WebViewMouseEventKind::Up(WebViewMouseButton::Left) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP, 0)
                    }
                    WebViewMouseEventKind::DoubleClick(WebViewMouseButton::Left) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOUBLE_CLICK, 0)
                    }
                    WebViewMouseEventKind::Down(WebViewMouseButton::Right) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN, 0)
                    }
                    WebViewMouseEventKind::Up(WebViewMouseButton::Right) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP, 0)
                    }
                    WebViewMouseEventKind::DoubleClick(WebViewMouseButton::Right) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOUBLE_CLICK, 0)
                    }
                    WebViewMouseEventKind::Down(WebViewMouseButton::Middle) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN, 0)
                    }
                    WebViewMouseEventKind::Up(WebViewMouseButton::Middle) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP, 0)
                    }
                    WebViewMouseEventKind::DoubleClick(WebViewMouseButton::Middle) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOUBLE_CLICK, 0)
                    }
                    WebViewMouseEventKind::Down(WebViewMouseButton::XButton1) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN, XBUTTON1_DATA)
                    }
                    WebViewMouseEventKind::Up(WebViewMouseButton::XButton1) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP, XBUTTON1_DATA)
                    }
                    WebViewMouseEventKind::DoubleClick(WebViewMouseButton::XButton1) => (
                        COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOUBLE_CLICK,
                        XBUTTON1_DATA,
                    ),
                    WebViewMouseEventKind::Down(WebViewMouseButton::XButton2) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN, XBUTTON2_DATA)
                    }
                    WebViewMouseEventKind::Up(WebViewMouseButton::XButton2) => {
                        (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP, XBUTTON2_DATA)
                    }
                    WebViewMouseEventKind::DoubleClick(WebViewMouseButton::XButton2) => (
                        COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOUBLE_CLICK,
                        XBUTTON2_DATA,
                    ),
                    WebViewMouseEventKind::Wheel { .. } => unreachable!(),
                };
                unsafe {
                    comp.SendMouseInput(ev_kind, vkeys, mouse_data, point)
                        .map_err(|e| format!("SendMouseInput failed: {e}"))?;
                }
                Ok(())
            }
        }
    }

    pub fn forward_focus(&mut self, focused: bool) -> Result<(), String> {
        let (controller, visible, suppressed) = {
            let st = self.state.borrow();
            let suppressed = st.recovering
                || st
                    .input_suppressed_until
                    .is_some_and(|until| Instant::now() < until);
            (st.controller.clone(), st.visible, suppressed)
        };
        if focused && visible && !suppressed && self.is_parent_window_foreground() {
            if let Some(ctrl) = controller {
                unsafe {
                    let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
        }
        Ok(())
    }

    fn collect_ime_windows(&self) -> Vec<HWND> {
        fn push_unique_hwnd(list: &mut Vec<HWND>, h: HWND) {
            if !h.is_invalid() && !list.iter().any(|existing| *existing == h) {
                list.push(h);
            }
        }
        unsafe extern "system" fn enum_children(child: HWND, lparam: LPARAM) -> BOOL {
            if lparam.0 != 0 && !child.is_invalid() {
                let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
                if !list.iter().any(|existing| *existing == child) {
                    list.push(child);
                }
            }
            BOOL(1)
        }

        unsafe {
            let mut targets: Vec<HWND> = Vec::with_capacity(8);
            let mut seen_tids: Vec<u32> = Vec::with_capacity(4);
            let mut push_thread_focus = |tid: u32, targets: &mut Vec<HWND>| {
                if tid == 0 || seen_tids.contains(&tid) {
                    return;
                }
                seen_tids.push(tid);
                let mut gti = GUITHREADINFO {
                    cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                if GetGUIThreadInfo(tid, &mut gti).is_ok() {
                    push_unique_hwnd(targets, gti.hwndFocus);
                }
            };

            // 1. Focused HWND on the parent window's GUI thread.
            let parent_tid = GetWindowThreadProcessId(self.hwnd, None);
            push_thread_focus(parent_tid, &mut targets);

            // 2. All child HWNDs under `self.hwnd` (e.g. WebView2's `Chrome_WidgetWin_0` /
            //    `Chrome_RenderWidgetHostHWND`) and each unique child thread's focused HWND.
            let mut children: Vec<HWND> = Vec::new();
            let _ = EnumChildWindows(
                Some(self.hwnd),
                Some(enum_children),
                LPARAM(std::ptr::from_mut(&mut children) as isize),
            );
            for child in children {
                let child_tid = GetWindowThreadProcessId(child, None);
                push_thread_focus(child_tid, &mut targets);
                push_unique_hwnd(&mut targets, child);
            }

            // 3. Parent HWND itself as fallback.
            push_unique_hwnd(&mut targets, self.hwnd);

            // 4. Deduplicate default IME windows.
            let mut ime_wnds: Vec<HWND> = Vec::with_capacity(targets.len());
            for target in targets {
                let ime_wnd = ImmGetDefaultIMEWnd(target);
                push_unique_hwnd(&mut ime_wnds, ime_wnd);
            }
            ime_wnds
        }
    }

    /// Switch active Windows IME(s) on this window and its WebView2 child HWNDs back to
    /// alphanumeric / English mode using bounded `SendMessageTimeoutW` queries (`15 ms`) and
    /// asynchronous `SendNotifyMessageW(WM_IME_CONTROL, ...)` mutations, saving any
    /// non-alphanumeric IME state so [`Self::restore_ime_state`] can restore it when the player
    /// next focuses an editable text control or TGUI iframe.
    ///
    /// Called when DOM keyboard focus returns to the non-editable SS13 map stage (`StageFocus(true)`),
    /// preventing Microsoft Pinyin / CJK IMEs from staying stuck in Chinese composition mode after
    /// closing chat, prompt modals, or TGUI windows.
    pub fn switch_ime_to_alphanumeric(&self) {
        if !self.is_parent_window_foreground() {
            return;
        }
        let ime_wnds = self.collect_ime_windows();
        let flags = SMTO_ABORTIFHUNG | SMTO_NORMAL;
        let clear_mask = (IME_CMODE_NATIVE.0 | IME_CMODE_FULLSHAPE.0) as usize;
        let should_save = !self.state.borrow().ime_forced_alphanumeric;
        let mut newly_saved: Vec<(isize, SavedImeState)> = Vec::new();

        unsafe {
            for ime_wnd in ime_wnds {
                let mut conv_mode: usize = 0;
                let got_conv = SendMessageTimeoutW(
                    ime_wnd,
                    WM_IME_CONTROL,
                    WPARAM(IMC_GETCONVERSIONMODE),
                    LPARAM(0),
                    flags,
                    IME_SEND_TIMEOUT_MS,
                    Some(&mut conv_mode),
                )
                .0 != 0;

                let mut open_status: usize = 0;
                let got_open = SendMessageTimeoutW(
                    ime_wnd,
                    WM_IME_CONTROL,
                    WPARAM(IMC_GETOPENSTATUS),
                    LPARAM(0),
                    flags,
                    IME_SEND_TIMEOUT_MS,
                    Some(&mut open_status),
                )
                .0 != 0;

                let needs_clear_conv = got_conv && (conv_mode & clear_mask) != 0;
                let needs_clear_open = got_open && open_status != 0;
                if should_save && (needs_clear_conv || needs_clear_open) {
                    newly_saved.push((
                        ime_wnd.0 as isize,
                        SavedImeState {
                            open_status: got_open.then_some(open_status),
                            conv_mode: got_conv.then_some(conv_mode),
                        },
                    ));
                }

                if needs_clear_conv {
                    let next_mode = conv_mode & !clear_mask;
                    let _ = SendNotifyMessageW(
                        ime_wnd,
                        WM_IME_CONTROL,
                        WPARAM(IMC_SETCONVERSIONMODE as usize),
                        LPARAM(next_mode as isize),
                    );
                }

                if needs_clear_open {
                    let _ = SendNotifyMessageW(
                        ime_wnd,
                        WM_IME_CONTROL,
                        WPARAM(IMC_SETOPENSTATUS as usize),
                        LPARAM(0),
                    );
                }
            }
        }

        if should_save {
            let mut st = self.state.borrow_mut();
            if !st.ime_forced_alphanumeric {
                st.saved_ime_states = newly_saved;
                st.ime_forced_alphanumeric = !st.saved_ime_states.is_empty();
            }
        }
    }

    /// Restore any non-alphanumeric Windows IME state previously saved by
    /// [`Self::switch_ime_to_alphanumeric`] when DOM focus moves into an editable control
    /// (`#cmd`, prompt input) or TGUI / `tgui_say` iframe.
    pub fn restore_ime_state(&self) {
        if !self.is_parent_window_foreground() {
            return;
        }
        let saved = {
            let mut st = self.state.borrow_mut();
            st.ime_forced_alphanumeric = false;
            std::mem::take(&mut st.saved_ime_states)
        };
        if saved.is_empty() {
            return;
        }

        let current_ime_wnds = self.collect_ime_windows();
        let restore_one = |ime_wnd: HWND, state: SavedImeState| unsafe {
            if let Some(open_status) = state.open_status {
                if open_status != 0 {
                    let _ = SendNotifyMessageW(
                        ime_wnd,
                        WM_IME_CONTROL,
                        WPARAM(IMC_SETOPENSTATUS as usize),
                        LPARAM(open_status as isize),
                    );
                }
            }
            if let Some(conv_mode) = state.conv_mode {
                let _ = SendNotifyMessageW(
                    ime_wnd,
                    WM_IME_CONTROL,
                    WPARAM(IMC_SETCONVERSIONMODE as usize),
                    LPARAM(conv_mode as isize),
                );
            }
        };

        let mut restored_wnds: Vec<HWND> = Vec::with_capacity(current_ime_wnds.len());
        let mut unmatched_fallback: Option<SavedImeState> = None;
        for (raw_hwnd, state) in saved {
            let ime_wnd = HWND(raw_hwnd as *mut c_void);
            if current_ime_wnds.contains(&ime_wnd) {
                restore_one(ime_wnd, state);
                if !restored_wnds.contains(&ime_wnd) {
                    restored_wnds.push(ime_wnd);
                }
            } else if unmatched_fallback.is_none() {
                unmatched_fallback = Some(state);
            }
        }
        if let Some(fallback_state) = unmatched_fallback {
            for ime_wnd in current_ime_wnds {
                if !restored_wnds.contains(&ime_wnd) {
                    restore_one(ime_wnd, fallback_state);
                }
            }
        }
    }

    pub fn poll_events(&mut self) -> Vec<NativeWebViewEvent> {
        self.state.borrow_mut().events.drain(..).collect()
    }

    pub fn last_system_cursor_id(&self) -> Option<u32> {
        self.state.borrow().last_system_cursor_id
    }

    /// Whether the top-level DMRun application HWND is currently Windows' active foreground window.
    ///
    /// In `ICoreWebView2CompositionController` mode, WebView2 owns an internal Win32 child HWND
    /// for keyboard/IME input. Calling `MoveFocus` or clicking inside the WebView sends
    /// `WM_KILLFOCUS` to the parent `winit` HWND even while the user is actively playing in the
    /// foreground DMRun window. Checking `GetForegroundWindow() == self.hwnd` prevents spurious
    /// `Focused(false)` events from locking the renderer to the background 30 FPS cap.
    pub fn is_parent_window_foreground(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    /// Whether EITHER the main DMRun window OR any managed owned standalone game window
    /// is currently Windows' active foreground window.
    pub fn is_app_window_foreground(&self) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        if fg == self.hwnd {
            return true;
        }
        let st = self.state.borrow();
        st.managed_popouts.values().any(|p| p.hwnd == fg)
    }

    /// Enable or disable managed standalone owned OS game windows at runtime.
    /// When disabled, bumps `prewarm_generation` and destroys any background pre-warmed popout
    /// controllers; when enabled in game-overlay mode, ensures one pre-warmed slot is ready.
    pub fn set_standalone_game_windows(&mut self, enabled: bool) {
        let (should_prewarm, prewarmed) = {
            let mut st = self.state.borrow_mut();
            if st.standalone_game_windows == enabled {
                return;
            }
            st.standalone_game_windows = enabled;
            if !enabled {
                st.prewarm_generation = st.prewarm_generation.wrapping_add(1);
                (false, st.prewarmed_popouts.drain(..).collect::<Vec<_>>())
            } else {
                (st.ready && st.is_game_overlay, Vec::new())
            }
        };
        for p in prewarmed {
            destroy_owned_popout_window(p.hwnd, Some(p.controller));
        }
        if should_prewarm {
            ensure_prewarmed_popout(&self.state);
        }
    }

    /// Synchronize DWM dark/light mode, flat border color, class background brush, and all
    /// owned popout WebView2 default background colors with the active theme.
    pub fn set_theme_dark(&mut self, dark: bool) {
        let (is_game, popouts) = {
            let mut st = self.state.borrow_mut();
            if st.dark_theme == dark {
                return;
            }
            st.dark_theme = dark;
            let mut popouts: Vec<(HWND, ICoreWebView2Controller)> = st
                .managed_popouts
                .values()
                .map(|p| (p.hwnd, p.controller.clone()))
                .collect();
            for p in &st.prewarmed_popouts {
                popouts.push((p.hwnd, p.controller.clone()));
            }
            (st.is_game_overlay, popouts)
        };
        install_window_class_background(self.hwnd, dark, is_game);
        apply_dwm_theme_attributes(self.hwnd, dark);
        let bg = owned_popout_bg_color(dark);
        for (child_hwnd, controller) in popouts {
            apply_owned_popout_dwm_chrome(child_hwnd, dark);
            unsafe {
                if let Ok(ctrl2) = controller.cast::<ICoreWebView2Controller2>() {
                    let _ = ctrl2.SetDefaultBackgroundColor(bg);
                }
            }
        }
    }

    /// Execute a lifecycle, geometry, or native drag/resize command on a managed standalone
    /// owned game window (`slot_id`).
    pub fn execute_popout_command(&mut self, cmd: PopoutWindowCommand) {
        match cmd {
            PopoutWindowCommand::Show {
                slot_id,
                x,
                y,
                width,
                height,
                focus,
                title,
                cascade_index,
            } => {
                let target = {
                    let st = self.state.borrow();
                    st.managed_popouts
                        .get(&slot_id)
                        .map(|p| (p.hwnd, p.controller.clone(), st.scale_factor))
                };
                let Some((child_hwnd, controller, fallback_scale)) = target else {
                    return;
                };
                if let Some(t) = title.as_deref() {
                    let h = HSTRING::from(t);
                    unsafe {
                        let _ = SetWindowTextW(child_hwnd, PCWSTR(h.as_ptr()));
                    }
                }
                let owner_dpi = unsafe { GetDpiForWindow(self.hwnd) };
                let owner_scale = hwnd_dpi_scale(self.hwnd, fallback_scale);
                let child_scale_before = hwnd_dpi_scale(child_hwnd, owner_scale);
                let (cur_w, cur_h) = client_rect_physical_size(child_hwnd).unwrap_or((640, 520));
                let cur_lw = ((cur_w as f64) / child_scale_before).round().max(1.0) as u32;
                let cur_lh = ((cur_h as f64) / child_scale_before).round().max(1.0) as u32;
                let (target_lw, target_lh) = clamp_managed_popout_dimensions(
                    width.unwrap_or(cur_lw),
                    height.unwrap_or(cur_lh),
                );
                let mut pw = ((target_lw as f64) * owner_scale).round().max(1.0) as i32;
                let mut ph = ((target_lh as f64) * owner_scale).round().max(1.0) as i32;
                let mut flags = SWP_NOZORDER | SWP_SHOWWINDOW | SWP_FRAMECHANGED;
                if !focus {
                    flags |= SWP_NOACTIVATE;
                }
                let (px, py) = match (x, y) {
                    (Some(lx), Some(ly)) => clamp_physical_position_to_virtual_screen(
                        ((lx as f64) * owner_scale).round() as i32,
                        ((ly as f64) * owner_scale).round() as i32,
                        pw,
                        ph,
                    ),
                    (None, None) => {
                        let mut owner_rect = RECT::default();
                        if unsafe { GetWindowRect(self.hwnd, &mut owner_rect) }.is_ok() {
                            compute_cascaded_popout_position(
                                (
                                    owner_rect.left,
                                    owner_rect.top,
                                    owner_rect.right,
                                    owner_rect.bottom,
                                ),
                                owner_scale,
                                pw,
                                ph,
                                cascade_index,
                                virtual_screen_rect(),
                            )
                        } else {
                            flags |= SWP_NOMOVE;
                            (0, 0)
                        }
                    }
                    (ox, oy) => {
                        let mut owner_rect = RECT::default();
                        if unsafe { GetWindowRect(self.hwnd, &mut owner_rect) }.is_ok() {
                            let (cx, cy) = compute_cascaded_popout_position(
                                (
                                    owner_rect.left,
                                    owner_rect.top,
                                    owner_rect.right,
                                    owner_rect.bottom,
                                ),
                                owner_scale,
                                pw,
                                ph,
                                cascade_index,
                                virtual_screen_rect(),
                            );
                            let raw_x =
                                ox.map_or(cx, |lx| ((lx as f64) * owner_scale).round() as i32);
                            let raw_y =
                                oy.map_or(cy, |ly| ((ly as f64) * owner_scale).round() as i32);
                            clamp_physical_position_to_virtual_screen(raw_x, raw_y, pw, ph)
                        } else {
                            flags |= SWP_NOMOVE;
                            (0, 0)
                        }
                    }
                };
                unsafe {
                    let _ = SetWindowPos(child_hwnd, None, px, py, pw, ph, flags);
                    // Re-apply physical size if `SetWindowPos` landed on a monitor whose DPI
                    // differs from the owner window's monitor DPI.
                    let post_dpi = GetDpiForWindow(child_hwnd);
                    if post_dpi >= 48
                        && (post_dpi != owner_dpi
                            || ((post_dpi as f64) / 96.0 - owner_scale).abs() > 1e-4)
                    {
                        let dest_scale = (post_dpi as f64) / 96.0;
                        let adj_w = ((target_lw as f64) * dest_scale).round().max(1.0) as i32;
                        let adj_h = ((target_lh as f64) * dest_scale).round().max(1.0) as i32;
                        if adj_w != pw || adj_h != ph {
                            pw = adj_w;
                            ph = adj_h;
                            let mut adj_flags = SWP_NOZORDER | SWP_NOMOVE | SWP_FRAMECHANGED;
                            if !focus {
                                adj_flags |= SWP_NOACTIVATE;
                            }
                            let _ = SetWindowPos(child_hwnd, None, 0, 0, pw, ph, adj_flags);
                        }
                    }
                    let _ = controller.SetIsVisible(true);
                    let (rw, rh) = client_rect_physical_size(child_hwnd).unwrap_or((pw, ph));
                    apply_popout_bounds_if_changed(&self.state, &slot_id, &controller, rw, rh);
                    let _ = controller.NotifyParentWindowPositionChanged();
                    if focus {
                        let _ = SetForegroundWindow(child_hwnd);
                        let _ = controller
                            .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                }
                let need_prewarm = {
                    let st = self.state.borrow();
                    st.prewarmed_popouts.is_empty()
                        && st.prewarm_in_flight == 0
                        && st.is_game_overlay
                        && st.standalone_game_windows
                };
                if need_prewarm {
                    ensure_prewarmed_popout(&self.state);
                }
            }
            PopoutWindowCommand::Hide { slot_id } => {
                let target = {
                    let st = self.state.borrow();
                    st.managed_popouts
                        .get(&slot_id)
                        .map(|p| (p.hwnd, p.controller.clone()))
                };
                let Some((child_hwnd, controller)) = target else {
                    return;
                };
                unsafe {
                    let was_fg = GetForegroundWindow() == child_hwnd;
                    let _ = controller.SetIsVisible(false);
                    let _ = ShowWindow(child_hwnd, SW_HIDE);
                    if was_fg {
                        let _ = SetForegroundWindow(self.hwnd);
                    }
                }
            }
            PopoutWindowCommand::SetBounds {
                slot_id,
                x,
                y,
                width,
                height,
            } => {
                let target = {
                    let st = self.state.borrow();
                    st.managed_popouts
                        .get(&slot_id)
                        .map(|p| (p.hwnd, p.controller.clone(), st.scale_factor))
                };
                let Some((child_hwnd, controller, fallback_scale)) = target else {
                    return;
                };
                let owner_dpi = unsafe { GetDpiForWindow(self.hwnd) };
                let owner_scale = hwnd_dpi_scale(self.hwnd, fallback_scale);
                let child_scale_before = hwnd_dpi_scale(child_hwnd, owner_scale);
                let has_move = x.is_some() && y.is_some();
                let has_size = width.is_some() || height.is_some();
                // Use owner-relative DPI whenever `(x, y)` moves the popout so stale primary-monitor
                // `child_hwnd` DPI before moving never mis-scales position or size.
                let initial_scale = if has_move {
                    owner_scale
                } else {
                    child_scale_before
                };
                let (cur_w, cur_h) = client_rect_physical_size(child_hwnd).unwrap_or((640, 520));
                let (target_lw, target_lh) = {
                    let lw =
                        width.unwrap_or(((cur_w as f64) / child_scale_before).round().max(1.0) as u32);
                    let lh = height
                        .unwrap_or(((cur_h as f64) / child_scale_before).round().max(1.0) as u32);
                    clamp_managed_popout_dimensions(lw, lh)
                };
                let (mut pw, mut ph) = if has_size {
                    (
                        ((target_lw as f64) * initial_scale).round().max(1.0) as i32,
                        ((target_lh as f64) * initial_scale).round().max(1.0) as i32,
                    )
                } else {
                    (cur_w, cur_h)
                };
                let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
                if !has_size {
                    flags |= SWP_NOSIZE;
                }
                let (px, py) = if let (Some(lx), Some(ly)) = (x, y) {
                    clamp_physical_position_to_virtual_screen(
                        ((lx as f64) * owner_scale).round() as i32,
                        ((ly as f64) * owner_scale).round() as i32,
                        pw,
                        ph,
                    )
                } else {
                    flags |= SWP_NOMOVE;
                    (0, 0)
                };
                unsafe {
                    let _ = SetWindowPos(child_hwnd, None, px, py, pw, ph, flags);
                    if has_move && has_size {
                        let post_dpi = GetDpiForWindow(child_hwnd);
                        if post_dpi >= 48
                            && (post_dpi != owner_dpi
                                || ((post_dpi as f64) / 96.0 - initial_scale).abs() > 1e-4)
                        {
                            let dest_scale = (post_dpi as f64) / 96.0;
                            let adj_w = ((target_lw as f64) * dest_scale).round().max(1.0) as i32;
                            let adj_h = ((target_lh as f64) * dest_scale).round().max(1.0) as i32;
                            if adj_w != pw || adj_h != ph {
                                pw = adj_w;
                                ph = adj_h;
                                let _ = SetWindowPos(
                                    child_hwnd,
                                    None,
                                    0,
                                    0,
                                    pw,
                                    ph,
                                    SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE,
                                );
                            }
                        }
                    }
                    if has_size || has_move {
                        let (rw, rh) = client_rect_physical_size(child_hwnd).unwrap_or((pw, ph));
                        apply_popout_bounds_if_changed(&self.state, &slot_id, &controller, rw, rh);
                    }
                    let _ = controller.NotifyParentWindowPositionChanged();
                }
            }
            PopoutWindowCommand::SetTitle { slot_id, title } => {
                let child_hwnd = self
                    .state
                    .borrow()
                    .managed_popouts
                    .get(&slot_id)
                    .map(|p| p.hwnd);
                if let Some(hwnd) = child_hwnd {
                    let h = HSTRING::from(title.as_str());
                    unsafe {
                        let _ = SetWindowTextW(hwnd, PCWSTR(h.as_ptr()));
                    }
                }
            }
            PopoutWindowCommand::Focus { slot_id } => {
                let target = {
                    let st = self.state.borrow();
                    st.managed_popouts
                        .get(&slot_id)
                        .map(|p| (p.hwnd, p.controller.clone()))
                };
                if let Some((hwnd, controller)) = target {
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                        let _ = SetForegroundWindow(hwnd);
                        let _ = controller
                            .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                }
            }
            PopoutWindowCommand::StartDrag { slot_id } => {
                let child_hwnd = self
                    .state
                    .borrow()
                    .managed_popouts
                    .get(&slot_id)
                    .map(|p| p.hwnd);
                if let Some(hwnd) = child_hwnd {
                    start_owned_popout_syscommand(hwnd, SC_MOVE | HTCAPTION);
                }
            }
            PopoutWindowCommand::StartResize { slot_id, edge } => {
                let child_hwnd = self
                    .state
                    .borrow()
                    .managed_popouts
                    .get(&slot_id)
                    .map(|p| p.hwnd);
                if let Some(hwnd) = child_hwnd {
                    start_owned_popout_syscommand(hwnd, SC_SIZE | edge.to_win32_wmsz());
                }
            }
            PopoutWindowCommand::Close { slot_id } => {
                let removed = {
                    let mut st = self.state.borrow_mut();
                    let entry = st.managed_popouts.remove(&slot_id);
                    if let Some(ref p) = entry {
                        st.hwnd_to_slot.remove(&(p.hwnd.0 as isize));
                    }
                    entry
                };
                if let Some(mut p) = removed {
                    p.destroying = true;
                    destroy_owned_popout_window(p.hwnd, Some(p.controller));
                }
            }
            PopoutWindowCommand::CloseAll => {
                teardown_all_owned_popouts(&self.state);
            }
        }
    }
}

impl Drop for WindowsDCompHost {
    fn drop(&mut self) {
        // Hide the parent HWND BEFORE closing the WebView2 controller so tearing down the
        // DirectComposition visual never flashes the raw Win32 background before DestroyWindow.
        hide_hwnd_before_close(self.hwnd);
        let (comp, controller, webview, env, managed_popouts, prewarmed_popouts) = {
            let mut st = self.state.borrow_mut();
            // Invalidate any in-flight async environment/controller creation callbacks so they
            // cannot attach a WebView2 controller to `self.hwnd` after fallback to egui.
            st.init_generation = st.init_generation.wrapping_add(1);
            st.prewarm_generation = st.prewarm_generation.wrapping_add(1);
            st.ready = false;
            st.hwnd_to_slot.clear();
            (
                st.comp_controller.take(),
                st.controller.take(),
                st.webview.take(),
                st.env.take(),
                st.managed_popouts.drain().map(|(_, v)| v).collect::<Vec<_>>(),
                st.prewarmed_popouts.drain(..).collect::<Vec<_>>(),
            )
        };
        for mut p in managed_popouts {
            p.destroying = true;
            destroy_owned_popout_window(p.hwnd, Some(p.controller));
        }
        for p in prewarmed_popouts {
            destroy_owned_popout_window(p.hwnd, Some(p.controller));
        }
        if let Some(comp) = comp {
            unsafe {
                let _ = comp.SetRootVisualTarget(None::<&IUnknown>);
            }
            drop(comp);
        }
        if let Some(ctrl) = controller {
            unsafe {
                let _ = ctrl.Close();
            }
            drop(ctrl);
        }
        drop(webview);
        drop(env);
        // Detach the DirectComposition visual tree from `self.hwnd` synchronously so an egui
        // fallback can immediately create a standard HWND DXGI swapchain on the same window.
        unsafe {
            let _ = self.map_visual.SetContent(None::<&IUnknown>);
        }
        let _ = self.dcomp_target.take();
        unsafe {
            let _ = self.dcomp_device.Commit();
        }
    }
}

fn query_win32_os_pointer_state() -> OsPointerState {
    unsafe {
        os_pointer_state_from_raw(
            GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0,
            GetAsyncKeyState(i32::from(VK_RBUTTON.0)) < 0,
            GetAsyncKeyState(i32::from(VK_MBUTTON.0)) < 0,
            GetAsyncKeyState(i32::from(VK_XBUTTON1.0)) < 0,
            GetAsyncKeyState(i32::from(VK_XBUTTON2.0)) < 0,
            GetSystemMetrics(SM_SWAPBUTTON) != 0,
            GetKeyState(i32::from(VK_SHIFT.0)) < 0,
            GetKeyState(i32::from(VK_CONTROL.0)) < 0,
        )
    }
}

fn modifiers_to_virtual_keys(mods: WebViewModifierKeys) -> COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS {
    let mut keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE;
    if mods.left_button {
        keys = keys | COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_LEFT_BUTTON;
    }
    if mods.right_button {
        keys = keys | COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_RIGHT_BUTTON;
    }
    if mods.middle_button {
        keys = keys | COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_MIDDLE_BUTTON;
    }
    if mods.xbutton1 {
        keys = keys | COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_X_BUTTON1;
    }
    if mods.xbutton2 {
        keys = keys | COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_X_BUTTON2;
    }
    if mods.shift {
        keys = keys | COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_SHIFT;
    }
    if mods.ctrl {
        keys = keys | COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_CONTROL;
    }
    keys
}

fn apply_bounds_and_scale(
    hwnd: HWND,
    controller: &ICoreWebView2Controller,
    fallback_w: u32,
    fallback_h: u32,
    scale_factor: f64,
    last_applied: Option<(u32, u32, u64)>,
) -> Result<((u32, u32), bool), String> {
    // Always prefer the real Win32 GetClientRect physical pixel dimensions when non-empty so
    // WebView2's composition visual covers 100% of the client area with zero right/bottom margin.
    let (w, h) = client_rect_physical_size(hwnd)
        .map(|(cw, ch)| (cw.max(1) as u32, ch.max(1) as u32))
        .unwrap_or((fallback_w.max(1), fallback_h.max(1)));
    let scale_bits = scale_factor.to_bits();
    if last_applied == Some((w, h, scale_bits)) {
        return Ok(((w, h), false));
    }
    let scale_changed = last_applied.is_none_or(|(_, _, prev_scale)| prev_scale != scale_bits);
    let size_changed = last_applied.is_none_or(|(lw, lh, _)| lw != w || lh != h);
    unsafe {
        if scale_changed {
            if let Ok(ctrl3) = controller.cast::<ICoreWebView2Controller3>() {
                let _ = ctrl3.SetRasterizationScale(scale_factor);
            }
        }
        if size_changed {
            controller
                .SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: w as i32,
                    bottom: h as i32,
                })
                .map_err(|e| format!("ICoreWebView2Controller::SetBounds failed: {e}"))?;
        }
    }
    Ok(((w, h), true))
}

fn apply_popout_bounds_if_changed(
    state: &Rc<RefCell<AsyncWebViewState>>,
    slot_id: &str,
    controller: &ICoreWebView2Controller,
    w: i32,
    h: i32,
) {
    let target = (w.max(1), h.max(1));
    let should_apply = {
        let mut st = state.borrow_mut();
        if let Some(entry) = st.managed_popouts.get_mut(slot_id) {
            if entry.last_bounds == target {
                false
            } else {
                entry.last_bounds = target;
                true
            }
        } else {
            true
        }
    };
    if should_apply {
        unsafe {
            let _ = controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: target.0,
                bottom: target.1,
            });
        }
    }
}

fn start_webview2_environment_creation(
    hwnd: HWND,
    state: &Rc<RefCell<AsyncWebViewState>>,
) -> Result<(), String> {
    let (user_data_dir, browser_args, expected_gen) = {
        let mut st = state.borrow_mut();
        st.init_generation = st.init_generation.wrapping_add(1);
        (
            st.user_data_dir.clone(),
            st.browser_args.clone(),
            st.init_generation,
        )
    };
    let _ = fs::create_dir_all(&user_data_dir);
    let user_data_h = HSTRING::from(user_data_dir.as_os_str());

    let env_opts = CoreWebView2EnvironmentOptions::default();
    unsafe {
        env_opts.set_additional_browser_arguments(browser_args);
    }
    let env_opts_iface: ICoreWebView2EnvironmentOptions = env_opts.into();

    let state_env = Rc::clone(state);
    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |hr, env_opt| {
            if state_env.borrow().init_generation != expected_gen {
                return Ok(());
            }
            if let Err(err) = hr {
                if err.code().0 == HRESULT_ERROR_INVALID_STATE_RAW {
                    let fallback_dir = {
                        let mut st = state_env.borrow_mut();
                        if !st.used_isolated_user_data_fallback {
                            st.used_isolated_user_data_fallback = true;
                            let dir = fallback_isolated_user_data_dir(
                                &st.user_data_dir,
                                &st.fallback_profile_tag,
                                std::process::id(),
                            );
                            st.user_data_dir = dir.clone();
                            Some(dir)
                        } else {
                            None
                        }
                    };
                    if let Some(dir) = fallback_dir {
                        tracing::warn!(
                            "WebView2 shared user_data_dir hit ERROR_INVALID_STATE ({err}); retrying with isolated profile {}",
                            dir.display()
                        );
                        if let Err(retry_err) = start_webview2_environment_creation(hwnd, &state_env)
                        {
                            let mut st = state_env.borrow_mut();
                            st.recovering = false;
                            st.input_suppressed_until = None;
                            st.events.push_back(NativeWebViewEvent::Error(format!(
                                "CreateCoreWebView2EnvironmentWithOptions fallback failed: {retry_err}"
                            )));
                        }
                        return Ok(());
                    }
                }
                let mut st = state_env.borrow_mut();
                st.recovering = false;
                st.input_suppressed_until = None;
                st.events.push_back(NativeWebViewEvent::Error(format!(
                    "CreateCoreWebView2EnvironmentWithOptions failed: {err}"
                )));
                return Ok(());
            }
            let Some(env) = env_opt else {
                let mut st = state_env.borrow_mut();
                st.recovering = false;
                st.input_suppressed_until = None;
                st.events.push_back(NativeWebViewEvent::Error(
                    "CreateCoreWebView2EnvironmentWithOptions returned null environment".into(),
                ));
                return Ok(());
            };
            state_env.borrow_mut().env = Some(env.clone());

            let env3: ICoreWebView2Environment3 = match env.cast() {
                Ok(e3) => e3,
                Err(err) => {
                    let mut st = state_env.borrow_mut();
                    st.recovering = false;
                    st.input_suppressed_until = None;
                    st.events.push_back(NativeWebViewEvent::Error(format!(
                        "QueryInterface(ICoreWebView2Environment3) failed: {err}"
                    )));
                    return Ok(());
                }
            };

            let state_comp = Rc::clone(&state_env);
            let comp_handler =
                CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
                    move |hr2, comp_opt| {
                        if state_comp.borrow().init_generation != expected_gen {
                            if let Some(comp) = comp_opt {
                                if let Ok(ctrl) = comp.cast::<ICoreWebView2Controller>() {
                                    unsafe {
                                        let _ = ctrl.Close();
                                    }
                                }
                            }
                            return Ok(());
                        }
                        if let Err(err) = hr2 {
                            let mut st = state_comp.borrow_mut();
                            st.recovering = false;
                            st.input_suppressed_until = None;
                            st.events.push_back(NativeWebViewEvent::Error(format!(
                                "CreateCoreWebView2CompositionController failed: {err}"
                            )));
                            return Ok(());
                        }
                        let Some(comp) = comp_opt else {
                            let mut st = state_comp.borrow_mut();
                            st.recovering = false;
                            st.input_suppressed_until = None;
                            st.events.push_back(NativeWebViewEvent::Error(
                                "CreateCoreWebView2CompositionController returned null".into(),
                            ));
                            return Ok(());
                        };
                        if let Err(err) = finish_composition_setup(hwnd, &state_comp, comp) {
                            let mut st = state_comp.borrow_mut();
                            st.recovering = false;
                            st.input_suppressed_until = None;
                            st.events.push_back(NativeWebViewEvent::Error(err));
                        }
                        Ok(())
                    },
                ));

            unsafe {
                if let Err(err) = env3.CreateCoreWebView2CompositionController(hwnd, &comp_handler)
                {
                    let mut st = state_env.borrow_mut();
                    st.recovering = false;
                    st.input_suppressed_until = None;
                    st.events.push_back(NativeWebViewEvent::Error(format!(
                        "CreateCoreWebView2CompositionController call failed: {err}"
                    )));
                }
            }
            Ok(())
        },
    ));

    let call_res = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(user_data_h.as_ptr()),
            &env_opts_iface,
            &env_handler,
        )
    };
    if let Err(err) = call_res {
        if err.code().0 == HRESULT_ERROR_INVALID_STATE_RAW {
            let fallback_dir = {
                let mut st = state.borrow_mut();
                if !st.used_isolated_user_data_fallback {
                    st.used_isolated_user_data_fallback = true;
                    let dir = fallback_isolated_user_data_dir(
                        &st.user_data_dir,
                        &st.fallback_profile_tag,
                        std::process::id(),
                    );
                    st.user_data_dir = dir.clone();
                    Some(dir)
                } else {
                    None
                }
            };
            if let Some(dir) = fallback_dir {
                tracing::warn!(
                    "WebView2 shared user_data_dir hit synchronous ERROR_INVALID_STATE ({err}); retrying with isolated profile {}",
                    dir.display()
                );
                return start_webview2_environment_creation(hwnd, state);
            }
        }
        return Err(format!(
            "CreateCoreWebView2EnvironmentWithOptions call failed: {err}"
        ));
    }
    Ok(())
}

fn process_failed_kind_label(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> &'static str {
    match kind {
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => "browser_process_exited",
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => "render_process_exited",
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
            "render_process_unresponsive"
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => {
            "frame_render_process_exited"
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED => "utility_process_exited",
        COREWEBVIEW2_PROCESS_FAILED_KIND_SANDBOX_HELPER_PROCESS_EXITED => {
            "sandbox_helper_process_exited"
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => "gpu_process_exited",
        COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_PLUGIN_PROCESS_EXITED => {
            "ppapi_plugin_process_exited"
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_BROKER_PROCESS_EXITED => {
            "ppapi_broker_process_exited"
        }
        _ => "unknown_process_exited",
    }
}

fn process_failed_reason_label(reason: COREWEBVIEW2_PROCESS_FAILED_REASON) -> &'static str {
    match reason {
        COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED => "unexpected",
        COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE => "unresponsive",
        COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => "terminated",
        COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => "crashed",
        COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => "launch_failed",
        COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => "out_of_memory",
        COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED => "profile_deleted",
        _ => "unknown",
    }
}

fn finish_composition_setup(
    hwnd: HWND,
    state: &Rc<RefCell<AsyncWebViewState>>,
    comp: ICoreWebView2CompositionController,
) -> Result<(), String> {
    let controller: ICoreWebView2Controller = comp
        .cast()
        .map_err(|e| format!("QueryInterface(ICoreWebView2Controller) failed: {e}"))?;
    let (
        ui_visual,
        dcomp_device,
        w,
        h,
        scale,
        visible,
        enable_devtools,
        ad_url,
        pending_content,
        pending_scripts,
    ) = {
        let mut st = state.borrow_mut();
        (
            st.ui_visual.clone(),
            st.dcomp_device.clone(),
            st.width,
            st.height,
            st.scale_factor,
            st.visible,
            st.enable_devtools,
            st.ad_url.clone(),
            st.pending_content.take(),
            st.pending_scripts.drain(..).collect::<Vec<_>>(),
        )
    };
    let target_unk: IUnknown = ui_visual
        .cast()
        .map_err(|e| format!("Cast ui_visual to IUnknown failed: {e}"))?;

    unsafe {
        comp.SetRootVisualTarget(&target_unk)
            .map_err(|e| format!("SetRootVisualTarget failed: {e}"))?;

        if let Ok(ctrl2) = controller.cast::<ICoreWebView2Controller2>() {
            ctrl2
                .SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 0,
                    R: 0,
                    G: 0,
                    B: 0,
                })
                .map_err(|e| format!("SetDefaultBackgroundColor failed: {e}"))?;
        }

        if let Ok(ctrl3) = controller.cast::<ICoreWebView2Controller3>() {
            let _ = ctrl3.SetShouldDetectMonitorScaleChanges(false);
            let _ = ctrl3.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS);
        }
    }

    let ((applied_w, applied_h), _) =
        apply_bounds_and_scale(hwnd, &controller, w, h, scale, None)?;

    let webview = unsafe {
        controller
            .CoreWebView2()
            .map_err(|e| format!("CoreWebView2() failed: {e}"))?
    };

    // Configure hardened native-game WebView2 settings (no browser accelerators, no URL status
    // bar, no zoom/pinch/swipe/autofill/PDF chrome/SmartScreen/external drop; context menu
    // filtered via `add_ContextMenuRequested` below).
    unsafe {
        if let Ok(settings) = webview.Settings() {
            let _ = settings.SetAreDevToolsEnabled(enable_devtools);
            let _ = settings.SetAreDefaultContextMenusEnabled(true);
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(false);
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            // DMRun uses the authenticated loopback WebSocket bridge for all host IPC, never
            // WebView2 `WebMessage`, so disabling WebMessage guarantees external ad frames like
            // `byond.com` can NEVER send host IPC messages.
            let _ = settings.SetIsWebMessageEnabled(false);
            if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
            }
            if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                let _ = s4.SetIsPasswordAutosaveEnabled(false);
                let _ = s4.SetIsGeneralAutofillEnabled(false);
            }
            if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
                let _ = s5.SetIsPinchZoomEnabled(false);
            }
            if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
                let _ = s6.SetIsSwipeNavigationEnabled(false);
            }
            if let Ok(s7) = settings.cast::<ICoreWebView2Settings7>() {
                let _ = s7.SetHiddenPdfToolbarItems(COREWEBVIEW2_PDF_TOOLBAR_ITEMS(0x1FFF));
            }
            if let Ok(s8) = settings.cast::<ICoreWebView2Settings8>() {
                let _ = s8.SetIsReputationCheckingRequired(false);
            }
        }
        if let Ok(ctrl4) = controller.cast::<ICoreWebView2Controller4>() {
            let _ = ctrl4.SetAllowExternalDrop(false);
        }
    }

    // 1. Suppress browser accelerator keys while still delivering DOM `keydown` (so game hotkeys
    //    F1..F12 and Ctrl+A..Z reach the shell/inputs). Only pure browser hardware keys
    //    (VK_BROWSER_BACK..=VK_BROWSER_HOME, 0xA6..=0xAC) and optional DevTools Ctrl+Shift+I
    //    (when `enable_devtools` is true) are marked handled.
    let webview_accel = webview.clone();
    let accel_handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        unsafe {
            if let Ok(args2) = args.cast::<ICoreWebView2AcceleratorKeyPressedEventArgs2>() {
                let _ = args2.SetIsBrowserAcceleratorKeyEnabled(false);
            }
            let mut vk = 0u32;
            let _ = args.VirtualKey(&mut vk);
            if is_browser_hardware_vk(vk) {
                let _ = args.SetHandled(true);
                return Ok(());
            }
            if enable_devtools && vk == 0x49 {
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
                let _ = args.KeyEventKind(&mut kind);
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                    let ctrl = GetKeyState(i32::from(VK_CONTROL.0)) < 0;
                    let shift = GetKeyState(i32::from(VK_SHIFT.0)) < 0;
                    let alt = GetKeyState(i32::from(VK_MENU.0)) < 0;
                    if ctrl && shift && !alt {
                        let _ = webview_accel.OpenDevToolsWindow();
                        let _ = args.SetHandled(true);
                    }
                }
            }
        }
        Ok(())
    }));
    let mut accel_token = 0i64;
    unsafe {
        let _ = controller.add_AcceleratorKeyPressed(&accel_handler, &mut accel_token);
    }

    // 2. Filter default context menu: suppress on bare non-editable/non-selection surfaces unless
    //    DevTools is enabled, and prune browser chrome entries down to the editing allowlist.
    register_filtered_context_menu_handler(&webview, enable_devtools);

    // 3. Managed standalone owned pop-out windows (`about:blank?dmrun_slot=...&token=...`)
    //    authenticated with the per-process loopback bridge token (allowed without user gesture
    //    so BYOND-style game panels open directly in owned OS windows via the pre-warmed pool),
    //    plus legacy user-initiated `about:blank` / same-origin pop-outs; all external, cross-port,
    //    or unauthenticated script-initiated popups are strictly blocked.
    let state_new_win = Rc::clone(state);
    let new_win_handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(a) = args else {
            return Ok(());
        };
        let mut raw_uri = PWSTR::null();
        let uri = if unsafe { a.Uri(&mut raw_uri) }.is_ok() {
            take_pwstr(raw_uri)
        } else {
            String::new()
        };
        let mut raw_user_initiated = BOOL(0);
        let user_initiated = unsafe { a.IsUserInitiated(&mut raw_user_initiated) }.is_ok()
            && raw_user_initiated.as_bool();
        let (allowed_origin, bridge_token) = {
            let st = state_new_win.borrow();
            (st.allowed_origin.clone(), st.bridge_token.clone())
        };
        if let Some(spec) = parse_managed_popout_slot(&uri, bridge_token.as_deref()) {
            handle_managed_new_window_request(&state_new_win, &a, spec);
        } else if user_initiated && super::is_allowed_popout_uri(&uri, allowed_origin.as_deref()) {
            tracing::info!("Allowed user-initiated native WebView2 pop-out window: {uri}");
            let _ = unsafe { a.SetHandled(false) };
        } else {
            tracing::warn!(
                "Blocked external WebView2 popup (user_initiated={user_initiated}): {uri}"
            );
            let _ = unsafe { a.SetHandled(true) };
        }
        Ok(())
    }));
    let mut new_win_token = 0i64;
    unsafe {
        let _ = webview.add_NewWindowRequested(&new_win_handler, &mut new_win_token);
    }

    // 4. Restrict top-level navigation strictly to our initial loopback origin, `about:blank`,
    //    `about:srcdoc`, and `data:` URIs. Subframe navigation additionally permits scoped
    //    `https://` BYOND ad splash URLs ONLY while `ad_frame_active` is true.
    let state_nav_start = Rc::clone(state);
    let nav_start_handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut raw_uri = PWSTR::null();
        let uri = if unsafe { args.Uri(&mut raw_uri) }.is_ok() {
            take_pwstr(raw_uri)
        } else {
            String::new()
        };
        let allowed_origin = state_nav_start.borrow().allowed_origin.clone();
        if !is_allowed_navigation_uri(&uri, allowed_origin.as_deref()) {
            tracing::warn!("Blocked non-loopback WebView2 main-frame navigation: {uri}");
            let _ = unsafe { args.SetCancel(true) };
        }
        Ok(())
    }));
    let state_frame_nav_start = Rc::clone(state);
    let frame_nav_start_handler =
        NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut raw_uri = PWSTR::null();
            let uri = if unsafe { args.Uri(&mut raw_uri) }.is_ok() {
                take_pwstr(raw_uri)
            } else {
                String::new()
            };
            let (allowed_origin, ad_origin, ad_active) = {
                let st = state_frame_nav_start.borrow();
                (
                    st.allowed_origin.clone(),
                    st.ad_origin.clone(),
                    st.ad_frame_active.load(Ordering::Acquire),
                )
            };
            let allowed = is_allowed_navigation_uri(&uri, allowed_origin.as_deref())
                || super::is_allowed_ad_subframe_uri(
                    &uri,
                    ad_origin.as_deref(),
                    allowed_origin.as_deref(),
                    ad_active,
                );
            if !allowed {
                tracing::warn!("Blocked non-loopback WebView2 subframe navigation: {uri}");
                let _ = unsafe { args.SetCancel(true) };
            }
            Ok(())
        }));
    let mut nav_start_token = 0i64;
    unsafe {
        webview
            .add_NavigationStarting(&nav_start_handler, &mut nav_start_token)
            .map_err(|e| format!("Register NavigationStarting: {e}"))?;
        let mut frame_token = 0i64;
        webview
            .add_FrameNavigationStarting(&frame_nav_start_handler, &mut frame_token)
            .map_err(|e| format!("Register FrameNavigationStarting: {e}"))?;
    }

    // 4b. Inject isolated `gamesplash.html` shim scoped strictly to `ad_url` so official BYOND
    //     ad cards invoke `window.loadsplash()` on load without exposing any host IPC or tokens.
    if let Some(shim_js) = super::build_byond_gamesplash_shim_js(&ad_url) {
        let shim_h = HSTRING::from(shim_js);
        let shim_handler =
            AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            let _ = webview
                .AddScriptToExecuteOnDocumentCreated(PCWSTR(shim_h.as_ptr()), &shim_handler);
        }
    }

    // Track WebView2 cursor changes so winit mirrors hand/text/resize cursors seamlessly.
    let state_cursor = Rc::clone(state);
    let cursor_handler = CursorChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(ctrl) = sender {
            let mut cursor_id = 0u32;
            if unsafe { ctrl.SystemCursorId(&mut cursor_id) }.is_ok() {
                let mut st = state_cursor.borrow_mut();
                st.last_system_cursor_id = Some(cursor_id);
                st.events
                    .push_back(NativeWebViewEvent::CursorChanged {
                        system_cursor_id: cursor_id,
                    });
            }
        }
        Ok(())
    }));
    let mut cursor_token = 0i64;
    unsafe {
        let _ = comp.add_CursorChanged(&cursor_handler, &mut cursor_token);
    }

    // Track navigation completion, re-sync bounds to live GetClientRect, and commit DComp.
    let state_nav = Rc::clone(state);
    let ctrl_nav = controller.clone();
    let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
        let ok = args
            .and_then(|a| {
                let mut success = windows_core::BOOL(0);
                unsafe { a.IsSuccess(&mut success) }.ok().map(|_| success.as_bool())
            })
            .unwrap_or(true);
        let (dcomp_nav, cur_w, cur_h, cur_scale, last_applied) = {
            let st = state_nav.borrow();
            (
                st.dcomp_device.clone(),
                st.width,
                st.height,
                st.scale_factor,
                st.applied_bounds_and_scale,
            )
        };
        let synced =
            apply_bounds_and_scale(hwnd, &ctrl_nav, cur_w, cur_h, cur_scale, last_applied).ok();
        let commit_err = unsafe {
            let _ = ctrl_nav.NotifyParentWindowPositionChanged();
            dcomp_nav.Commit().err()
        };
        let mut st = state_nav.borrow_mut();
        st.input_suppressed_until = None;
        if let Some(err) = commit_err {
            tracing::warn!("IDCompositionDesktopDevice::Commit(nav_completed) failed: {err}");
            st.dcomp_commit_failed.store(true, Ordering::Release);
            st.gpu_health_check_needed.store(true, Ordering::Release);
        }
        if let Some(((nw, nh), changed)) = synced {
            if changed {
                st.width = nw;
                st.height = nh;
                st.applied_bounds_and_scale = Some((nw, nh, cur_scale.to_bits()));
            }
        }
        st.events
            .push_back(NativeWebViewEvent::NavigationCompleted { ok });
        Ok(())
    }));
    let mut nav_token = 0i64;
    unsafe {
        let _ = webview.add_NavigationCompleted(&nav_handler, &mut nav_token);
    }

    // Track WebView2 Win32 focus ownership (`GotFocus` / `LostFocus`) and prevent Tab/Shift+Tab
    // or IME popup dismissal from ejecting keyboard focus out to `winit`'s parent HWND.
    let state_got_focus = Rc::clone(state);
    let got_focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
        state_got_focus.borrow_mut().webview_has_focus = true;
        Ok(())
    }));
    let mut got_focus_token = 0i64;
    unsafe {
        let _ = controller.add_GotFocus(&got_focus_handler, &mut got_focus_token);
    }

    let state_lost_focus = Rc::clone(state);
    let lost_focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
        state_lost_focus.borrow_mut().webview_has_focus = false;
        Ok(())
    }));
    let mut lost_focus_token = 0i64;
    unsafe {
        let _ = controller.add_LostFocus(&lost_focus_handler, &mut lost_focus_token);
    }

    let state_move_focus = Rc::clone(state);
    let move_focus_handler = MoveFocusRequestedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let is_visible = state_move_focus.borrow().visible;
            if is_visible {
                unsafe {
                    let _ = args.SetHandled(true);
                }
            }
        }
        Ok(())
    }));
    let mut move_focus_token = 0i64;
    unsafe {
        let _ = controller.add_MoveFocusRequested(&move_focus_handler, &mut move_focus_token);
    }

    // Auto-recover if WebView2 browser/renderer/GPU process crashes (e.g. Windows TSF/IME or GPU
    // reset) so `ui_visual` never disappears permanently exposing a solid-black border.
    let state_pf = Rc::clone(state);
    let pf_handler = ProcessFailedEventHandler::create(Box::new(move |sender, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
        let mut reason_opt: Option<COREWEBVIEW2_PROCESS_FAILED_REASON> = None;
        if let Some(a) = args {
            unsafe {
                let _ = a.ProcessFailedKind(&mut kind);
                if let Ok(a2) = a.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                    let mut r = COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED;
                    if a2.Reason(&mut r).is_ok() {
                        reason_opt = Some(r);
                    }
                }
            }
        }
        let kind_label = process_failed_kind_label(kind);
        let reason_label = reason_opt
            .map(process_failed_reason_label)
            .unwrap_or("unknown");
        tracing::error!("WebView2 ProcessFailed (kind={kind_label}, reason={reason_label})");

        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED {
            // Immediately alert the host to probe DX12 `GetDeviceRemovedReason()` & DComp health.
            state_pf
                .borrow()
                .gpu_health_check_needed
                .store(true, Ordering::Release);
        }

        let is_reloadable = matches!(
            kind,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                | COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED
                | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
                | COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED
        );
        let needs_full_recreate = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
        if !is_reloadable && !needs_full_recreate {
            state_pf
                .borrow_mut()
                .events
                .push_back(NativeWebViewEvent::ProcessFailed {
                    kind: kind_label.to_string(),
                    recreated: false,
                });
            return Ok(());
        }

        let (allow_recover, already_recovering, recent_crashes) = {
            let mut st = state_pf.borrow_mut();
            if st.recovering {
                (false, true, st.crash_limiter.recent_count())
            } else {
                let allowed = st.crash_limiter.record_and_allow(Instant::now());
                (allowed, false, st.crash_limiter.recent_count())
            }
        };

        if already_recovering {
            tracing::warn!(
                "WebView2 ProcessFailed({kind_label}) ignored while recreation is already in flight"
            );
            return Ok(());
        }
        if !allow_recover {
            tracing::error!(
                "WebView2 ProcessFailed({kind_label}) hit rate limit ({recent_crashes} crashes in 60s); pausing auto-recovery"
            );
            state_pf
                .borrow_mut()
                .events
                .push_back(NativeWebViewEvent::ProcessFailed {
                    kind: kind_label.to_string(),
                    recreated: false,
                });
            return Ok(());
        }

        // Tear down ALL owned popouts (active + prewarmed) and bump `prewarm_generation`
        // before BOTH render-process reload and full environment recreation so dead controllers
        // or stale browser-environment handles can never poison new standalone game windows.
        teardown_all_owned_popouts(&state_pf);

        let mut reload_ok = false;
        if is_reloadable {
            let (dcomp_pf, wv_opt, ctrl_opt, last_url, w, h, scale) = {
                let mut st = state_pf.borrow_mut();
                // Suppress synchronous `SendMouseInput`/`MoveFocus` until reload finishes so
                // UI-thread mouse forwarding never wedges on a restarting GPU/renderer process.
                st.input_suppressed_until = Some(Instant::now() + PROCESS_RECOVERY_INPUT_SUPPRESS);
                (
                    st.dcomp_device.clone(),
                    sender.or_else(|| st.webview.clone()),
                    st.controller.clone(),
                    st.last_url.clone(),
                    st.width,
                    st.height,
                    st.scale_factor,
                )
            };
            if let Some(wv) = wv_opt {
                let reloaded = unsafe { wv.Reload() }.is_ok()
                    || last_url.as_deref().is_some_and(|url| {
                        let h_url = HSTRING::from(url);
                        unsafe { wv.Navigate(PCWSTR(h_url.as_ptr())) }.is_ok()
                    });
                if reloaded {
                    if let Some(ctrl) = ctrl_opt {
                        let synced = apply_bounds_and_scale(hwnd, &ctrl, w, h, scale, None).ok();
                        unsafe {
                            if let Ok(ctrl2) = ctrl.cast::<ICoreWebView2Controller2>() {
                                let _ = ctrl2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                                    A: 0,
                                    R: 0,
                                    G: 0,
                                    B: 0,
                                });
                            }
                            let _ = ctrl.NotifyParentWindowPositionChanged();
                        }
                        if let Some(((nw, nh), _)) = synced {
                            let mut st = state_pf.borrow_mut();
                            st.width = nw;
                            st.height = nh;
                            st.applied_bounds_and_scale = Some((nw, nh, scale.to_bits()));
                        }
                    }
                    if let Err(err) = unsafe { dcomp_pf.Commit() } {
                        tracing::warn!(
                            "IDCompositionDesktopDevice::Commit(process_failed_reload) failed: {err}"
                        );
                        let st = state_pf.borrow();
                        st.dcomp_commit_failed.store(true, Ordering::Release);
                        st.gpu_health_check_needed.store(true, Ordering::Release);
                    }
                    reload_ok = true;
                    tracing::warn!("WebView2 ProcessFailed({kind_label}): reloaded WebView cleanly");
                }
            }
        }

        let mut recreated = false;
        if needs_full_recreate || !reload_ok {
            tracing::warn!(
                "WebView2 ProcessFailed({kind_label}): tearing down dead controller and recreating WebView2 environment"
            );
            teardown_all_owned_popouts(&state_pf);
            let (dcomp_pf, old_comp, old_ctrl, old_wv, old_env) = {
                let mut st = state_pf.borrow_mut();
                st.ready = false;
                st.suspend_requested = false;
                st.webview_has_focus = false;
                st.applied_bounds_and_scale = None;
                st.recovering = true;
                st.input_suppressed_until = Some(Instant::now() + PROCESS_RECOVERY_INPUT_SUPPRESS);
                if st.pending_content.is_none() {
                    st.pending_content = st.last_url.clone().map(PendingContent::Url);
                }
                (
                    st.dcomp_device.clone(),
                    st.comp_controller.take(),
                    st.controller.take(),
                    st.webview.take(),
                    st.env.take(),
                )
            };
            if let Some(comp_old) = old_comp {
                unsafe {
                    let _ = comp_old.SetRootVisualTarget(None::<&IUnknown>);
                }
                drop(comp_old);
            }
            if let Some(ctrl_old) = old_ctrl {
                unsafe {
                    let _ = ctrl_old.Close();
                }
                drop(ctrl_old);
            }
            drop(old_wv);
            drop(old_env);
            if let Err(err) = unsafe { dcomp_pf.Commit() } {
                tracing::warn!(
                    "IDCompositionDesktopDevice::Commit(process_failed_teardown) failed: {err}"
                );
                let st = state_pf.borrow();
                st.dcomp_commit_failed.store(true, Ordering::Release);
                st.gpu_health_check_needed.store(true, Ordering::Release);
            }
            match start_webview2_environment_creation(hwnd, &state_pf) {
                Ok(()) => {
                    recreated = true;
                }
                Err(err) => {
                    let mut st = state_pf.borrow_mut();
                    st.recovering = false;
                    st.input_suppressed_until = None;
                    st.events.push_back(NativeWebViewEvent::Error(format!(
                        "WebView2 recovery after {kind_label} failed: {err}"
                    )));
                }
            }
        }

        state_pf
            .borrow_mut()
            .events
            .push_back(NativeWebViewEvent::ProcessFailed {
                kind: kind_label.to_string(),
                recreated,
            });
        Ok(())
    }));
    let mut pf_token = 0i64;
    unsafe {
        let _ = webview.add_ProcessFailed(&pf_handler, &mut pf_token);
    }

    unsafe {
        controller
            .SetIsVisible(visible)
            .map_err(|e| format!("SetIsVisible(init) failed: {e}"))?;
        let _ = controller.NotifyParentWindowPositionChanged();
        if visible && GetForegroundWindow() == hwnd {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    if let Some(content) = pending_content {
        unsafe {
            match content {
                PendingContent::Url(url) => {
                    state.borrow_mut().last_url = Some(url.clone());
                    let h = HSTRING::from(url.as_str());
                    webview
                        .Navigate(PCWSTR(h.as_ptr()))
                        .map_err(|e| format!("Navigate(pending) failed: {e}"))?;
                }
                PendingContent::Html(html) => {
                    let h = HSTRING::from(html.as_str());
                    webview
                        .NavigateToString(PCWSTR(h.as_ptr()))
                        .map_err(|e| format!("NavigateToString(pending) failed: {e}"))?;
                }
            }
        }
    }

    for js in pending_scripts {
        let h = HSTRING::from(js.as_str());
        unsafe {
            let _ = webview.ExecuteScript(
                PCWSTR(h.as_ptr()),
                None::<&ICoreWebView2ExecuteScriptCompletedHandler>,
            );
        }
    }

    unsafe {
        dcomp_device
            .Commit()
            .map_err(|e| format!("IDCompositionDevice::Commit(wv2) failed: {e}"))?;
    }

    let should_prewarm = {
        let mut st = state.borrow_mut();
        st.width = applied_w;
        st.height = applied_h;
        st.applied_bounds_and_scale = Some((applied_w, applied_h, scale.to_bits()));
        st.comp_controller = Some(comp);
        st.controller = Some(controller);
        st.webview = Some(webview);
        st.ready = true;
        st.suspend_requested = false;
        st.recovering = false;
        st.input_suppressed_until = None;
        st.events.push_back(NativeWebViewEvent::Ready);
        st.is_game_overlay && st.standalone_game_windows
    };
    if should_prewarm {
        ensure_prewarmed_popout(state);
    }
    Ok(())
}

const OWNED_POPOUT_CLASS_NAME: &str = "DMRunOwnedPopoutWindow";

fn current_module_hinstance() -> HINSTANCE {
    unsafe { HINSTANCE(GetModuleHandleW(std::ptr::null())) }
}

fn hwnd_dpi_scale(hwnd: HWND, fallback: f64) -> f64 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi >= 48 {
        (dpi as f64) / 96.0
    } else {
        fallback.max(0.5)
    }
}

fn virtual_screen_rect() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

fn clamp_physical_position_to_virtual_screen(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let (vx, vy, vw, vh) = virtual_screen_rect();
    if vw <= 0 || vh <= 0 {
        return (x, y);
    }
    let max_x = (vx + vw - w.min(vw)).max(vx);
    let max_y = (vy + vh - h.min(vh)).max(vy);
    (x.clamp(vx, max_x), y.clamp(vy, max_y))
}

fn start_owned_popout_syscommand(hwnd: HWND, syscommand: u32) -> bool {
    unsafe {
        let primary_vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        if GetAsyncKeyState(i32::from(primary_vk.0)) >= 0 {
            return false;
        }
        if GetForegroundWindow() != hwnd {
            let _ = SetForegroundWindow(hwnd);
        }
        let _ = ReleaseCapture();
        PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM(syscommand as usize),
            LPARAM(0),
        )
        .is_ok()
    }
}

fn apply_owned_popout_dwm_chrome(hwnd: HWND, dark: bool) {
    install_window_class_background(hwnd, dark, true);
    apply_dwm_theme_attributes(hwnd, dark);
    unsafe {
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            std::mem::size_of_val(&corner) as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

fn ensure_owned_popout_class_registered() -> Result<(), String> {
    static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            let class_h = HSTRING::from(OWNED_POPOUT_CLASS_NAME);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(owned_popout_wnd_proc),
                hInstance: current_module_hinstance(),
                hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
                hbrBackground: HBRUSH(dark_game_background_brush() as *mut c_void),
                lpszClassName: PCWSTR(class_h.as_ptr()),
                ..Default::default()
            };
            let atom = unsafe { RegisterClassExW(&wc) };
            if atom == 0 {
                Err("RegisterClassExW(DMRunOwnedPopoutWindow) failed".to_string())
            } else {
                Ok(())
            }
        })
        .clone()
}

unsafe extern "system" fn owned_popout_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                // Remove Win32 non-client caption/borders so TGUI's own titlebar sits flush
                // while DWM still renders Win11 rounded corners, 1px dark border, and shadow.
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_GETMINMAXINFO => {
            if lparam.0 != 0 {
                let mmi = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let scale = hwnd_dpi_scale(hwnd, 1.0);
                mmi.ptMinTrackSize.x = ((MIN_MANAGED_POPOUT_WIDTH as f64) * scale).round() as i32;
                mmi.ptMinTrackSize.y = ((MIN_MANAGED_POPOUT_HEIGHT as f64) * scale).round() as i32;
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const PopoutWndUserData;
            if !ptr.is_null() {
                let data = unsafe { &*ptr };
                if let Some(state_rc) = data.state.upgrade() {
                    if let Some((w, h)) = client_rect_physical_size(hwnd) {
                        let target = (w.max(1), h.max(1));
                        let ctrl = state_rc.try_borrow_mut().ok().and_then(|mut st| {
                            let slot = st.hwnd_to_slot.get(&data.hwnd_key)?.clone();
                            let entry = st.managed_popouts.get_mut(&slot)?;
                            if entry.last_bounds == target {
                                return None;
                            }
                            entry.last_bounds = target;
                            Some(entry.controller.clone())
                        });
                        if let Some(ctrl) = ctrl {
                            unsafe {
                                let _ = ctrl.SetBounds(RECT {
                                    left: 0,
                                    top: 0,
                                    right: target.0,
                                    bottom: target.1,
                                });
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOVE => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const PopoutWndUserData;
            if !ptr.is_null() {
                let data = unsafe { &*ptr };
                if let Some(state_rc) = data.state.upgrade() {
                    let ctrl = state_rc.try_borrow().ok().and_then(|st| {
                        st.hwnd_to_slot
                            .get(&data.hwnd_key)
                            .and_then(|slot| st.managed_popouts.get(slot))
                            .map(|p| p.controller.clone())
                    });
                    if let Some(ctrl) = ctrl {
                        unsafe {
                            let _ = ctrl.NotifyParentWindowPositionChanged();
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            if lparam.0 != 0 {
                let suggested = unsafe { &*(lparam.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        (suggested.right - suggested.left).max(1),
                        (suggested.bottom - suggested.top).max(1),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const PopoutWndUserData;
            if !ptr.is_null() {
                let data = unsafe { &*ptr };
                if let Some(state_rc) = data.state.upgrade() {
                    let action = state_rc.try_borrow_mut().ok().and_then(|mut st| {
                        let slot_id = st.hwnd_to_slot.get(&data.hwnd_key)?.clone();
                        let (destroying, ctrl, owner) = {
                            let entry = st.managed_popouts.get(&slot_id)?;
                            (entry.destroying, entry.controller.clone(), st.owner_hwnd)
                        };
                        if destroying {
                            None
                        } else {
                            st.events
                                .push_back(NativeWebViewEvent::PopoutCloseRequested { slot_id });
                            Some((ctrl, owner))
                        }
                    });
                    if let Some((ctrl, owner)) = action {
                        unsafe {
                            let was_fg = GetForegroundWindow() == hwnd;
                            let _ = ctrl.SetIsVisible(false);
                            let _ = ShowWindow(hwnd, SW_HIDE);
                            if was_fg {
                                let _ = SetForegroundWindow(owner);
                            }
                        }
                        return LRESULT(0);
                    }
                }
            }
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *mut PopoutWndUserData;
            if !ptr.is_null() {
                let data = unsafe { Box::from_raw(ptr) };
                if let Some(state_rc) = data.state.upgrade() {
                    if let Ok(mut st) = state_rc.try_borrow_mut() {
                        if let Some(slot_id) = st.hwnd_to_slot.remove(&data.hwnd_key) {
                            st.managed_popouts.remove(&slot_id);
                        }
                        st.prewarmed_popouts
                            .retain(|p| (p.hwnd.0 as isize) != data.hwnd_key);
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn teardown_all_owned_popouts(state: &Rc<RefCell<AsyncWebViewState>>) {
    let (managed, prewarmed) = {
        let mut st = state.borrow_mut();
        st.prewarm_generation = st.prewarm_generation.wrapping_add(1);
        st.hwnd_to_slot.clear();
        let managed: Vec<ManagedPopoutWindow> =
            st.managed_popouts.drain().map(|(_, v)| v).collect();
        let prewarmed: Vec<PrewarmedPopout> = st.prewarmed_popouts.drain(..).collect();
        (managed, prewarmed)
    };
    for mut p in managed {
        p.destroying = true;
        destroy_owned_popout_window(p.hwnd, Some(p.controller));
    }
    for p in prewarmed {
        destroy_owned_popout_window(p.hwnd, Some(p.controller));
    }
}

fn register_filtered_context_menu_handler(webview: &ICoreWebView2, enable_devtools: bool) {
    if let Ok(wv11) = webview.cast::<ICoreWebView2_11>() {
        let ctx_handler = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            unsafe {
                let (is_editable, has_selection) = match args.ContextMenuTarget() {
                    Ok(target) => {
                        let mut editable = BOOL(0);
                        let mut selection = BOOL(0);
                        let _ = target.IsEditable(&mut editable);
                        let _ = target.HasSelection(&mut selection);
                        (editable.as_bool(), selection.as_bool())
                    }
                    Err(_) => (false, false),
                };
                if !is_editable && !has_selection && !enable_devtools {
                    let _ = args.SetHandled(true);
                    return Ok(());
                }
                let Ok(items) = args.MenuItems() else {
                    let _ = args.SetHandled(true);
                    return Ok(());
                };
                let mut count = 0u32;
                if items.Count(&mut count).is_err() || count == 0 {
                    let _ = args.SetHandled(true);
                    return Ok(());
                }

                // Prune disallowed entries and trailing/duplicate separators in reverse order.
                let mut seen_non_sep_after = false;
                let mut prev_kept_sep = false;
                for idx in (0..count).rev() {
                    let Ok(item) = items.GetValueAtIndex(idx) else {
                        let _ = items.RemoveValueAtIndex(idx);
                        continue;
                    };
                    let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND;
                    let _ = item.Kind(&mut kind);
                    if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                        if !seen_non_sep_after || prev_kept_sep {
                            let _ = items.RemoveValueAtIndex(idx);
                        } else {
                            prev_kept_sep = true;
                        }
                        continue;
                    }
                    let mut raw_name = PWSTR::null();
                    let name = if item.Name(&mut raw_name).is_ok() {
                        take_pwstr(raw_name)
                    } else {
                        String::new()
                    };
                    if is_allowed_context_menu_name(&name, enable_devtools) {
                        seen_non_sep_after = true;
                        prev_kept_sep = false;
                    } else {
                        let _ = items.RemoveValueAtIndex(idx);
                    }
                }

                // Strip any remaining leading separator(s) and suppress if empty.
                loop {
                    let mut remaining = 0u32;
                    if items.Count(&mut remaining).is_err() || remaining == 0 {
                        let _ = args.SetHandled(true);
                        break;
                    }
                    let Ok(first) = items.GetValueAtIndex(0) else {
                        break;
                    };
                    let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND;
                    let _ = first.Kind(&mut kind);
                    if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                        let _ = items.RemoveValueAtIndex(0);
                    } else {
                        break;
                    }
                }
            }
            Ok(())
        }));
        let mut ctx_token = 0i64;
        unsafe {
            let _ = wv11.add_ContextMenuRequested(&ctx_handler, &mut ctx_token);
        }
    }
}

fn create_owned_popout_hwnd(
    owner_hwnd: HWND,
    state: &Rc<RefCell<AsyncWebViewState>>,
    width_phys: i32,
    height_phys: i32,
    x_phys: Option<i32>,
    y_phys: Option<i32>,
    dark_theme: bool,
) -> Result<HWND, String> {
    ensure_owned_popout_class_registered()?;
    let class_h = HSTRING::from(OWNED_POPOUT_CLASS_NAME);
    let title_h = HSTRING::from("DMRun");
    let (px, py) = match (x_phys, y_phys) {
        (Some(x), Some(y)) => clamp_physical_position_to_virtual_screen(x, y, width_phys, height_phys),
        _ => (0, 0),
    };
    // Passing `owner_hwnd` as `hwndParent` with `WS_POPUP` and NO `WS_EX_APPWINDOW` creates a
    // true Win32 Owned Window: always above the game window in Z-order, hidden from taskbar,
    // and automatically minimizes/restores alongside the game window (matching BYOND).
    // Including `WS_SYSMENU` enables `Alt+F4` -> `WM_CLOSE` cleanly while `WM_NCCALCSIZE`
    // keeps the window 100% frameless.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_h.as_ptr()),
            PCWSTR(title_h.as_ptr()),
            WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_CLIPCHILDREN,
            px,
            py,
            width_phys.max(1),
            height_phys.max(1),
            Some(owner_hwnd),
            None,
            Some(current_module_hinstance()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW(owned popout) failed: {e}"))?
    };
    let userdata = Box::new(PopoutWndUserData {
        state: Rc::downgrade(state),
        hwnd_key: hwnd.0 as isize,
    });
    unsafe {
        let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(userdata) as isize);
    }
    apply_owned_popout_dwm_chrome(hwnd, dark_theme);
    Ok(hwnd)
}

fn destroy_owned_popout_window(hwnd: HWND, controller: Option<ICoreWebView2Controller>) {
    hide_hwnd_before_close(hwnd);
    if let Some(ctrl) = controller {
        unsafe {
            let _ = ctrl.SetIsVisible(false);
            let _ = ctrl.Close();
        }
        drop(ctrl);
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn configure_owned_popout_webview(
    child_hwnd: HWND,
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
    state: &Rc<RefCell<AsyncWebViewState>>,
    enable_devtools: bool,
    dark_theme: bool,
) {
    unsafe {
        if let Ok(ctrl2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = ctrl2.SetDefaultBackgroundColor(owned_popout_bg_color(dark_theme));
        }
        if let Ok(settings) = webview.Settings() {
            let _ = settings.SetAreDevToolsEnabled(enable_devtools);
            let _ = settings.SetAreDefaultContextMenusEnabled(true);
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(false);
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            // DMRun uses the authenticated loopback WebSocket bridge for all host IPC, never
            // WebView2 `WebMessage`, so disabling WebMessage guarantees external ad frames like
            // `byond.com` can NEVER send host IPC messages.
            let _ = settings.SetIsWebMessageEnabled(false);
            if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
            }
            if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                let _ = s4.SetIsPasswordAutosaveEnabled(false);
                let _ = s4.SetIsGeneralAutofillEnabled(false);
            }
            if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
                let _ = s5.SetIsPinchZoomEnabled(false);
            }
            if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
                let _ = s6.SetIsSwipeNavigationEnabled(false);
            }
            if let Ok(s7) = settings.cast::<ICoreWebView2Settings7>() {
                let _ = s7.SetHiddenPdfToolbarItems(COREWEBVIEW2_PDF_TOOLBAR_ITEMS(0x1FFF));
            }
            if let Ok(s8) = settings.cast::<ICoreWebView2Settings8>() {
                let _ = s8.SetIsReputationCheckingRequired(false);
            }
        }
        if let Ok(ctrl4) = controller.cast::<ICoreWebView2Controller4>() {
            let _ = ctrl4.SetAllowExternalDrop(false);
        }
    }

    // Filter context menu down to edit-only allowlist (never expose Edge browser menu).
    register_filtered_context_menu_handler(webview, enable_devtools);

    // Block browser hardware keys while delivering DOM keys; allow DevTools shortcut when enabled.
    let wv_accel = webview.clone();
    let accel_handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        unsafe {
            if let Ok(args2) = args.cast::<ICoreWebView2AcceleratorKeyPressedEventArgs2>() {
                let _ = args2.SetIsBrowserAcceleratorKeyEnabled(false);
            }
            let mut vk = 0u32;
            let _ = args.VirtualKey(&mut vk);
            if is_browser_hardware_vk(vk) {
                let _ = args.SetHandled(true);
                return Ok(());
            }
            if enable_devtools && vk == 0x49 {
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
                let _ = args.KeyEventKind(&mut kind);
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                    let ctrl = GetKeyState(i32::from(VK_CONTROL.0)) < 0;
                    let shift = GetKeyState(i32::from(VK_SHIFT.0)) < 0;
                    let alt = GetKeyState(i32::from(VK_MENU.0)) < 0;
                    if ctrl && shift && !alt {
                        let _ = wv_accel.OpenDevToolsWindow();
                        let _ = args.SetHandled(true);
                    }
                }
            }
        }
        Ok(())
    }));
    let mut accel_token = 0i64;
    unsafe {
        let _ = controller.add_AcceleratorKeyPressed(&accel_handler, &mut accel_token);
    }

    // Enforce same top-level navigation restriction on owned popouts.
    let state_nav = Rc::clone(state);
    let nav_handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut raw_uri = PWSTR::null();
        let uri = if unsafe { args.Uri(&mut raw_uri) }.is_ok() {
            take_pwstr(raw_uri)
        } else {
            String::new()
        };
        let allowed_origin = state_nav.borrow().allowed_origin.clone();
        if !is_allowed_navigation_uri(&uri, allowed_origin.as_deref()) {
            tracing::warn!("Blocked external navigation inside owned WebView2 popout: {uri}");
            let _ = unsafe { args.SetCancel(true) };
        }
        Ok(())
    }));
    let mut nav_token = 0i64;
    unsafe {
        let _ = webview.add_NavigationStarting(&nav_handler, &mut nav_token);
    }

    // Block nested popups initiated from inside child game windows.
    let block_nested = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        if let Some(a) = args {
            let _ = unsafe { a.SetHandled(true) };
        }
        Ok(())
    }));
    let mut nested_token = 0i64;
    unsafe {
        let _ = webview.add_NewWindowRequested(&block_nested, &mut nested_token);
    }

    // Tear down owned HWND when the host JS explicitly calls `popup.close()`.
    let state_close = Rc::clone(state);
    let hwnd_key = child_hwnd.0 as isize;
    let close_handler = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
        let removed = {
            let mut st = state_close.borrow_mut();
            st.hwnd_to_slot
                .remove(&hwnd_key)
                .and_then(|slot| st.managed_popouts.remove(&slot))
        };
        if let Some(mut p) = removed {
            p.destroying = true;
            destroy_owned_popout_window(p.hwnd, Some(p.controller));
        }
        Ok(())
    }));
    let mut close_token = 0i64;
    unsafe {
        let _ = webview.add_WindowCloseRequested(&close_handler, &mut close_token);
    }
}

/// Maintain 1 hot pre-warmed owned `HWND + ICoreWebView2Controller` in the background so
/// `NewWindowRequested` can bind `args.SetNewWindow()` synchronously with zero deferral stall.
fn ensure_prewarmed_popout(state: &Rc<RefCell<AsyncWebViewState>>) {
    let (
        env,
        owner_hwnd,
        scale,
        enable_devtools,
        dark_theme,
        expected_gen,
        expected_prewarm_gen,
    ) = {
        let mut st = state.borrow_mut();
        if !should_prewarm_owned_popout(
            st.ready,
            st.is_game_overlay,
            st.standalone_game_windows,
            st.prewarmed_popouts.len() + st.prewarm_in_flight,
        ) {
            return;
        }
        let Some(env) = st.env.clone() else {
            return;
        };
        st.prewarm_in_flight += 1;
        (
            env,
            st.owner_hwnd,
            st.scale_factor,
            st.enable_devtools,
            st.dark_theme,
            st.init_generation,
            st.prewarm_generation,
        )
    };
    let owner_scale = hwnd_dpi_scale(owner_hwnd, scale);
    let pw = (640.0 * owner_scale).round().max(240.0) as i32;
    let ph = (520.0 * owner_scale).round().max(160.0) as i32;
    let child_hwnd = match create_owned_popout_hwnd(
        owner_hwnd,
        state,
        pw,
        ph,
        None,
        None,
        dark_theme,
    ) {
        Ok(h) => h,
        Err(err) => {
            tracing::warn!("Failed to pre-warm owned popout HWND: {err}");
            state.borrow_mut().prewarm_in_flight =
                state.borrow().prewarm_in_flight.saturating_sub(1);
            return;
        }
    };
    let state_cb = Rc::clone(state);
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |hr, ctrl_opt| {
            let (still_valid, dark_now) = {
                let mut st = state_cb.borrow_mut();
                st.prewarm_in_flight = st.prewarm_in_flight.saturating_sub(1);
                let valid = should_accept_prewarm_completion(
                    st.init_generation == expected_gen,
                    st.prewarm_generation == expected_prewarm_gen,
                    st.ready,
                    st.is_game_overlay,
                    st.standalone_game_windows,
                );
                (valid, st.dark_theme)
            };
            if !still_valid || hr.is_err() {
                destroy_owned_popout_window(child_hwnd, ctrl_opt);
                return Ok(());
            }
            let Some(controller) = ctrl_opt else {
                destroy_owned_popout_window(child_hwnd, None);
                return Ok(());
            };
            let webview = match unsafe { controller.CoreWebView2() } {
                Ok(wv) => wv,
                Err(_) => {
                    destroy_owned_popout_window(child_hwnd, Some(controller));
                    return Ok(());
                }
            };
            if dark_now != dark_theme {
                apply_owned_popout_dwm_chrome(child_hwnd, dark_now);
            }
            configure_owned_popout_webview(
                child_hwnd,
                &controller,
                &webview,
                &state_cb,
                enable_devtools,
                dark_now,
            );
            let mut initial_bounds = (0, 0);
            unsafe {
                let _ = controller.SetIsVisible(false);
                if let Some((cw, ch)) = client_rect_physical_size(child_hwnd) {
                    let target = (cw.max(1), ch.max(1));
                    let _ = controller.SetBounds(RECT {
                        left: 0,
                        top: 0,
                        right: target.0,
                        bottom: target.1,
                    });
                    initial_bounds = target;
                }
            }
            state_cb.borrow_mut().prewarmed_popouts.push_back(PrewarmedPopout {
                hwnd: child_hwnd,
                controller,
                webview,
                last_bounds: initial_bounds,
            });
            tracing::debug!("Pre-warmed owned WebView2 popout controller ready");
            Ok(())
        },
    ));
    if let Err(err) = unsafe { env.CreateCoreWebView2Controller(child_hwnd, &handler) } {
        tracing::warn!("CreateCoreWebView2Controller(prewarm) failed: {err}");
        state.borrow_mut().prewarm_in_flight = state.borrow().prewarm_in_flight.saturating_sub(1);
        destroy_owned_popout_window(child_hwnd, None);
    }
}

fn attach_managed_popout_window(
    state: &Rc<RefCell<AsyncWebViewState>>,
    spec: &ManagedPopoutSpec,
    child_hwnd: HWND,
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    initial_bounds: (i32, i32),
    args: &ICoreWebView2NewWindowRequestedEventArgs,
) {
    let (owner_hwnd, fallback_scale, dark_theme) = {
        let st = state.borrow();
        (st.owner_hwnd, st.scale_factor, st.dark_theme)
    };
    let owner_dpi = unsafe { GetDpiForWindow(owner_hwnd) };
    let owner_scale = hwnd_dpi_scale(owner_hwnd, fallback_scale);
    let mut pw = ((spec.width as f64) * owner_scale).round().max(1.0) as i32;
    let mut ph = ((spec.height as f64) * owner_scale).round().max(1.0) as i32;
    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    let has_move = spec.x.is_some() && spec.y.is_some();
    let (px, py) = match (spec.x, spec.y) {
        (Some(lx), Some(ly)) => clamp_physical_position_to_virtual_screen(
            ((lx as f64) * owner_scale).round() as i32,
            ((ly as f64) * owner_scale).round() as i32,
            pw,
            ph,
        ),
        _ => {
            flags |= SWP_NOMOVE;
            (0, 0)
        }
    };
    if !spec.hidden {
        flags |= SWP_SHOWWINDOW;
    }

    // Replace any stale slot sharing the same `slot_id`.
    let replaced = {
        let mut st = state.borrow_mut();
        let old = st.managed_popouts.remove(&spec.slot_id);
        if let Some(ref o) = old {
            st.hwnd_to_slot.remove(&(o.hwnd.0 as isize));
        }
        st.hwnd_to_slot
            .insert(child_hwnd.0 as isize, spec.slot_id.clone());
        st.managed_popouts.insert(
            spec.slot_id.clone(),
            ManagedPopoutWindow {
                slot_id: spec.slot_id.clone(),
                hwnd: child_hwnd,
                controller: controller.clone(),
                webview: webview.clone(),
                last_bounds: initial_bounds,
                destroying: false,
            },
        );
        old
    };
    if let Some(mut old) = replaced {
        old.destroying = true;
        destroy_owned_popout_window(old.hwnd, Some(old.controller));
    }

    apply_owned_popout_dwm_chrome(child_hwnd, dark_theme);
    unsafe {
        if let Ok(ctrl2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = ctrl2.SetDefaultBackgroundColor(owned_popout_bg_color(dark_theme));
        }
        let _ = SetWindowPos(child_hwnd, None, px, py, pw, ph, flags);
        if has_move {
            let post_dpi = GetDpiForWindow(child_hwnd);
            if post_dpi >= 48
                && (post_dpi != owner_dpi
                    || ((post_dpi as f64) / 96.0 - owner_scale).abs() > 1e-4)
            {
                let dest_scale = (post_dpi as f64) / 96.0;
                let adj_w = ((spec.width as f64) * dest_scale).round().max(1.0) as i32;
                let adj_h = ((spec.height as f64) * dest_scale).round().max(1.0) as i32;
                if adj_w != pw || adj_h != ph {
                    pw = adj_w;
                    ph = adj_h;
                    let _ = SetWindowPos(
                        child_hwnd,
                        None,
                        0,
                        0,
                        pw,
                        ph,
                        SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
        }
        let (rw, rh) = client_rect_physical_size(child_hwnd).unwrap_or((pw, ph));
        apply_popout_bounds_if_changed(state, &spec.slot_id, &controller, rw, rh);
        let _ = controller.SetIsVisible(!spec.hidden);
        if !spec.hidden {
            let _ = ShowWindow(child_hwnd, SW_SHOWNOACTIVATE);
        }
        let _ = args.SetNewWindow(&webview);
        let _ = args.SetHandled(true);
    }
}

fn handle_managed_new_window_request(
    state: &Rc<RefCell<AsyncWebViewState>>,
    args: &ICoreWebView2NewWindowRequestedEventArgs,
    spec: ManagedPopoutSpec,
) {
    // Fast path: bind an already-created pre-warmed owned controller synchronously (zero stall!).
    let prewarmed = state.borrow_mut().prewarmed_popouts.pop_front();
    if let Some(hot) = prewarmed {
        tracing::info!(
            "Bound pre-warmed owned WebView2 window for slot={} (hidden={}, prewarm={})",
            spec.slot_id,
            spec.hidden,
            spec.prewarm
        );
        attach_managed_popout_window(
            state,
            &spec,
            hot.hwnd,
            hot.controller,
            hot.webview,
            hot.last_bounds,
            args,
        );
        // Replenish a background pre-warm controller for live acquire slots (even when initially
        // `hidden=1` prior to `popout_window_show`), while skipping explicit JS `prewarm=1` slots
        // so they never trigger a redundant 2nd Rust pre-warm controller.
        if should_replenish_prewarm_after_bind(spec.prewarm) {
            ensure_prewarmed_popout(state);
        }
        return;
    }

    // Fallback path: create a fresh owned controller via WebView2 Deferral.
    let (env, owner_hwnd, scale, enable_devtools, dark_theme, expected_gen) = {
        let st = state.borrow();
        let Some(env) = st.env.clone() else {
            let _ = unsafe { args.SetHandled(true) };
            return;
        };
        (
            env,
            st.owner_hwnd,
            st.scale_factor,
            st.enable_devtools,
            st.dark_theme,
            st.init_generation,
        )
    };
    let deferral = match unsafe { args.GetDeferral() } {
        Ok(d) => d,
        Err(err) => {
            tracing::warn!("GetDeferral() for owned popout failed: {err}");
            let _ = unsafe { args.SetHandled(true) };
            return;
        }
    };
    let owner_scale = hwnd_dpi_scale(owner_hwnd, scale);
    let pw = ((spec.width as f64) * owner_scale).round().max(240.0) as i32;
    let ph = ((spec.height as f64) * owner_scale).round().max(160.0) as i32;
    let child_hwnd = match create_owned_popout_hwnd(
        owner_hwnd,
        state,
        pw,
        ph,
        None,
        None,
        dark_theme,
    ) {
        Ok(h) => h,
        Err(err) => {
            tracing::warn!("create_owned_popout_hwnd fallback failed: {err}");
            unsafe {
                let _ = args.SetHandled(true);
                let _ = deferral.Complete();
            }
            return;
        }
    };
    let args_cloned = args.clone();
    let deferral_cb = deferral.clone();
    let state_cb = Rc::clone(state);
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |hr, ctrl_opt| {
            let (alive, dark_now) = {
                let st = state_cb.borrow();
                (st.init_generation == expected_gen, st.dark_theme)
            };
            if !alive || hr.is_err() {
                destroy_owned_popout_window(child_hwnd, ctrl_opt);
                unsafe {
                    let _ = args_cloned.SetHandled(true);
                    let _ = deferral_cb.Complete();
                }
                return Ok(());
            }
            let Some(controller) = ctrl_opt else {
                destroy_owned_popout_window(child_hwnd, None);
                unsafe {
                    let _ = args_cloned.SetHandled(true);
                    let _ = deferral_cb.Complete();
                }
                return Ok(());
            };
            let webview = match unsafe { controller.CoreWebView2() } {
                Ok(wv) => wv,
                Err(_) => {
                    destroy_owned_popout_window(child_hwnd, Some(controller));
                    unsafe {
                        let _ = args_cloned.SetHandled(true);
                        let _ = deferral_cb.Complete();
                    }
                    return Ok(());
                }
            };
            configure_owned_popout_webview(
                child_hwnd,
                &controller,
                &webview,
                &state_cb,
                enable_devtools,
                dark_now,
            );
            let replenish = should_replenish_prewarm_after_bind(spec.prewarm);
            attach_managed_popout_window(
                &state_cb,
                &spec,
                child_hwnd,
                controller,
                webview,
                (0, 0),
                &args_cloned,
            );
            unsafe {
                let _ = deferral_cb.Complete();
            }
            if replenish {
                ensure_prewarmed_popout(&state_cb);
            }
            Ok(())
        },
    ));
    if let Err(err) = unsafe { env.CreateCoreWebView2Controller(child_hwnd, &handler) } {
        tracing::warn!("CreateCoreWebView2Controller(fallback) failed: {err}");
        destroy_owned_popout_window(child_hwnd, None);
        unsafe {
            let _ = args.SetHandled(true);
            let _ = deferral.Complete();
        }
    }
}

/// Pure browser hardware virtual keys (`VK_BROWSER_BACK` 0xA6 ..= `VK_BROWSER_HOME` 0xAC).
#[inline]
fn is_browser_hardware_vk(vk: u32) -> bool {
    (0xA6..=0xAC).contains(&vk)
}

/// Allowlisted WebView2 default context-menu item names for text editing (+ optional DevTools).
#[inline]
fn is_allowed_context_menu_name(name: &str, enable_devtools: bool) -> bool {
    matches!(
        name,
        "undo"
            | "redo"
            | "cut"
            | "copy"
            | "paste"
            | "pasteAndMatchStyle"
            | "delete"
            | "selectAll"
    ) || (enable_devtools && name == "inspectElement")
}

/// Extract canonical `http://127.0.0.1:<port>` origin from an initial loopback bridge URL.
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

/// Allow only the initial `http://127.0.0.1:<port>/...` origin, `about:blank`, `about:srcdoc`,
/// and `data:` URIs for top-level navigation.
fn is_allowed_navigation_uri(uri: &str, allowed_origin: Option<&str>) -> bool {
    let trimmed = uri.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower == "about:blank"
        || lower.starts_with("about:blank?")
        || lower.starts_with("about:blank#")
        || lower == "about:srcdoc"
        || lower.starts_with("about:srcdoc?")
        || lower.starts_with("about:srcdoc#")
        || lower.starts_with("data:")
    {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_hardware_vk_range_excludes_function_and_ctrl_keys() {
        for vk in 0xA6..=0xAC {
            assert!(is_browser_hardware_vk(vk));
        }
        assert!(!is_browser_hardware_vk(0xA5));
        assert!(!is_browser_hardware_vk(0xAD));
        // F1..F12 (0x70..=0x7B) and A..Z (0x41..=0x5A) must NEVER be swallowed as hardware keys.
        for vk in 0x70..=0x7B {
            assert!(!is_browser_hardware_vk(vk));
        }
        for vk in 0x41..=0x5A {
            assert!(!is_browser_hardware_vk(vk));
        }
    }

    #[test]
    fn context_menu_allowlist_and_loopback_navigation_guard() {
        assert!(is_allowed_context_menu_name("copy", false));
        assert!(is_allowed_context_menu_name("pasteAndMatchStyle", false));
        assert!(!is_allowed_context_menu_name("reload", false));
        assert!(!is_allowed_context_menu_name("print", false));
        assert!(!is_allowed_context_menu_name("inspectElement", false));
        assert!(is_allowed_context_menu_name("inspectElement", true));

        let origin =
            extract_loopback_origin("http://127.0.0.1:45123/native-shell.html?token=abc").unwrap();
        assert_eq!(origin, "http://127.0.0.1:45123");
        assert!(is_allowed_navigation_uri(
            "http://127.0.0.1:45123/studio-proxy/?embed=1",
            Some(&origin)
        ));
        assert!(is_allowed_navigation_uri("about:blank", Some(&origin)));
        assert!(is_allowed_navigation_uri("about:srcdoc", Some(&origin)));
        assert!(is_allowed_navigation_uri(
            "data:text/html,<h1>ok</h1>",
            Some(&origin)
        ));
        assert!(!is_allowed_navigation_uri(
            "http://127.0.0.1:9999/other",
            Some(&origin)
        ));
        assert!(!is_allowed_navigation_uri(
            "https://example.com/",
            Some(&origin)
        ));
        assert!(!is_allowed_navigation_uri(
            "file:///C:/Windows/win.ini",
            Some(&origin)
        ));
    }
}
