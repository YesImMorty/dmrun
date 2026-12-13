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

#[cfg(not(unix))]
pub fn install() -> io::Result<()> {
    Ok(())
}

pub fn requested() -> bool {
    REQUESTED.load(Ordering::Relaxed)
}

pub fn sleep_until(deadline: Instant) {
    // In a slow-tick world the next tick may be several seconds away.
    #[cfg(unix)]
    const MAX_SLEEP: Duration = Duration::from_millis(100);
    #[cfg(not(unix))]
    const MAX_SLEEP: Duration = Duration::MAX;
    while !requested() {
        let Some(rest) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if rest <= MAX_SLEEP {
            std::thread::sleep(rest);
            break;
        }
        std::thread::sleep(MAX_SLEEP);
    }
}
