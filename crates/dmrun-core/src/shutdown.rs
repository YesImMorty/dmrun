//! The signal handler only requests shutdown or reload scans. The world thread owns cleanup.
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static REQUESTED: AtomicBool = AtomicBool::new(false);
pub static SCAN_SIGNAL: AtomicBool = AtomicBool::new(false);
pub static ARM_SIGNAL: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
pub fn install() -> io::Result<()> {
    extern "C" fn request(signal: libc::c_int) {
        match signal {
            libc::SIGUSR1 => &SCAN_SIGNAL,
            libc::SIGUSR2 => &ARM_SIGNAL,
            _ => &REQUESTED,
        }
        .store(true, Ordering::Relaxed);
    }

    // sigaction takes a fully initialized action. The handler only stores to
    // a lock-free atomic and never enters the VM or performs I/O.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = request as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        if libc::sigemptyset(&mut action.sa_mask) != 0 {
            return Err(io::Error::last_os_error());
        }
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGUSR1, libc::SIGUSR2] {
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub fn install() -> io::Result<()> {
    Ok(())
}

pub fn requested() -> bool {
    REQUESTED.load(Ordering::Relaxed)
}

pub fn sleep_until(deadline: Instant) {
    // In a slow-tick world the next tick may be several seconds away.
    while !requested() {
        let Some(rest) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let chunk = rest.min(Duration::from_millis(100));
        #[cfg(windows)]
        {
            const TAIL: Duration = Duration::from_micros(250);
            if rest <= TAIL {
                std::hint::spin_loop();
            } else {
                windows::sleep(chunk - TAIL);
            }
        }
        #[cfg(not(windows))]
        std::thread::sleep(chunk);
    }
}

#[cfg(windows)]
pub fn request() {
    REQUESTED.store(true, Ordering::Relaxed);
}

#[cfg(windows)]
pub use windows::install;

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::ptr::null;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
        fn CreateWaitableTimerExW(
            attrs: *const (),
            name: *const u16,
            flags: u32,
            access: u32,
        ) -> RawHandle;
        fn SetWaitableTimer(
            timer: RawHandle,
            due: *const i64,
            period: i32,
            callback: Option<unsafe extern "system" fn(*mut std::ffi::c_void, u32, u32)>,
            arg: *mut std::ffi::c_void,
            resume: i32,
        ) -> i32;
        fn WaitForSingleObject(handle: RawHandle, millis: u32) -> u32;
    }
    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
        fn timeEndPeriod(ms: u32) -> u32;
    }

    extern "system" fn control(event: u32) -> i32 {
        match event {
            0 | 1 | 2 => {
                request();
                // Windows terminates the process when the close handler returns.
                // Let the world thread finish (normal process exit ends this wait).
                if event == 2 {
                    std::thread::sleep(Duration::from_secs(4));
                }
                1
            }
            _ => 0,
        }
    }

    pub fn install() -> io::Result<()> {
        // SAFETY: the callback is static and uses the system ABI.
        if unsafe { SetConsoleCtrlHandler(control, 1) } == 0 {
            let err = io::Error::last_os_error();
            // A service or CREATE_NO_WINDOW child may have no console. Studio
            // delivers its shutdown request over the inherited control pipe.
            if err.raw_os_error() != Some(6) {
                // ERROR_INVALID_HANDLE
                return Err(err);
            }
        }
        Ok(())
    }

    struct Period;
    impl Drop for Period {
        fn drop(&mut self) {
            // SAFETY: constructed only for a matching successful request.
            unsafe {
                timeEndPeriod(1);
            }
        }
    }

    thread_local! {
        static TIMER: Option<OwnedHandle> = {
            const HIGH_RESOLUTION: u32 = 0x2;
            // SAFETY: unnamed auto-reset timer with SYNCHRONIZE | TIMER_MODIFY_STATE.
            unsafe {
                let h = CreateWaitableTimerExW(null(), null(), HIGH_RESOLUTION, 0x100002);
                (!h.is_null()).then(|| OwnedHandle::from_raw_handle(h))
            }
        };
        // Keep the period for this worker's lifetime on older Windows.
        static PERIOD: Option<Period> = (unsafe { timeBeginPeriod(1) } == 0).then(|| Period);
    }

    pub(super) fn sleep(duration: Duration) {
        let waited = TIMER.with(|timer| {
            let Some(timer) = timer else { return false };
            let handle = timer.as_raw_handle();
            // Negative relative time in 100 ns units. Never pass absolute zero.
            let due = -(duration.as_nanos().div_ceil(100) as i64);
            // SAFETY: this thread owns the handle and the API copies due.
            unsafe {
                SetWaitableTimer(handle, &due, 0, None, std::ptr::null_mut(), 0) != 0
                    && WaitForSingleObject(handle, 150) == 0
            }
        });
        if !waited {
            PERIOD.with(|_| std::thread::sleep(duration));
        }
    }
}
