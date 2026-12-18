//! Zero-copy Linux Wayland `wl_subsurface` presenter host for `wgpu` Vulkan SwapChain.
//!
//! Mounts a desynchronized, click-through `wl_subsurface` placed directly below GTK3's
//! realized `GdkWaylandWindow` `wl_surface` on GDK's shared `wl_display` using a private
//! `wl_event_queue` (foreign-display guest mode — never steals GDK events and never closes
//! GDK's `wl_display`).
//!
//! Features:
//! - True native fractional DPI via `wp_viewporter` + `wp_fractional_scale_v1` (with clean
//!   integer `wl_surface.set_buffer_scale` fallback when `wp_viewporter` is unavailable).
//! - Dynamic symbol resolution (`dlsym(RTLD_DEFAULT, ...)`) for GDK Wayland getters and
//!   `wayland-sys` `dlopen` check so X11-only GTK3 builds still link and run cleanly.
//! - Custom GLib `GSource` wakeup bridge that observes events routed into our private
//!   `wl_event_queue` by GDK's Wayland socket reader (immediately cancelling `prepare_read`
//!   guards so GDK's libwayland reader count stays perfectly balanced).
//! - Explicit `DMRUN_DISABLE_WAYLAND_SUBSURFACE=1` escape hatch to force Cairo readback.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_int, c_uint, c_void};
use std::os::fd::{AsRawFd, RawFd};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gtk::glib::ObjectType;
use gtk::prelude::*;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::protocol::{
    wl_callback, wl_compositor, wl_region, wl_registry, wl_subcompositor, wl_subsurface,
    wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};

/// GLib priority for our private Wayland `wl_subsurface` `GSource`.
///
/// MUST equal `G_PRIORITY_DEFAULT` (`GDK_PRIORITY_EVENTS`), NOT `G_PRIORITY_DEFAULT + 1`:
/// GLib's `g_main_context_check()` stops checking lower-priority sources as soon as any
/// `G_PRIORITY_DEFAULT` source (such as GDK's Wayland event source receiving 500–1000 Hz
/// `wl_pointer.motion` events) becomes ready. Using `G_PRIORITY_DEFAULT` keeps FIFO
/// insertion order (GDK was attached first in `gtk::init()`, so GDK's `check()` still calls
/// `wl_display_read_events()` into our private queue first) while guaranteeing `wl_callback.done`
/// is NEVER starved during continuous mouse movement.
pub(crate) const WAYLAND_SUBSURFACE_GSOURCE_PRIORITY: c_int = gtk::glib::ffi::G_PRIORITY_DEFAULT;

const DEFAULT_REFRESH_US: u64 = 16_667;
const MIN_REFRESH_US: u64 = 2_000; // 500 Hz upper bound
const MAX_REFRESH_US: u64 = 50_000; // 20 Hz lower bound

/// Parse an env-var truthy opt-out flag (`1`, `true`, `yes`, case-insensitive).
#[inline]
pub(crate) fn parse_wayland_disable_flag(val: Option<&str>) -> bool {
    val.map(str::trim)
        .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// Return `true` when `DMRUN_DISABLE_WAYLAND_SUBSURFACE` explicitly disables the Wayland
/// zero-copy subsurface path (forcing fallback to the async BGRA Cairo readback path).
#[inline]
pub(crate) fn is_wayland_subsurface_disabled_by_env() -> bool {
    parse_wayland_disable_flag(std::env::var("DMRUN_DISABLE_WAYLAND_SUBSURFACE").ok().as_deref())
}

/// Compute the effective display scale factor for the Wayland subsurface.
///
/// Uses `wp_fractional_scale_v1`'s exact `preferred_scale / 120.0` (e.g. `150 -> 1.25`)
/// whenever `wp_viewporter` is active and a preferred scale has been advertised; otherwise
/// falls back cleanly to GTK's integer `scale_factor`.
#[inline]
pub(crate) fn compute_effective_scale(
    preferred_scale_120: Option<u32>,
    has_viewport: bool,
    gtk_scale: f64,
) -> f64 {
    if has_viewport {
        if let Some(s120) = preferred_scale_120.filter(|&s| s > 0) {
            return f64::from(s120) / 120.0;
        }
    }
    if gtk_scale.is_finite() && gtk_scale >= 1.0 {
        gtk_scale
    } else {
        1.0
    }
}

/// Compute exact physical Vulkan swapchain buffer dimensions `(width, height)` for a logical
/// surface allocation `(logical_w, logical_h)`:
/// - With `wp_viewporter` + `wp_fractional_scale_v1`: rounds halfway away from zero using
///   exact integer protocol math `(logical * scale_120 + 60) / 120`, matching Niri / wlroots /
///   Mutter / KWin to the exact pixel.
/// - With `wp_viewporter` only (no fractional scale yet): multiplies by `gtk_scale`.
/// - Without `wp_viewporter` (`set_buffer_scale(gtk_scale)` fallback): guarantees exact integer
///   multiples of `gtk_scale` as required by the Wayland protocol (`invalid_size` otherwise).
/// - Never returns `0` for either dimension.
#[inline]
pub(crate) fn compute_wayland_buffer_size(
    logical_w: i32,
    logical_h: i32,
    preferred_scale_120: Option<u32>,
    has_viewport: bool,
    gtk_scale: i32,
) -> (u32, u32) {
    let lw = logical_w.max(1) as u64;
    let lh = logical_h.max(1) as u64;
    let scale_int = gtk_scale.max(1) as u64;
    if has_viewport {
        if let Some(s120) = preferred_scale_120.filter(|&s| s > 0) {
            let s = u64::from(s120);
            let bw = ((lw.saturating_mul(s) + 60) / 120).max(1);
            let bh = ((lh.saturating_mul(s) + 60) / 120).max(1);
            return (bw.min(u32::MAX as u64) as u32, bh.min(u32::MAX as u64) as u32);
        }
    }
    let bw = lw.saturating_mul(scale_int).max(scale_int);
    let bh = lh.saturating_mul(scale_int).max(scale_int);
    (bw.min(u32::MAX as u64) as u32, bh.min(u32::MAX as u64) as u32)
}

/// Snap a logical GTK cutout rectangle `(lx, ly, lw, lh)` INWARD to exact integer GTK logical
/// coordinates `(x, y, w, h)` so every physical pixel exposed through Cairo's `Operator::Clear`
/// hole is guaranteed to stay inside the outward-snapped Vulkan map viewport (zero 1px
/// transparent edge seams at 1.25x / 1.5x / 1.75x fractional scales).
#[inline]
pub(crate) fn snap_wayland_cutout_logical(
    lx: f64,
    ly: f64,
    lw: f64,
    lh: f64,
) -> Option<(f64, f64, f64, f64)> {
    if !lx.is_finite() || !ly.is_finite() || !lw.is_finite() || !lh.is_finite() || lw <= 0.0 || lh <= 0.0 {
        return None;
    }
    let x0 = lx.max(0.0).ceil();
    let y0 = ly.max(0.0).ceil();
    let x1 = (lx + lw).floor();
    let y1 = (ly + lh).floor();
    let w = x1 - x0;
    let h = y1 - y0;
    if w >= 1.0 && h >= 1.0 {
        Some((x0, y0, w, h))
    } else {
        None
    }
}

/// Convert a GTK logical `#stage` rectangle `(lx, ly, lw, lh)` into true Wayland physical
/// swapchain pixel bounds `[px, py, pw, ph]`, snapped OUTWARD and clamped to `[surface_w, surface_h]`.
///
/// Pairing outward-snapped physical Vulkan bounds with [`snap_wayland_cutout_logical`] guarantees
/// every cleared Cairo pixel is covered by opaque map pixels with zero transparent 1px seams.
#[inline]
pub(crate) fn compute_wayland_physical_stage_rect(
    logical_rect: (f64, f64, f64, f64),
    effective_scale: f64,
    surface_w: u32,
    surface_h: u32,
) -> [u32; 4] {
    let (lx, ly, lw, lh) = logical_rect;
    let scale = if effective_scale.is_finite() && effective_scale > 0.0 {
        effective_scale
    } else {
        1.0
    };
    let surf_w = surface_w.max(1);
    let surf_h = surface_h.max(1);
    let x0 = (lx.max(0.0) * scale).floor().clamp(0.0, (surf_w - 1) as f64) as u32;
    let y0 = (ly.max(0.0) * scale).floor().clamp(0.0, (surf_h - 1) as f64) as u32;
    let x1 = ((lx.max(0.0) + lw.max(0.0)) * scale)
        .ceil()
        .clamp((x0 + 1) as f64, surf_w as f64) as u32;
    let y1 = ((ly.max(0.0) + lh.max(0.0)) * scale)
        .ceil()
        .clamp((y0 + 1) as f64, surf_h as f64) as u32;
    let w = x1.saturating_sub(x0).max(1).min(surf_w.saturating_sub(x0).max(1));
    let h = y1.saturating_sub(y0).max(1).min(surf_h.saturating_sub(y0).max(1));
    [x0, y0, w, h]
}

/// Events observed during a non-blocking `EventQueue::dispatch_pending` pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WaylandDispatchEvents {
    pub frame_done: bool,
    pub frame_callback_ms: Option<u32>,
    pub scale_changed: bool,
}

/// Non-blocking Linux `eventfd` wakeup primitive for signaling the dedicated Wayland render thread
/// from the GTK main thread (new 20 Hz view, resize, settings change, unmap, or shutdown).
pub(crate) struct WaylandWakeFd {
    fd: RawFd,
}

impl WaylandWakeFd {
    pub(crate) fn new() -> Result<Self, String> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd < 0 {
            return Err(format!(
                "eventfd() failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self { fd })
    }

    #[inline]
    pub(crate) fn raw_fd(&self) -> RawFd {
        self.fd
    }

    /// Signal the render thread to wake from `ppoll` immediately (lock-free, non-blocking).
    #[inline]
    pub(crate) fn wake(&self) {
        let val: u64 = 1;
        unsafe {
            let _ = libc::write(
                self.fd,
                (&val as *const u64).cast::<c_void>(),
                std::mem::size_of::<u64>(),
            );
        }
    }

    /// Drain all pending wake counts without blocking. Returns `true` if at least one wake arrived.
    #[inline]
    pub(crate) fn drain(&self) -> bool {
        let mut drained = false;
        let mut buf: u64 = 0;
        loop {
            let n = unsafe {
                libc::read(
                    self.fd,
                    (&mut buf as *mut u64).cast::<c_void>(),
                    std::mem::size_of::<u64>(),
                )
            };
            if n > 0 {
                drained = true;
            } else {
                break;
            }
        }
        drained
    }
}

impl Drop for WaylandWakeFd {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe {
                let _ = libc::close(self.fd);
            }
            self.fd = -1;
        }
    }
}

/// Outcome of a single [`WaylandRenderClock::wait_or_poll`] iteration on the render thread.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WaylandPollResult {
    pub frame_done: bool,
    pub disconnected: bool,
}

/// Dedicated render-thread half of a mounted Wayland `wl_subsurface`.
///
/// Owns the private `wl_event_queue` and child-surface handles (`wl_surface`, `wp_viewport`)
/// so Vulkan rendering, VSync `wl_surface.frame()` callbacks, and `wp_viewport` resizing run
/// completely off the GTK3 main thread — immune to GTK3/WebKitGTK SHM repaints and `memfd_create`
/// page-fault stalls.
pub(crate) struct WaylandRenderClock {
    conn: Connection,
    event_queue: EventQueue<WaylandState>,
    qh: QueueHandle<WaylandState>,
    state: WaylandState,
    child_surface: wl_surface::WlSurface,
    viewport: Option<wp_viewport::WpViewport>,
    compositor_version: u32,
    last_logical_w: i32,
    last_logical_h: i32,
    last_buffer_scale: i32,
    last_frame_done: Option<Instant>,
    estimated_refresh: Duration,
    shared_scale_120: Arc<AtomicU32>,
    unmapped_flag: Arc<AtomicBool>,
}

impl WaylandRenderClock {
    #[inline]
    pub(crate) fn has_viewport(&self) -> bool {
        self.viewport.is_some()
    }

    #[inline]
    pub(crate) fn is_unmapped(&self) -> bool {
        self.unmapped_flag.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn is_frame_callback_pending(&self) -> bool {
        self.state.frame_callback.is_some()
    }

    #[inline]
    pub(crate) fn preferred_scale_120(&self) -> Option<u32> {
        self.state.preferred_scale_120
    }

    #[inline]
    pub(crate) fn effective_scale(&self, gtk_scale: f64) -> f64 {
        compute_effective_scale(
            self.state.preferred_scale_120,
            self.viewport.is_some(),
            gtk_scale,
        )
    }

    /// Synchronize child-surface `wp_viewport.set_destination(logical_w, logical_h)` (or legacy
    /// `wl_surface.set_buffer_scale`) atomically ahead of `vkQueuePresentKHR`, returning the exact
    /// native swapchain buffer size `(buf_w, buf_h)`.
    pub(crate) fn sync_viewport_destination(
        &mut self,
        logical_w: i32,
        logical_h: i32,
        gtk_scale: i32,
    ) -> (u32, u32) {
        let lw = logical_w.max(1);
        let lh = logical_h.max(1);
        let scale_int = gtk_scale.max(1);
        if !self.is_unmapped() {
            if let Some(ref vp) = self.viewport {
                if lw != self.last_logical_w || lh != self.last_logical_h {
                    vp.set_destination(lw, lh);
                    self.last_logical_w = lw;
                    self.last_logical_h = lh;
                    let _ = self.conn.flush();
                }
            } else {
                if scale_int != self.last_buffer_scale {
                    if self.compositor_version >= 3 {
                        self.child_surface.set_buffer_scale(scale_int);
                    }
                    self.last_buffer_scale = scale_int;
                    let _ = self.conn.flush();
                }
                self.last_logical_w = lw;
                self.last_logical_h = lh;
            }
        }
        compute_wayland_buffer_size(
            lw,
            lh,
            self.state.preferred_scale_120,
            self.viewport.is_some(),
            scale_int,
        )
    }

    /// Arm `child_surface.frame()` right before `frame.present()` (no-op if already pending).
    pub(crate) fn request_frame_callback(&mut self) {
        if self.is_unmapped() || self.state.frame_callback.is_some() {
            return;
        }
        let cb = self.child_surface.frame(&self.qh, ());
        self.state.frame_callback = Some(cb);
    }

    /// Arm `child_surface.frame()` and commit with no new buffer for 0%-GPU static frame skipping.
    ///
    /// Strictly idempotent while a frame callback is already pending so high-rate ticks can NEVER
    /// flood the Wayland socket send buffer (`EAGAIN`).
    pub(crate) fn commit_bare_frame_callback(&mut self) {
        if self.is_unmapped() || self.state.frame_callback.is_some() {
            return;
        }
        self.request_frame_callback();
        self.child_surface.commit();
        let _ = self.conn.flush();
    }

    #[inline]
    pub(crate) fn flush(&self) {
        if !self.is_unmapped() {
            let _ = self.conn.flush();
        }
    }

    fn dispatch_pending_inner(&mut self, now: Instant) -> WaylandDispatchEvents {
        self.state.frame_done = false;
        self.state.scale_changed = false;
        if let Err(err) = self.event_queue.dispatch_pending(&mut self.state) {
            tracing::debug!("Wayland render-thread event_queue dispatch_pending error: {err}");
        }
        if self.state.scale_changed {
            self.shared_scale_120.store(
                self.state.preferred_scale_120.unwrap_or(0),
                Ordering::Release,
            );
        }
        let events = WaylandDispatchEvents {
            frame_done: self.state.frame_done,
            frame_callback_ms: self.state.last_frame_callback_ms,
            scale_changed: self.state.scale_changed,
        };
        if events.frame_done {
            if let Some(prev) = self.last_frame_done {
                let delta_us = now.saturating_duration_since(prev).as_micros() as u64;
                if (MIN_REFRESH_US..=MAX_REFRESH_US).contains(&delta_us) {
                    let prev_us = self.estimated_refresh.as_micros() as f64;
                    let cur_us = delta_us as f64;
                    let smoothed_us = if (cur_us - prev_us).abs() > prev_us * 0.25 {
                        cur_us
                    } else {
                        prev_us * 0.8 + cur_us * 0.2
                    };
                    self.estimated_refresh = Duration::from_micros(
                        smoothed_us.round().max(MIN_REFRESH_US as f64) as u64,
                    );
                }
            }
            self.last_frame_done = Some(now);
        }
        events
    }

    /// Thread-safe Wayland `prepare_read()` + `ppoll([wl_fd, wake_fd], timeout)` wait.
    ///
    /// - Only invokes `guard.read()` when `wl_fd` actually reports `POLLIN` (so GDK and this
    ///   thread wake concurrently and never deadlock; timeouts and `wake_fd`-only wakeups drop
    ///   `guard` -> `wl_display_cancel_read()` in <1 µs without touching GDK).
    /// - When GDK is busy inside Cairo/WebKitGTK drawing, GDK holds zero active `prepare_read`
    ///   guards, so `guard.read()` succeeds immediately with zero blocking from GTK.
    pub(crate) fn wait_or_poll(
        &mut self,
        wake: &WaylandWakeFd,
        timeout: Option<Duration>,
    ) -> WaylandPollResult {
        let mut events = self.dispatch_pending_inner(Instant::now());
        let mail_ready = wake.drain();
        if events.frame_done || events.scale_changed || mail_ready {
            return WaylandPollResult {
                frame_done: events.frame_done,
                disconnected: false,
            };
        }

        if self.is_unmapped() {
            // Do not touch the Wayland socket while unmapped; wait only on `wake_fd`.
            let mut pfd = libc::pollfd {
                fd: wake.raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ts_opt = timeout.map(|d| libc::timespec {
                tv_sec: d.as_secs().min(i64::MAX as u64) as libc::time_t,
                tv_nsec: d.subsec_nanos() as libc::c_long,
            });
            let ts_ptr = ts_opt
                .as_ref()
                .map_or(std::ptr::null(), |t| t as *const libc::timespec);
            let rc = unsafe { libc::ppoll(&mut pfd, 1, ts_ptr, std::ptr::null()) };
            if rc > 0 && (pfd.revents & libc::POLLIN) != 0 {
                let _ = wake.drain();
            }
            return WaylandPollResult {
                frame_done: false,
                disconnected: false,
            };
        }

        let _ = self.conn.flush();
        let mut disconnected = false;
        if let Some(guard) = self.event_queue.prepare_read() {
            let wl_fd = guard.connection_fd().as_raw_fd();
            let mut pfds = [
                libc::pollfd {
                    fd: wl_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wake.raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let ts_opt = timeout.map(|d| libc::timespec {
                tv_sec: d.as_secs().min(i64::MAX as u64) as libc::time_t,
                tv_nsec: d.subsec_nanos() as libc::c_long,
            });
            let ts_ptr = ts_opt
                .as_ref()
                .map_or(std::ptr::null(), |t| t as *const libc::timespec);
            let rc = unsafe { libc::ppoll(pfds.as_mut_ptr(), 2, ts_ptr, std::ptr::null()) };
            if rc > 0 {
                if (pfds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                    drop(guard);
                    disconnected = true;
                } else if (pfds[0].revents & libc::POLLIN) != 0 {
                    let _ = guard.read();
                } else {
                    drop(guard);
                }
                if (pfds[1].revents & libc::POLLIN) != 0 {
                    let _ = wake.drain();
                }
            } else {
                drop(guard);
            }
        }

        if !disconnected {
            let more = self.dispatch_pending_inner(Instant::now());
            events.frame_done |= more.frame_done;
        }
        WaylandPollResult {
            frame_done: events.frame_done,
            disconnected,
        }
    }
}

#[derive(Default)]
struct WaylandState {
    compositor: Option<wl_compositor::WlCompositor>,
    subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    fractional_scale_manager:
        Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    preferred_scale_120: Option<u32>,
    scale_changed: bool,
    frame_callback: Option<wl_callback::WlCallback>,
    frame_done: bool,
    last_frame_callback_ms: Option<u32>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" if state.compositor.is_none() => {
                    let bound = registry.bind::<wl_compositor::WlCompositor, _, _>(
                        name,
                        version.min(4),
                        qh,
                        (),
                    );
                    state.compositor = Some(bound);
                }
                "wl_subcompositor" if state.subcompositor.is_none() => {
                    let bound = registry.bind::<wl_subcompositor::WlSubcompositor, _, _>(
                        name,
                        version.min(1),
                        qh,
                        (),
                    );
                    state.subcompositor = Some(bound);
                }
                "wp_viewporter" if state.viewporter.is_none() => {
                    let bound = registry.bind::<wp_viewporter::WpViewporter, _, _>(
                        name,
                        version.min(1),
                        qh,
                        (),
                    );
                    state.viewporter = Some(bound);
                }
                "wp_fractional_scale_manager_v1" if state.fractional_scale_manager.is_none() => {
                    let bound = registry
                        .bind::<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, _, _>(
                            name,
                            version.min(1),
                            qh,
                            (),
                        );
                    state.fractional_scale_manager = Some(bound);
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Output enter/leave and preferred integer scale are informational; fractional scale
        // arrives on `wp_fractional_scale_v1` and GTK tracks fallback integer scale.
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { callback_data } = event {
            if state
                .frame_callback
                .as_ref()
                .is_some_and(|active| active.id() == proxy.id())
            {
                state.frame_callback = None;
            }
            state.frame_done = true;
            state.last_frame_callback_ms = Some(callback_data);
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _proxy: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if scale > 0 && state.preferred_scale_120 != Some(scale) {
                tracing::debug!(
                    "Wayland wp_fractional_scale_v1 preferred_scale updated: {} ({:.4}x)",
                    scale,
                    f64::from(scale) / 120.0
                );
                state.preferred_scale_120 = Some(scale);
                state.scale_changed = true;
            }
        }
    }
}

delegate_noop!(WaylandState: ignore wl_compositor::WlCompositor);
delegate_noop!(WaylandState: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(WaylandState: ignore wl_region::WlRegion);
delegate_noop!(WaylandState: ignore wl_subsurface::WlSubsurface);
delegate_noop!(WaylandState: ignore wp_viewporter::WpViewporter);
delegate_noop!(WaylandState: ignore wp_viewport::WpViewport);
delegate_noop!(WaylandState: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);

// ---------------------------------------------------------------------------
// Custom GLib GSource bridging libwayland's private wl_event_queue into gtk::main()
// ---------------------------------------------------------------------------

struct WaylandGSourcePayload {
    conn: Rc<RefCell<Option<Connection>>>,
    event_queue: Rc<RefCell<Option<EventQueue<WaylandState>>>>,
    detached: Rc<Cell<bool>>,
    on_dispatch: Box<dyn FnMut() -> bool>,
}

#[repr(C)]
struct WaylandGSource {
    base: gtk::glib::ffi::GSource,
    payload: *mut WaylandGSourcePayload,
}

#[repr(transparent)]
struct SyncGSourceFuncs(gtk::glib::ffi::GSourceFuncs);

// SAFETY: `GSourceFuncs` only holds immutable function pointers initialized at compile time.
unsafe impl Sync for SyncGSourceFuncs {}

static WAYLAND_GSOURCE_FUNCS: SyncGSourceFuncs = SyncGSourceFuncs(gtk::glib::ffi::GSourceFuncs {
    prepare: Some(wayland_gsource_prepare),
    check: Some(wayland_gsource_check),
    dispatch: Some(wayland_gsource_dispatch),
    finalize: Some(wayland_gsource_finalize),
    closure_callback: None,
    closure_marshal: None,
});

#[inline]
fn queue_has_pending_events(payload: &WaylandGSourcePayload, flush_first: bool) -> bool {
    if payload.detached.get() {
        return false;
    }
    if flush_first {
        if let Ok(conn_guard) = payload.conn.try_borrow() {
            if let Some(conn) = conn_guard.as_ref() {
                let _ = conn.flush();
            }
        }
    }
    let Ok(eq_guard) = payload.event_queue.try_borrow() else {
        return false;
    };
    let Some(eq) = eq_guard.as_ref() else {
        return false;
    };
    // MUST check our private `wl_event_queue` via `wl_display_prepare_read_queue` (`eq.prepare_read()`),
    // NOT `conn.prepare_read()` which only inspects GDK's default queue!
    match eq.prepare_read() {
        // `None` means libwayland reports events already queued on our private `wl_event_queue`.
        None => true,
        // `Some(guard)` means our queue is empty; drop immediately to call `wl_display_cancel_read`
        // so GDK's reader count stays completely clean!
        Some(guard) => {
            drop(guard);
            false
        }
    }
}

unsafe extern "C" fn wayland_gsource_prepare(
    source: *mut gtk::glib::ffi::GSource,
    timeout: *mut c_int,
) -> gtk::glib::ffi::gboolean {
    if !timeout.is_null() {
        unsafe {
            *timeout = -1;
        }
    }
    if source.is_null() {
        return gtk::glib::ffi::GFALSE;
    }
    let wl_src = unsafe { &*(source as *const WaylandGSource) };
    if wl_src.payload.is_null() {
        return gtk::glib::ffi::GFALSE;
    }
    let payload = unsafe { &*wl_src.payload };
    if queue_has_pending_events(payload, true) {
        gtk::glib::ffi::GTRUE
    } else {
        gtk::glib::ffi::GFALSE
    }
}

unsafe extern "C" fn wayland_gsource_check(
    source: *mut gtk::glib::ffi::GSource,
) -> gtk::glib::ffi::gboolean {
    if source.is_null() {
        return gtk::glib::ffi::GFALSE;
    }
    let wl_src = unsafe { &*(source as *const WaylandGSource) };
    if wl_src.payload.is_null() {
        return gtk::glib::ffi::GFALSE;
    }
    let payload = unsafe { &*wl_src.payload };
    if queue_has_pending_events(payload, false) {
        gtk::glib::ffi::GTRUE
    } else {
        gtk::glib::ffi::GFALSE
    }
}

unsafe extern "C" fn wayland_gsource_dispatch(
    source: *mut gtk::glib::ffi::GSource,
    _callback: gtk::glib::ffi::GSourceFunc,
    _user_data: gtk::glib::ffi::gpointer,
) -> gtk::glib::ffi::gboolean {
    if source.is_null() {
        return gtk::glib::ffi::GFALSE;
    }
    let wl_src = unsafe { &mut *(source as *mut WaylandGSource) };
    if wl_src.payload.is_null() {
        return gtk::glib::ffi::GFALSE;
    }
    let payload = unsafe { &mut *wl_src.payload };
    if payload.detached.get() {
        return gtk::glib::ffi::GFALSE;
    }
    let keep = (payload.on_dispatch)();
    if keep && !payload.detached.get() {
        gtk::glib::ffi::GTRUE
    } else {
        gtk::glib::ffi::GFALSE
    }
}

unsafe extern "C" fn wayland_gsource_finalize(source: *mut gtk::glib::ffi::GSource) {
    if source.is_null() {
        return;
    }
    let wl_src = unsafe { &mut *(source as *mut WaylandGSource) };
    if !wl_src.payload.is_null() {
        let ptr = std::mem::replace(&mut wl_src.payload, std::ptr::null_mut());
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

struct WaylandGSourceHandle {
    source: *mut gtk::glib::ffi::GSource,
    conn_slot: Rc<RefCell<Option<Connection>>>,
    event_queue_slot: Rc<RefCell<Option<EventQueue<WaylandState>>>>,
    detached: Rc<Cell<bool>>,
}

impl Drop for WaylandGSourceHandle {
    fn drop(&mut self) {
        self.detached.set(true);
        // Drop the GSource's clone of `Connection` immediately so teardown never lingers
        // even when triggered from inside `dispatch()`.
        if let Ok(mut slot) = self.conn_slot.try_borrow_mut() {
            slot.take();
        }
        let _ = &self.event_queue_slot;
        if !self.source.is_null() {
            unsafe {
                gtk::glib::ffi::g_source_destroy(self.source);
                gtk::glib::ffi::g_source_unref(self.source);
            }
            self.source = std::ptr::null_mut();
        }
    }
}

// ---------------------------------------------------------------------------
// Dynamic GDK3 Wayland symbol resolution (keeps X11-only GTK3 builds linkable)
// ---------------------------------------------------------------------------

type GdkWaylandDisplayGetWlDisplay =
    unsafe extern "C" fn(*mut c_void) -> *mut wayland_sys::client::wl_display;
type GdkWaylandWindowGetWlSurface =
    unsafe extern "C" fn(*mut c_void) -> *mut wayland_sys::client::wl_proxy;

unsafe fn resolve_dlsym(name: &CStr) -> Option<*mut c_void> {
    let ptr = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if ptr.is_null() { None } else { Some(ptr) }
}

/// Active zero-copy Wayland `wl_subsurface` attached below a realized `gtk::Window`.
pub struct WaylandSubsurfaceHost {
    conn: Connection,
    event_queue: Rc<RefCell<Option<EventQueue<WaylandState>>>>,
    qh: QueueHandle<WaylandState>,
    state: WaylandState,
    _registry: wl_registry::WlRegistry,
    /// Borrowed GDK parent `wl_surface` — NEVER destroyed by us.
    _parent_surface: wl_surface::WlSurface,
    child_surface: Option<wl_surface::WlSurface>,
    subsurface: Option<wl_subsurface::WlSubsurface>,
    viewport: Option<wp_viewport::WpViewport>,
    fractional_scale: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    compositor_version: u32,
    raw_display: NonNull<c_void>,
    raw_child_surface: NonNull<c_void>,
    last_sub_x: i32,
    last_sub_y: i32,
    last_logical_w: i32,
    last_logical_h: i32,
    last_buffer_scale: i32,
    last_frame_done: Option<Instant>,
    estimated_refresh: Duration,
    gsource: Option<WaylandGSourceHandle>,
    shared_scale_120: Arc<AtomicU32>,
    unmapped_flag: Arc<AtomicBool>,
    detached_wake: Option<Arc<WaylandWakeFd>>,
    render_clock_detached: bool,
    unmapped: bool,
    torn_down: bool,
}

impl WaylandSubsurfaceHost {
    /// Attempt to mount a zero-copy Wayland `wl_subsurface` below a realized `gtk::Window`.
    ///
    /// Returns:
    /// - `Ok(Some(host))` when running on Wayland and subsurface setup succeeded.
    /// - `Ok(None)` when running on X11/non-Wayland or disabled via
    ///   `DMRUN_DISABLE_WAYLAND_SUBSURFACE=1`.
    /// - `Err(reason)` when on Wayland but a required Wayland library/symbol/global failed
    ///   (caller should log and fall back to the async Cairo readback path).
    pub fn try_mount(
        window: &gtk::Window,
        logical_w: i32,
        logical_h: i32,
        gtk_scale: i32,
    ) -> Result<Option<Self>, String> {
        if is_wayland_subsurface_disabled_by_env() {
            tracing::info!(
                "Wayland subsurface disabled by DMRUN_DISABLE_WAYLAND_SUBSURFACE; using Cairo readback"
            );
            return Ok(None);
        }

        let display = WidgetExt::display(window);
        if !display.backend().is_wayland() {
            return Ok(None);
        }

        let Some(gdk_win) = window.window() else {
            return Err("GTK window has no realized GdkWindow yet".to_string());
        };
        if gdk_win.type_().name() != "GdkWaylandWindow" {
            return Ok(None);
        }

        // Ensure GDK never advertises an opaque region on the parent Wayland surface so our
        // Cairo `Operator::Clear` cutout exposes the subsurface beneath cleanly.
        gdk_win.set_opaque_region(None);

        if !wayland_sys::client::is_lib_available() {
            return Err("libwayland-client is unavailable for dlopen".to_string());
        }

        let (get_wl_display, get_wl_surface): (
            GdkWaylandDisplayGetWlDisplay,
            GdkWaylandWindowGetWlSurface,
        ) = unsafe {
            let disp_sym = resolve_dlsym(c"gdk_wayland_display_get_wl_display")
                .ok_or_else(|| "Missing symbol gdk_wayland_display_get_wl_display".to_string())?;
            let surf_sym = resolve_dlsym(c"gdk_wayland_window_get_wl_surface")
                .ok_or_else(|| "Missing symbol gdk_wayland_window_get_wl_surface".to_string())?;
            (std::mem::transmute(disp_sym), std::mem::transmute(surf_sym))
        };

        let wl_display_ptr = unsafe { get_wl_display(display.as_ptr() as *mut c_void) };
        let Some(raw_display) = NonNull::new(wl_display_ptr.cast::<c_void>()) else {
            return Err("gdk_wayland_display_get_wl_display returned NULL".to_string());
        };

        let parent_surface_ptr = unsafe { get_wl_surface(gdk_win.as_ptr() as *mut c_void) };
        if parent_surface_ptr.is_null() {
            return Err("gdk_wayland_window_get_wl_surface returned NULL".to_string());
        }

        // SAFETY: `wl_display_ptr` is owned by GDK and remains alive for the lifetime of the
        // GTK main loop. `from_foreign_display` creates a private `wl_event_queue` with
        // `owns_display: false` so dropping our Connection never calls `wl_display_disconnect`.
        let backend = unsafe { Backend::from_foreign_display(wl_display_ptr) };
        let conn = Connection::from_backend(backend);

        // SAFETY: `parent_surface_ptr` is a valid GDK `wl_surface` proxy on `wl_display_ptr`;
        // `ObjectId::from_ptr` wraps it as non-owned so we never destroy GDK's surface.
        let parent_id = unsafe {
            ObjectId::from_ptr(wl_surface::WlSurface::interface(), parent_surface_ptr)
        }
        .map_err(|e| format!("Failed to wrap GDK parent wl_surface: {e}"))?;
        let parent_surface = wl_surface::WlSurface::from_id(&conn, parent_id)
            .map_err(|e| format!("Failed to construct parent WlSurface proxy: {e}"))?;

        let mut event_queue: EventQueue<WaylandState> = conn.new_event_queue();
        let qh = event_queue.handle();
        let mut state = WaylandState::default();
        let registry = conn.display().get_registry(&qh, ());

        // One-time startup roundtrip BEFORE gtk::main() to bind compositor / subcompositor /
        // optional wp_viewporter + wp_fractional_scale_manager_v1.
        event_queue
            .roundtrip(&mut state)
            .map_err(|e| format!("Initial Wayland registry roundtrip failed: {e}"))?;

        let Some(compositor) = state.compositor.clone() else {
            return Err("Wayland compositor did not advertise wl_compositor".to_string());
        };
        let Some(subcompositor) = state.subcompositor.clone() else {
            return Err("Wayland compositor did not advertise wl_subcompositor".to_string());
        };

        let compositor_version = compositor.version();
        let lw = logical_w.max(1);
        let lh = logical_h.max(1);
        let scale_int = gtk_scale.max(1);

        let child_surface = compositor.create_surface(&qh, ());
        let raw_child_surface = NonNull::new(child_surface.id().as_ptr().cast::<c_void>())
            .ok_or_else(|| "Created child wl_surface has NULL proxy pointer".to_string())?;

        // Attach an empty input region so 100% of pointer/touch input passes through to the
        // parent GTK3 + WebKitGTK surface.
        let empty_region = compositor.create_region(&qh, ());
        child_surface.set_input_region(Some(&empty_region));
        empty_region.destroy();

        let subsurface = subcompositor.get_subsurface(&child_surface, &parent_surface, &qh, ());
        subsurface.place_below(&parent_surface);
        subsurface.set_position(0, 0);
        subsurface.set_desync();

        let viewport = state.viewporter.as_ref().map(|vp| {
            let v = vp.get_viewport(&child_surface, &qh, ());
            if compositor_version >= 3 {
                child_surface.set_buffer_scale(1);
            }
            v.set_destination(lw, lh);
            v
        });

        let applied_buffer_scale = if viewport.is_some() {
            1
        } else {
            if compositor_version >= 3 {
                child_surface.set_buffer_scale(scale_int);
            }
            scale_int
        };

        let fractional_scale = if viewport.is_some() {
            state
                .fractional_scale_manager
                .as_ref()
                .map(|mgr| mgr.get_fractional_scale(&child_surface, &qh, ()))
        } else {
            None
        };

        child_surface.commit();
        let _ = conn.flush();

        // One extra startup roundtrip when `wp_fractional_scale_v1` is bound so we capture any
        // initial `PreferredScale` (e.g. `150 -> 1.25x` on Niri) before swapchain creation.
        if fractional_scale.is_some() {
            let _ = event_queue.roundtrip(&mut state);
            state.scale_changed = false;
        }

        let initial_scale_120 = state.preferred_scale_120.unwrap_or(0);
        Ok(Some(Self {
            conn,
            event_queue: Rc::new(RefCell::new(Some(event_queue))),
            qh,
            state,
            _registry: registry,
            _parent_surface: parent_surface,
            child_surface: Some(child_surface),
            subsurface: Some(subsurface),
            viewport,
            fractional_scale,
            compositor_version,
            raw_display,
            raw_child_surface,
            last_sub_x: 0,
            last_sub_y: 0,
            last_logical_w: lw,
            last_logical_h: lh,
            last_buffer_scale: applied_buffer_scale,
            last_frame_done: None,
            estimated_refresh: Duration::from_micros(DEFAULT_REFRESH_US),
            gsource: None,
            shared_scale_120: Arc::new(AtomicU32::new(initial_scale_120)),
            unmapped_flag: Arc::new(AtomicBool::new(false)),
            detached_wake: None,
            render_clock_detached: false,
            unmapped: false,
            torn_down: false,
        }))
    }

    /// Return `(wl_display*, child_wl_surface*)` suitable for `raw_window_handle::WaylandDisplayHandle`
    /// and `WaylandWindowHandle`.
    #[inline]
    pub fn raw_handles(&self) -> (NonNull<c_void>, NonNull<c_void>) {
        (self.raw_display, self.raw_child_surface)
    }

    #[inline]
    pub fn has_viewport(&self) -> bool {
        self.viewport.is_some()
    }

    #[inline]
    pub fn preferred_scale_120(&self) -> Option<u32> {
        if self.render_clock_detached {
            let v = self.shared_scale_120.load(Ordering::Acquire);
            if v > 0 { Some(v) } else { None }
        } else {
            self.state.preferred_scale_120
        }
    }

    #[inline]
    pub fn is_render_clock_detached(&self) -> bool {
        self.render_clock_detached
    }

    /// Detach the private `wl_event_queue` and child-surface handles into a `Send`
    /// [`WaylandRenderClock`] for the dedicated Wayland Vulkan render thread.
    ///
    /// Parent-surface ownership (`wl_subsurface`, `_parent_surface`) and protocol teardown order
    /// remain on the GTK main thread; caller MUST join the render thread (dropping `wgpu::Surface`
    /// and `WaylandRenderClock`) BEFORE calling [`Self::teardown`].
    pub(crate) fn take_render_clock(
        &mut self,
        wake: Arc<WaylandWakeFd>,
    ) -> Option<WaylandRenderClock> {
        if self.torn_down || self.unmapped || self.render_clock_detached {
            return None;
        }
        self.detach_glib_source();
        let event_queue = self.event_queue.try_borrow_mut().ok()?.take()?;
        let child_surface = self.child_surface.clone()?;
        let viewport = self.viewport.clone();
        self.shared_scale_120.store(
            self.state.preferred_scale_120.unwrap_or(0),
            Ordering::Release,
        );
        let moved_state = WaylandState {
            compositor: self.state.compositor.clone(),
            subcompositor: self.state.subcompositor.clone(),
            viewporter: self.state.viewporter.clone(),
            fractional_scale_manager: self.state.fractional_scale_manager.clone(),
            preferred_scale_120: self.state.preferred_scale_120,
            scale_changed: self.state.scale_changed,
            frame_callback: self.state.frame_callback.take(),
            frame_done: self.state.frame_done,
            last_frame_callback_ms: self.state.last_frame_callback_ms,
        };
        self.detached_wake = Some(wake);
        self.render_clock_detached = true;
        Some(WaylandRenderClock {
            conn: self.conn.clone(),
            event_queue,
            qh: self.qh.clone(),
            state: moved_state,
            child_surface,
            viewport,
            compositor_version: self.compositor_version,
            last_logical_w: self.last_logical_w,
            last_logical_h: self.last_logical_h,
            last_buffer_scale: self.last_buffer_scale,
            last_frame_done: self.last_frame_done,
            estimated_refresh: self.estimated_refresh,
            shared_scale_120: Arc::clone(&self.shared_scale_120),
            unmapped_flag: Arc::clone(&self.unmapped_flag),
        })
    }

    /// Update only `wl_subsurface.set_position(sub_x, sub_y)` on the parent GTK thread.
    /// Returns `true` when the position changed so the caller can commit the parent GTK surface.
    pub(crate) fn sync_subsurface_position_only(&mut self, sub_x: i32, sub_y: i32) -> bool {
        let sx = sub_x.max(0);
        let sy = sub_y.max(0);
        if self.unmapped || self.torn_down || (sx == self.last_sub_x && sy == self.last_sub_y) {
            return false;
        }
        if let Some(ref sub) = self.subsurface {
            sub.set_position(sx, sy);
        }
        self.last_sub_x = sx;
        self.last_sub_y = sy;
        let _ = self.conn.flush();
        true
    }

    #[inline]
    pub fn is_unmapped(&self) -> bool {
        self.unmapped || self.torn_down
    }

    /// True while a `wl_surface.frame()` callback is in flight awaiting `wl_callback.done`.
    #[inline]
    pub fn is_frame_callback_pending(&self) -> bool {
        self.state.frame_callback.is_some()
    }

    /// Effective fractional or integer scale factor for the subsurface.
    #[inline]
    pub fn effective_scale(&self, gtk_scale: f64) -> f64 {
        compute_effective_scale(
            self.preferred_scale_120(),
            self.viewport.is_some(),
            gtk_scale,
        )
    }

    /// Synchronize `wl_subsurface.set_position(sub_x, sub_y)` and
    /// `wp_viewport.set_destination(logical_w, logical_h)` (or `set_buffer_scale` when
    /// `wp_viewporter` is unavailable), returning `((buf_w, buf_h), position_changed)`.
    ///
    /// When `position_changed` is `true`, the caller must ensure the parent GTK surface commits
    /// because Wayland `wl_subsurface.set_position` is double-buffered on the parent surface.
    pub fn sync_subsurface_rect(
        &mut self,
        sub_x: i32,
        sub_y: i32,
        logical_w: i32,
        logical_h: i32,
        gtk_scale: i32,
    ) -> ((u32, u32), bool) {
        let sx = sub_x.max(0);
        let sy = sub_y.max(0);
        let lw = logical_w.max(1);
        let lh = logical_h.max(1);
        let scale_int = gtk_scale.max(1);
        let mut position_changed = false;

        if !self.unmapped && !self.torn_down {
            if let Some(ref vp) = self.viewport {
                let mut flushed = false;
                if sx != self.last_sub_x || sy != self.last_sub_y {
                    if let Some(ref sub) = self.subsurface {
                        sub.set_position(sx, sy);
                    }
                    self.last_sub_x = sx;
                    self.last_sub_y = sy;
                    position_changed = true;
                    flushed = true;
                }
                if lw != self.last_logical_w || lh != self.last_logical_h {
                    vp.set_destination(lw, lh);
                    self.last_logical_w = lw;
                    self.last_logical_h = lh;
                    flushed = true;
                }
                if flushed {
                    let _ = self.conn.flush();
                }
            } else {
                if scale_int != self.last_buffer_scale {
                    if let Some(ref surf) = self.child_surface {
                        if self.compositor_version >= 3 {
                            surf.set_buffer_scale(scale_int);
                        }
                    }
                    self.last_buffer_scale = scale_int;
                    let _ = self.conn.flush();
                }
                self.last_logical_w = lw;
                self.last_logical_h = lh;
            }
        }

        let buf = compute_wayland_buffer_size(
            lw,
            lh,
            self.state.preferred_scale_120,
            self.viewport.is_some(),
            scale_int,
        );
        (buf, position_changed)
    }

    /// Synchronize `wp_viewport.set_destination(logical_w, logical_h)` (or `set_buffer_scale`
    /// when `wp_viewporter` is unavailable) at origin `(0, 0)` and return the exact physical
    /// swapchain buffer dimensions `(buf_w, buf_h)` (never 0).
    pub fn sync_geometry(
        &mut self,
        logical_w: i32,
        logical_h: i32,
        gtk_scale: i32,
    ) -> (u32, u32) {
        self.sync_subsurface_rect(0, 0, logical_w, logical_h, gtk_scale)
            .0
    }

    /// Arm `child_surface.frame()` if no frame callback is currently pending.
    ///
    /// Does NOT commit `child_surface`; intended to be called right before `wgpu`'s
    /// `frame.present()` so Vulkan's `vkQueuePresentKHR` commits the new buffer and this
    /// frame callback atomically in a single Wayland transaction.
    pub fn request_frame_callback(&mut self) {
        if self.unmapped || self.torn_down || self.state.frame_callback.is_some() {
            return;
        }
        if let Some(ref surf) = self.child_surface {
            let cb = surf.frame(&self.qh, ());
            self.state.frame_callback = Some(cb);
        }
    }

    /// Arm `child_surface.frame()`, commit `child_surface` with no new buffer, and flush.
    ///
    /// Used when skipping a completely static frame so the Wayland compositor keeps displaying
    /// the previously committed buffer (0% GPU) while still delivering VSync frame callbacks
    /// (and automatically pausing them when occluded).
    pub fn commit_bare_frame_callback(&mut self) {
        if self.unmapped || self.torn_down || self.state.frame_callback.is_some() {
            return;
        }
        self.request_frame_callback();
        if let Some(ref surf) = self.child_surface {
            surf.commit();
        }
        let _ = self.conn.flush();
    }

    /// Flush outgoing requests queued on our Wayland connection handle.
    pub fn flush(&self) {
        if !self.torn_down {
            let _ = self.conn.flush();
        }
    }

    /// Attach the custom GLib `GSource` to the default main context so `gtk::main()` wakes
    /// immediately whenever `wl_callback.done` or `wp_fractional_scale_v1::preferred_scale`
    /// arrives in our private `wl_event_queue`.
    pub(crate) fn attach_glib_source<F>(&mut self, on_dispatch: F)
    where
        F: FnMut() -> bool + 'static,
    {
        if self.torn_down || self.unmapped {
            return;
        }
        self.detach_glib_source();

        let detached = Rc::new(Cell::new(false));
        let conn_slot = Rc::new(RefCell::new(Some(self.conn.clone())));
        let event_queue_slot = Rc::clone(&self.event_queue);
        let payload = Box::new(WaylandGSourcePayload {
            conn: Rc::clone(&conn_slot),
            event_queue: Rc::clone(&event_queue_slot),
            detached: Rc::clone(&detached),
            on_dispatch: Box::new(on_dispatch),
        });

        let raw_source = unsafe {
            gtk::glib::ffi::g_source_new(
                &WAYLAND_GSOURCE_FUNCS.0 as *const gtk::glib::ffi::GSourceFuncs
                    as *mut gtk::glib::ffi::GSourceFuncs,
                std::mem::size_of::<WaylandGSource>() as c_uint,
            )
        };
        if raw_source.is_null() {
            tracing::warn!("g_source_new returned NULL for Wayland subsurface wakeup bridge");
            return;
        }

        unsafe {
            let wl_src = &mut *(raw_source as *mut WaylandGSource);
            wl_src.payload = Box::into_raw(payload);
            // Share `G_PRIORITY_DEFAULT` (`GDK_PRIORITY_EVENTS`) with GDK's Wayland GSource.
            // Because GDK attached its source first in `gtk::init()`, GLib still runs GDK's
            // `check()` first (reading into our private queue via `wl_display_read_events()`),
            // and because both share priority 0, GLib checks and dispatches our `wl_callback.done`
            // in the exact same poll iteration without starving under 500–1000 Hz mouse motion!
            gtk::glib::ffi::g_source_set_priority(
                raw_source,
                WAYLAND_SUBSURFACE_GSOURCE_PRIORITY,
            );
            gtk::glib::ffi::g_source_set_can_recurse(raw_source, gtk::glib::ffi::GFALSE);
            gtk::glib::ffi::g_source_set_name(raw_source, c"dmrun-wayland-subsurface".as_ptr());
            gtk::glib::ffi::g_source_attach(raw_source, std::ptr::null_mut());
        }

        self.gsource = Some(WaylandGSourceHandle {
            source: raw_source,
            conn_slot,
            event_queue_slot,
            detached,
        });
    }

    pub(crate) fn detach_glib_source(&mut self) {
        self.gsource.take();
    }

    /// Dispatch any pending events already read into our private `wl_event_queue` (non-blocking)
    /// and return `(events, estimated_refresh)` for frame-clock timing.
    pub(crate) fn dispatch_pending(&mut self, now: Instant) -> (WaylandDispatchEvents, Duration) {
        if self.torn_down {
            return (WaylandDispatchEvents::default(), self.estimated_refresh);
        }
        self.state.frame_done = false;
        self.state.scale_changed = false;
        if let Ok(mut eq_guard) = self.event_queue.try_borrow_mut() {
            if let Some(eq) = eq_guard.as_mut() {
                if let Err(err) = eq.dispatch_pending(&mut self.state) {
                    tracing::debug!("Wayland private event_queue dispatch_pending error: {err}");
                }
            }
        }
        let events = WaylandDispatchEvents {
            frame_done: self.state.frame_done,
            frame_callback_ms: self.state.last_frame_callback_ms,
            scale_changed: self.state.scale_changed,
        };
        if events.frame_done {
            if let Some(prev) = self.last_frame_done {
                let delta = now.saturating_duration_since(prev);
                let delta_us = delta.as_micros() as u64;
                if (MIN_REFRESH_US..=MAX_REFRESH_US).contains(&delta_us) {
                    let prev_us = self.estimated_refresh.as_micros() as f64;
                    let cur_us = delta_us as f64;
                    let smoothed_us = if (cur_us - prev_us).abs() > prev_us * 0.25 {
                        cur_us
                    } else {
                        prev_us * 0.8 + cur_us * 0.2
                    };
                    self.estimated_refresh =
                        Duration::from_micros(smoothed_us.round().max(MIN_REFRESH_US as f64) as u64);
                }
            }
            self.last_frame_done = Some(now);
        }
        (events, self.estimated_refresh)
    }

    /// Safety guard invoked from `gtk::Window::connect_unmap`.
    ///
    /// Detaches the GLib wakeup `GSource` and unlinks the `wl_subsurface` role BEFORE GDK
    /// destroys the parent `wl_surface`, while deliberately keeping `child_surface` alive
    /// until `wgpu::Surface` is dropped and [`Self::teardown`] runs.
    pub(crate) fn on_parent_unmap(&mut self) {
        if self.torn_down || self.unmapped {
            return;
        }
        self.unmapped = true;
        self.unmapped_flag.store(true, Ordering::Release);
        if let Some(wake) = self.detached_wake.as_ref() {
            wake.wake();
        }
        self.detach_glib_source();
        self.state.frame_callback.take();
        // When the render thread owns `viewport`/`fractional_scale`, keep them alive until the
        // render thread joins and `teardown()` destroys them in strict protocol order.
        if !self.render_clock_detached {
            if let Some(frac) = self.fractional_scale.take() {
                frac.destroy();
            }
            if let Some(vp) = self.viewport.take() {
                vp.destroy();
            }
        }
        if let Some(sub) = self.subsurface.take() {
            sub.destroy();
        }
        let _ = self.conn.flush();
    }

    /// Tear down the Wayland subsurface cleanly in strict protocol order:
    /// `GSource` -> `wp_fractional_scale_v1` -> `wp_viewport` -> `wl_subsurface` ->
    /// `child_surface` -> bound globals -> `conn.flush()`.
    ///
    /// Caller MUST drop `wgpu::Surface<'static>` BEFORE calling `teardown()`.
    pub fn teardown(&mut self) {
        if self.torn_down {
            return;
        }
        self.torn_down = true;
        self.unmapped = true;
        self.unmapped_flag.store(true, Ordering::Release);
        if let Some(wake) = self.detached_wake.take() {
            wake.wake();
        }
        self.render_clock_detached = false;

        self.detach_glib_source();
        self.state.frame_callback.take();

        if let Some(frac) = self.fractional_scale.take() {
            frac.destroy();
        }
        if let Some(vp) = self.viewport.take() {
            vp.destroy();
        }
        if let Some(sub) = self.subsurface.take() {
            sub.destroy();
        }
        if let Some(surf) = self.child_surface.take() {
            surf.destroy();
        }
        if let Some(mgr) = self.state.fractional_scale_manager.take() {
            mgr.destroy();
        }
        if let Some(vp_global) = self.state.viewporter.take() {
            vp_global.destroy();
        }
        if let Some(subcomp) = self.state.subcompositor.take() {
            subcomp.destroy();
        }
        self.state.compositor.take();
        if let Ok(mut eq) = self.event_queue.try_borrow_mut() {
            eq.take();
        }

        let _ = self.conn.flush();
    }
}

impl Drop for WaylandSubsurfaceHost {
    fn drop(&mut self) {
        self.teardown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_disable_flag_parses_truthy_and_falsy_values() {
        assert!(parse_wayland_disable_flag(Some("1")));
        assert!(parse_wayland_disable_flag(Some("true")));
        assert!(parse_wayland_disable_flag(Some("TRUE")));
        assert!(parse_wayland_disable_flag(Some(" yes ")));
        assert!(!parse_wayland_disable_flag(None));
        assert!(!parse_wayland_disable_flag(Some("")));
        assert!(!parse_wayland_disable_flag(Some("0")));
        assert!(!parse_wayland_disable_flag(Some("false")));
    }

    #[test]
    fn effective_scale_prefers_fractional_120_when_viewport_active() {
        // Niri 1.25x fractional scale = 150/120 while GTK3 reports integer scale 2.
        assert!((compute_effective_scale(Some(150), true, 2.0) - 1.25).abs() < 1e-9);
        assert!((compute_effective_scale(Some(180), true, 2.0) - 1.5).abs() < 1e-9);
        assert!((compute_effective_scale(Some(210), true, 2.0) - 1.75).abs() < 1e-9);
        assert!((compute_effective_scale(Some(120), true, 1.0) - 1.0).abs() < 1e-9);
        assert!((compute_effective_scale(Some(240), true, 2.0) - 2.0).abs() < 1e-9);

        // Without wp_viewporter, fractional scale cannot be used -> falls back to GTK integer scale.
        assert!((compute_effective_scale(Some(150), false, 2.0) - 2.0).abs() < 1e-9);
        // Without preferred_scale yet -> falls back to GTK integer scale.
        assert!((compute_effective_scale(None, true, 2.0) - 2.0).abs() < 1e-9);
        // Zero / non-finite guard -> 1.0.
        assert!((compute_effective_scale(Some(0), true, 0.0) - 1.0).abs() < 1e-9);
        assert!((compute_effective_scale(None, false, f64::NAN) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn wayland_buffer_size_matches_fractional_rounding_and_integer_fallback_invariants() {
        // 2560x1600 display @ 1.25x (150/120): logical 2048x1280 -> exact 2560x1600.
        assert_eq!(
            compute_wayland_buffer_size(2048, 1280, Some(150), true, 2),
            (2560, 1600)
        );
        // Odd logical size @ 1.25x: (2032 * 150 + 60) / 120 = 2540, (1230 * 150 + 60) / 120 = 1538.
        assert_eq!(
            compute_wayland_buffer_size(2032, 1230, Some(150), true, 2),
            (2540, 1538)
        );
        // Halfway rounding away from zero: (1 * 180 + 60) / 120 = 2 (1.5 -> 2).
        assert_eq!(compute_wayland_buffer_size(1, 3, Some(180), true, 2), (2, 5));

        // Without wp_viewporter, dims MUST be exact multiples of gtk_scale (no invalid_size error).
        for scale in [1, 2, 3] {
            let (bw, bh) = compute_wayland_buffer_size(1279, 719, Some(150), false, scale);
            assert_eq!(bw % (scale as u32), 0);
            assert_eq!(bh % (scale as u32), 0);
            assert_eq!((bw, bh), (1279 * scale as u32, 719 * scale as u32));
        }

        // Zero or negative logical dims never produce 0-sized Vulkan swapchain buffers.
        assert_eq!(compute_wayland_buffer_size(0, -10, Some(150), true, 2), (1, 1));
        assert_eq!(compute_wayland_buffer_size(0, 0, None, false, 2), (2, 2));
    }

    #[test]
    fn physical_stage_viewport_and_inward_cutout_have_zero_transparent_seam() {
        // Test across common Wayland fractional and integer scales.
        for (scale_120, alloc_w, alloc_h) in [
            (120u32, 1920i32, 1080i32), // 1.00x
            (150, 2032, 1230),          // 1.25x (Niri 2560x1600)
            (160, 1920, 1080),          // 1.333x
            (180, 1707, 1067),          // 1.50x
            (210, 1463, 914),           // 1.75x
            (240, 1280, 800),           // 2.00x
        ] {
            let scale = f64::from(scale_120) / 120.0;
            let (buf_w, buf_h) = compute_wayland_buffer_size(alloc_w, alloc_h, Some(scale_120), true, 2);

            let logical_stage = (0.0, 36.0, (alloc_w - 358) as f64, (alloc_h - 36) as f64);
            let [px, py, pw, ph] =
                compute_wayland_physical_stage_rect(logical_stage, scale, buf_w, buf_h);

            assert!(px + pw <= buf_w);
            assert!(py + ph <= buf_h);
            assert!(pw >= 1 && ph >= 1);

            // Convert back to logical cutout via `from_physical_and_dpr` + inward snap.
            let (cx, cy, cw, ch) = snap_wayland_cutout_logical(
                px as f64 / scale,
                py as f64 / scale,
                pw as f64 / scale,
                ph as f64 / scale,
            )
            .unwrap();

            // Every physical pixel inside Cairo's cleared hole [cx*s, (cx+cw)*s] MUST lie
            // inside Vulkan's painted rect [px, px+pw] -> zero transparent 1px seam!
            assert!(cx * scale >= (px as f64) - 1e-6);
            assert!(cy * scale >= (py as f64) - 1e-6);
            assert!((cx + cw) * scale <= ((px + pw) as f64) + 1e-6);
            assert!((cy + ch) * scale <= ((py + ph) as f64) + 1e-6);
        }
    }

    #[test]
    fn wayland_subsurface_gsource_shares_gdk_default_priority_to_prevent_pointer_starvation() {
        assert_eq!(
            WAYLAND_SUBSURFACE_GSOURCE_PRIORITY,
            gtk::glib::ffi::G_PRIORITY_DEFAULT,
            "G_PRIORITY_DEFAULT + 1 starves wl_callback.done whenever high-rate wl_pointer.motion keeps GDK's priority-0 source ready"
        );
    }
}
