use std::io;
use std::net::TcpListener;
use std::time::Duration;

pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(20);

pub fn http_listener(bind: impl std::net::ToSocketAddrs) -> io::Result<TcpListener> {
    let listener = TcpListener::bind(bind)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;

        // Linux inherits these options on accepted sockets. tiny-http's
        // opaque upgrade halves cannot set timeouts or shut down each other.
        for (option, timeout) in [
            (libc::SO_RCVTIMEO, HANDSHAKE_TIMEOUT),
            (libc::SO_SNDTIMEO, WRITE_TIMEOUT),
        ] {
            let timeout = libc::timeval {
                tv_sec: timeout.as_secs() as _,
                tv_usec: 0,
            };
            // SAFETY: the listener is live and the option points to a timeval.
            let result = unsafe {
                libc::setsockopt(
                    listener.as_raw_fd(),
                    libc::SOL_SOCKET,
                    option,
                    std::ptr::from_ref(&timeout).cast(),
                    std::mem::size_of_val(&timeout) as _,
                )
            };
            if result != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(listener)
}
