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
use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs;
use std::rc::Rc;
use std::sync::OnceLock;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, ContextMenuRequestedEventHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, CursorChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionScaleTransform,
    IDCompositionTarget, IDCompositionTransform, IDCompositionVisual, IDCompositionVisual2,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_MENU, VK_SHIFT,
};
#[cfg(target_pointer_width = "64")]
use windows::Win32::UI::WindowsAndMessaging::SetClassLongPtrW;
#[cfg(target_pointer_width = "32")]
use windows::Win32::UI::WindowsAndMessaging::SetClassLongW;
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HBRBACKGROUND, GWL_STYLE, GetClientRect, GetForegroundWindow, GetWindowLongW, HWND_TOP,
    IsZoomed, SW_HIDE, SW_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowLongW, SetWindowPos, ShowWindow, WS_MAXIMIZE,
};
use windows_core::{BOOL, HSTRING, IUnknown, Interface, PCWSTR, PWSTR};

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> *mut c_void;
}

/// Process-lifetime Win32 solid brush matching our dark canvas (`#0d1017` -> `COLORREF 0x0017100D`)
/// so `WM_ERASEBKGND` NEVER paints Win32's default white brush during startup, resize, or teardown.
fn dark_window_background_brush() -> isize {
    static DARK_BRUSH: OnceLock<isize> = OnceLock::new();
    *DARK_BRUSH.get_or_init(|| {
        // Win32 COLORREF is 0x00BBGGRR -> `#0d1017`.
        const DARK_BG_COLORREF: u32 = 0x0017_100D;
        unsafe { CreateSolidBrush(DARK_BG_COLORREF) as isize }
    })
}

fn install_dark_class_background(hwnd: HWND) {
    let brush = dark_window_background_brush();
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

/// Configure Windows 11 dark class background brush (`#0d1017`), DWM rounded corners, dark
/// immersive frame, dark 1px border (`#2c313f`), and subtle drop shadow on a frameless
/// (`with_decorations(false)`) `winit` HWND.
pub fn apply_frameless_dwm_chrome(window: &winit::window::Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    install_dark_class_background(hwnd);
    unsafe {
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark).cast(),
            std::mem::size_of::<BOOL>() as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            std::mem::size_of_val(&corner) as u32,
        );
        // Win32 COLORREF is 0x00BBGGRR -> matches warm slate `#2c313f` (--line).
        let border_color: u32 = 0x003F_312C;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::from_ref(&border_color).cast(),
            std::mem::size_of::<u32>() as u32,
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
    default_user_data_dir, NativeWebViewConfig, NativeWebViewEvent, WebViewModifierKeys,
    WebViewMouseButton, WebViewMouseEventKind,
};

const XBUTTON1_DATA: u32 = 1;
const XBUTTON2_DATA: u32 = 2;

enum PendingContent {
    Url(String),
    Html(String),
}

struct AsyncWebViewState {
    env: Option<ICoreWebView2Environment>,
    comp_controller: Option<ICoreWebView2CompositionController>,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    allowed_origin: Option<String>,
    pending_content: Option<PendingContent>,
    pending_scripts: VecDeque<String>,
    visible: bool,
    width: u32,
    height: u32,
    scale_factor: f64,
    enable_devtools: bool,
    ready: bool,
    last_system_cursor_id: Option<u32>,
    events: VecDeque<NativeWebViewEvent>,
}

/// Hardware-composited Windows 11 DirectComposition + WebView2 CompositionController host.
pub struct WindowsDCompHost {
    hwnd: HWND,
    dcomp_device: IDCompositionDesktopDevice,
    _dcomp_target: IDCompositionTarget,
    _root_visual: IDCompositionVisual,
    map_visual: IDCompositionVisual,
    map_scale_transform: Option<IDCompositionScaleTransform>,
    last_map_scale: Cell<(u32, u32)>,
    _ui_visual: IDCompositionVisual,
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

        // Ensure class background brush is dark even if attach_to_hwnd is called directly.
        install_dark_class_background(hwnd);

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
        let user_data_h = HSTRING::from(user_data_dir.as_os_str());

        // Disable Chromium occlusion/background throttling so DirectComposition visuals stay
        // live even on non-active private desktops or partially covered windows, and disable
        // Edge browser chrome features (Mini-Menu on selection, PDF chrome, SmartScreen,
        // overscroll back/forward history gestures).
        let mut browser_args = String::from(
            "--disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --overscroll-history-navigation=0",
        );
        if let Ok(extra) = std::env::var("DMRUN_WEBVIEW_EXTRA_ARGS") {
            let trimmed = extra.trim();
            if !trimmed.is_empty() {
                browser_args.push(' ');
                browser_args.push_str(trimmed);
            }
        }
        let env_opts = CoreWebView2EnvironmentOptions::default();
        unsafe {
            env_opts.set_additional_browser_arguments(browser_args);
        }
        let env_opts_iface: ICoreWebView2EnvironmentOptions = env_opts.into();

        let (init_w, init_h) = client_rect_physical_size(hwnd)
            .map(|(w, h)| (w as u32, h as u32))
            .unwrap_or((config.width.max(1), config.height.max(1)));
        let allowed_origin = config
            .initial_url
            .as_deref()
            .and_then(extract_loopback_origin);
        let state = Rc::new(RefCell::new(AsyncWebViewState {
            env: None,
            comp_controller: None,
            controller: None,
            webview: None,
            allowed_origin,
            pending_content: config.initial_url.map(PendingContent::Url),
            pending_scripts: VecDeque::new(),
            visible: config.initial_visible,
            width: init_w.max(1),
            height: init_h.max(1),
            scale_factor: config.scale_factor.max(0.5),
            enable_devtools: config.enable_devtools,
            ready: false,
            last_system_cursor_id: None,
            events: VecDeque::new(),
        }));

        // 2. Non-blocking WebView2 Environment -> CompositionController creation on STA message loop.
        let state_env = Rc::clone(&state);
        let ui_visual_env = ui_visual.clone();
        let dcomp_env = dcomp_device.clone();
        let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |hr, env_opt| {
                if let Err(err) = hr {
                    state_env.borrow_mut().events.push_back(NativeWebViewEvent::Error(
                        format!("CreateCoreWebView2EnvironmentWithOptions failed: {err}"),
                    ));
                    return Ok(());
                }
                let Some(env) = env_opt else {
                    state_env.borrow_mut().events.push_back(NativeWebViewEvent::Error(
                        "CreateCoreWebView2EnvironmentWithOptions returned null environment".into(),
                    ));
                    return Ok(());
                };
                state_env.borrow_mut().env = Some(env.clone());

                let env3: ICoreWebView2Environment3 = match env.cast() {
                    Ok(e3) => e3,
                    Err(err) => {
                        state_env.borrow_mut().events.push_back(NativeWebViewEvent::Error(
                            format!("QueryInterface(ICoreWebView2Environment3) failed: {err}"),
                        ));
                        return Ok(());
                    }
                };

                let state_comp = Rc::clone(&state_env);
                let ui_visual_comp = ui_visual_env.clone();
                let dcomp_comp = dcomp_env.clone();
                let comp_handler =
                    CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
                        move |hr2, comp_opt| {
                            if let Err(err) = hr2 {
                                state_comp.borrow_mut().events.push_back(NativeWebViewEvent::Error(
                                    format!("CreateCoreWebView2CompositionController failed: {err}"),
                                ));
                                return Ok(());
                            }
                            let Some(comp) = comp_opt else {
                                state_comp.borrow_mut().events.push_back(NativeWebViewEvent::Error(
                                    "CreateCoreWebView2CompositionController returned null".into(),
                                ));
                                return Ok(());
                            };
                            if let Err(err) = finish_composition_setup(
                                hwnd,
                                &state_comp,
                                &ui_visual_comp,
                                &dcomp_comp,
                                comp,
                            ) {
                                state_comp
                                    .borrow_mut()
                                    .events
                                    .push_back(NativeWebViewEvent::Error(err));
                            }
                            Ok(())
                        },
                    ));

                unsafe {
                    if let Err(err) = env3.CreateCoreWebView2CompositionController(hwnd, &comp_handler) {
                        state_env.borrow_mut().events.push_back(NativeWebViewEvent::Error(
                            format!("CreateCoreWebView2CompositionController call failed: {err}"),
                        ));
                    }
                }
                Ok(())
            },
        ));

        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(user_data_h.as_ptr()),
                &env_opts_iface,
                &env_handler,
            )
            .map_err(|e| format!("CreateCoreWebView2EnvironmentWithOptions call failed: {e}"))?;
        }

        let map_scale_transform = unsafe { dcomp_device.CreateScaleTransform().ok() };
        Ok(Self {
            hwnd,
            dcomp_device,
            _dcomp_target: dcomp_target,
            _root_visual: root_visual,
            map_visual,
            map_scale_transform,
            last_map_scale: Cell::new((1.0f32.to_bits(), 1.0f32.to_bits())),
            _ui_visual: ui_visual,
            state,
        })
    }

    /// Raw `IDCompositionVisual*` pointer for `wgpu::SurfaceTargetUnsafe::CompositionVisual`.
    pub fn map_composition_visual_ptr(&self) -> *mut c_void {
        self.map_visual.as_raw()
    }

    /// Apply a hardware DirectComposition scale transform to the bottom `wgpu` swapchain visual.
    ///
    /// Used during live drag-resize so DWM stretches the existing swapchain smoothly to the live
    /// client rect at full FPS with ZERO `IDXGISwapChain3::ResizeBuffers()` / `wait_for_idle`
    /// stalls, then resets cleanly back to `(1.0, 1.0)` once resize settles.
    pub fn set_map_scale(&self, sx: f32, sy: f32) {
        let sx = if sx.is_finite() && sx > 0.01 { sx } else { 1.0 };
        let sy = if sy.is_finite() && sy > 0.01 { sy } else { 1.0 };
        let is_identity = (sx - 1.0).abs() < 1e-4 && (sy - 1.0).abs() < 1e-4;
        let key = if is_identity {
            (1.0f32.to_bits(), 1.0f32.to_bits())
        } else {
            (sx.to_bits(), sy.to_bits())
        };
        if self.last_map_scale.get() == key {
            return;
        }
        if is_identity {
            unsafe {
                let _ = self
                    .map_visual
                    .SetTransform(None::<&IDCompositionTransform>);
            }
            self.last_map_scale.set(key);
            self.commit();
            return;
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
            self.commit();
        }
    }

    /// Commit pending DirectComposition visual tree changes (call immediately after `surface.configure`).
    pub fn commit(&self) {
        unsafe {
            let _ = self.dcomp_device.Commit();
        }
    }

    pub fn navigate(&mut self, url: &str) -> Result<(), String> {
        let mut st = self.state.borrow_mut();
        if st.allowed_origin.is_none() {
            st.allowed_origin = extract_loopback_origin(url);
        }
        if let Some(wv) = st.webview.clone() {
            let url_h = HSTRING::from(url);
            unsafe {
                wv.Navigate(PCWSTR(url_h.as_ptr()))
                    .map_err(|e| format!("ICoreWebView2::Navigate failed: {e}"))?;
            }
            st.pending_content = None;
        } else {
            st.pending_content = Some(PendingContent::Url(url.to_string()));
        }
        Ok(())
    }

    pub fn navigate_html(&mut self, html: &str) -> Result<(), String> {
        let mut st = self.state.borrow_mut();
        if let Some(wv) = st.webview.clone() {
            let html_h = HSTRING::from(html);
            unsafe {
                wv.NavigateToString(PCWSTR(html_h.as_ptr()))
                    .map_err(|e| format!("ICoreWebView2::NavigateToString failed: {e}"))?;
            }
            st.pending_content = None;
        } else {
            st.pending_content = Some(PendingContent::Html(html.to_string()));
        }
        Ok(())
    }

    pub fn eval_js(&mut self, script: &str) -> Result<(), String> {
        let mut st = self.state.borrow_mut();
        if let Some(wv) = st.webview.clone() {
            let js_h = HSTRING::from(script);
            unsafe {
                wv.ExecuteScript(
                    PCWSTR(js_h.as_ptr()),
                    None::<&ICoreWebView2ExecuteScriptCompletedHandler>,
                )
                .map_err(|e| format!("ICoreWebView2::ExecuteScript failed: {e}"))?;
            }
        } else {
            if st.pending_scripts.len() < 64 {
                st.pending_scripts.push_back(script.to_string());
            }
        }
        Ok(())
    }

    pub fn set_visible(&mut self, visible: bool) -> Result<(), String> {
        let (controller, w, h, scale) = {
            let mut st = self.state.borrow_mut();
            st.visible = visible;
            (st.controller.clone(), st.width, st.height, st.scale_factor)
        };
        if let Some(ctrl) = controller {
            if visible {
                if let Ok((applied_w, applied_h)) =
                    apply_bounds_and_scale(self.hwnd, &ctrl, w, h, scale)
                {
                    let mut st = self.state.borrow_mut();
                    st.width = applied_w;
                    st.height = applied_h;
                }
            }
            unsafe {
                ctrl.SetIsVisible(visible)
                    .map_err(|e| format!("ICoreWebView2Controller::SetIsVisible failed: {e}"))?;
                if visible {
                    let _ = ctrl.NotifyParentWindowPositionChanged();
                    let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                } else {
                    // Restore keyboard focus back to the main winit HWND for egui Launcher inputs.
                    let _ = SetFocus(Some(self.hwnd));
                }
            }
            self.commit();
        }
        Ok(())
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
        let controller = {
            let mut st = self.state.borrow_mut();
            st.width = w;
            st.height = h;
            st.scale_factor = scale;
            st.controller.clone()
        };
        if let Some(ctrl) = controller {
            let (applied_w, applied_h) = apply_bounds_and_scale(self.hwnd, &ctrl, w, h, scale)?;
            {
                let mut st = self.state.borrow_mut();
                st.width = applied_w;
                st.height = applied_h;
            }
            unsafe {
                let _ = ctrl.NotifyParentWindowPositionChanged();
            }
            self.commit();
        }
        Ok(())
    }

    /// Notify WebView2 that the parent top-level HWND moved (keeps IME/select popups aligned).
    pub fn notify_window_moved(&self) {
        if let Some(ctrl) = self.state.borrow().controller.clone() {
            unsafe {
                let _ = ctrl.NotifyParentWindowPositionChanged();
            }
        }
    }

    pub fn forward_mouse_input(
        &mut self,
        kind: WebViewMouseEventKind,
        phys_x: f32,
        phys_y: f32,
        mods: WebViewModifierKeys,
    ) -> Result<(), String> {
        let (comp_opt, visible) = {
            let st = self.state.borrow();
            (st.comp_controller.clone(), st.visible)
        };
        if !visible {
            return Ok(());
        }
        let Some(comp) = comp_opt else {
            return Ok(());
        };
        let point = POINT {
            x: phys_x.round() as i32,
            y: phys_y.round() as i32,
        };
        let vkeys = modifiers_to_virtual_keys(mods);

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
        let (controller, visible) = {
            let st = self.state.borrow();
            (st.controller.clone(), st.visible)
        };
        if focused && visible {
            if let Some(ctrl) = controller {
                unsafe {
                    let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
        }
        Ok(())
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
}

impl Drop for WindowsDCompHost {
    fn drop(&mut self) {
        // Hide the parent HWND BEFORE closing the WebView2 controller so tearing down the
        // DirectComposition visual never flashes the raw Win32 background before DestroyWindow.
        hide_hwnd_before_close(self.hwnd);
        let controller = self.state.borrow_mut().controller.take();
        if let Some(ctrl) = controller {
            unsafe {
                let _ = ctrl.Close();
            }
        }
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
) -> Result<(u32, u32), String> {
    // Always prefer the real Win32 GetClientRect physical pixel dimensions when non-empty so
    // WebView2's composition visual covers 100% of the client area with zero right/bottom margin.
    let (w, h) = client_rect_physical_size(hwnd)
        .map(|(cw, ch)| (cw.max(1) as u32, ch.max(1) as u32))
        .unwrap_or((fallback_w.max(1), fallback_h.max(1)));
    unsafe {
        if let Ok(ctrl3) = controller.cast::<ICoreWebView2Controller3>() {
            let _ = ctrl3.SetShouldDetectMonitorScaleChanges(false);
            let _ = ctrl3.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS);
            let _ = ctrl3.SetRasterizationScale(scale_factor);
        }
        controller
            .SetBounds(RECT {
                left: 0,
                top: 0,
                right: w as i32,
                bottom: h as i32,
            })
            .map_err(|e| format!("ICoreWebView2Controller::SetBounds failed: {e}"))?;
    }
    Ok((w, h))
}

fn finish_composition_setup(
    hwnd: HWND,
    state: &Rc<RefCell<AsyncWebViewState>>,
    ui_visual: &IDCompositionVisual,
    dcomp_device: &IDCompositionDesktopDevice,
    comp: ICoreWebView2CompositionController,
) -> Result<(), String> {
    let controller: ICoreWebView2Controller = comp
        .cast()
        .map_err(|e| format!("QueryInterface(ICoreWebView2Controller) failed: {e}"))?;
    let target_unk: IUnknown = ui_visual
        .cast()
        .map_err(|e| format!("Cast ui_visual to IUnknown failed: {e}"))?;

    let (w, h, scale, visible, enable_devtools, pending_content, pending_scripts) = {
        let mut st = state.borrow_mut();
        (
            st.width,
            st.height,
            st.scale_factor,
            st.visible,
            st.enable_devtools,
            st.pending_content.take(),
            st.pending_scripts.drain(..).collect::<Vec<_>>(),
        )
    };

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
    }

    let (applied_w, applied_h) = apply_bounds_and_scale(hwnd, &controller, w, h, scale)?;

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

    // 3. Block popup / new-window requests (`window.open`, `target="_blank"`).
    let new_win_handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        if let Some(a) = args {
            let _ = unsafe { a.SetHandled(true) };
        }
        Ok(())
    }));
    let mut new_win_token = 0i64;
    unsafe {
        let _ = webview.add_NewWindowRequested(&new_win_handler, &mut new_win_token);
    }

    // 4. Restrict top-level navigation to our initial loopback origin, `about:blank`,
    //    `about:srcdoc`, and `data:` URIs.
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
            tracing::warn!("Blocked non-loopback WebView2 navigation: {uri}");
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
            .add_FrameNavigationStarting(&nav_start_handler, &mut frame_token)
            .map_err(|e| format!("Register FrameNavigationStarting: {e}"))?;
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
    let dcomp_nav = dcomp_device.clone();
    let ctrl_nav = controller.clone();
    let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
        let ok = args
            .and_then(|a| {
                let mut success = windows_core::BOOL(0);
                unsafe { a.IsSuccess(&mut success) }.ok().map(|_| success.as_bool())
            })
            .unwrap_or(true);
        let (cur_w, cur_h, cur_scale) = {
            let st = state_nav.borrow();
            (st.width, st.height, st.scale_factor)
        };
        let synced = apply_bounds_and_scale(hwnd, &ctrl_nav, cur_w, cur_h, cur_scale).ok();
        unsafe {
            let _ = ctrl_nav.NotifyParentWindowPositionChanged();
            let _ = dcomp_nav.Commit();
        }
        let mut st = state_nav.borrow_mut();
        if let Some((nw, nh)) = synced {
            st.width = nw;
            st.height = nh;
        }
        st.events
            .push_back(NativeWebViewEvent::NavigationCompleted { ok });
        Ok(())
    }));
    let mut nav_token = 0i64;
    unsafe {
        let _ = webview.add_NavigationCompleted(&nav_handler, &mut nav_token);
    }

    unsafe {
        controller
            .SetIsVisible(visible)
            .map_err(|e| format!("SetIsVisible(init) failed: {e}"))?;
        let _ = controller.NotifyParentWindowPositionChanged();
        if visible {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    if let Some(content) = pending_content {
        unsafe {
            match content {
                PendingContent::Url(url) => {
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

    let mut st = state.borrow_mut();
    st.width = applied_w;
    st.height = applied_h;
    st.comp_controller = Some(comp);
    st.controller = Some(controller);
    st.webview = Some(webview);
    st.ready = true;
    st.events.push_back(NativeWebViewEvent::Ready);
    Ok(())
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
