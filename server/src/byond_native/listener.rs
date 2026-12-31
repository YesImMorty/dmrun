use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::sync::mpsc::channel;
use std::sync::mpsc::Sender;

#[cfg(unix)]
use crate::net::admission::{self, NativeAcceptGate};
use crate::net::NetEvent;

pub(super) struct GamePort {
    listener: TcpListener,
    #[cfg(unix)]
    inherited: bool,
}

#[cfg(unix)]
enum AcceptGate {
    Ready,
    Retry,
    Closed,
}

#[cfg(unix)]
impl GamePort {
    pub(super) fn open(bind: SocketAddr) -> io::Result<Self> {
        let kept = handover::take_inherited(bind);
        let inherited = kept.is_some();
        let listener = kept.map_or_else(|| TcpListener::bind(bind), Ok)?;
        listener.set_nonblocking(true)?;
        handover::configure_backlog(&listener);
        handover::remember(&listener);
        Ok(Self {
            listener,
            inherited,
        })
    }

    /// Like BYOND, takes connections between ticks. One that arrives while the
    /// world shuts down stays in the queue and is answered by the next world.
    pub(super) fn serve(self, events: &Sender<NetEvent>, mut session: impl FnMut(TcpStream)) {
        const RETRY: std::time::Duration = std::time::Duration::from_millis(20);
        loop {
            if !handover::wait_for_arrival(&self.listener) {
                break;
            }
            match self.wait_for_accept_gate(events) {
                AcceptGate::Ready => {}
                AcceptGate::Retry => {
                    std::thread::sleep(RETRY);
                    continue;
                }
                AcceptGate::Closed => break,
            }
            loop {
                if admission::native_accept_gate(self.inherited) == NativeAcceptGate::Wait {
                    break;
                }
                match self.listener.accept() {
                    Ok((stream, _)) if stream.set_nonblocking(false).is_ok() => session(stream),
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        std::thread::sleep(RETRY);
                        break;
                    }
                }
            }
        }
    }

    fn wait_for_accept_gate(&self, events: &Sender<NetEvent>) -> AcceptGate {
        match admission::native_accept_gate(self.inherited) {
            NativeAcceptGate::Wait => return AcceptGate::Retry,
            NativeAcceptGate::RejectNow => return AcceptGate::Ready,
            NativeAcceptGate::OnTurn => {}
        }
        let (reply, turn) = channel();
        if events.send(NetEvent::Turn(reply)).is_err() {
            return AcceptGate::Closed;
        }
        if turn.recv().is_err() {
            return AcceptGate::Retry;
        }
        match admission::native_accept_gate(self.inherited) {
            NativeAcceptGate::Wait => AcceptGate::Retry,
            NativeAcceptGate::OnTurn | NativeAcceptGate::RejectNow => AcceptGate::Ready,
        }
    }
}

#[cfg(not(unix))]
impl GamePort {
    pub(super) fn open(bind: SocketAddr) -> io::Result<Self> {
        TcpListener::bind(bind).map(|listener| Self { listener })
    }

    pub(super) fn serve(self, _events: &Sender<NetEvent>, session: impl FnMut(TcpStream)) {
        self.listener.incoming().flatten().for_each(session);
    }
}

#[cfg(unix)]
pub(crate) mod handover {
    use std::io;
    use std::mem::ManuallyDrop;
    use std::net::{SocketAddr, TcpListener};
    use std::os::fd::{AsRawFd, FromRawFd, RawFd};
    use std::process::Command;
    use std::sync::{Mutex, OnceLock};

    const INHERITED: &str = "DMRUN_INHERITED_NATIVE_LISTENER";
    const REBOOT_BACKLOG: i32 = 1024;
    static LISTENER: OnceLock<RawFd> = OnceLock::new();
    static STASHED: Mutex<Option<TcpListener>> = Mutex::new(None);

    /// Claim any inherited native listener on single-threaded startup before
    /// compiling or running `/world/New()`. Restoring `FD_CLOEXEC` and clearing
    /// the env var immediately ensures child processes spawned during boot
    /// never inherit the open game port.
    pub(crate) fn adopt_on_startup() {
        let raw = std::env::var(INHERITED).ok();
        std::env::remove_var(INHERITED);
        let Some(fd) = raw.and_then(|s| s.parse::<RawFd>().ok()) else {
            return;
        };
        if let Some(listener) = validate_inherited_fd(fd) {
            *STASHED.lock().unwrap() = Some(listener);
        }
    }

    /// Close any inherited native listener that went unused (e.g., if
    /// `byond_native` was disabled in `dmrun.toml` across a reboot, or headless).
    pub(crate) fn drop_unused() {
        let _ = STASHED.lock().unwrap().take();
    }

    fn is_listening_tcp_socket(fd: RawFd) -> bool {
        if fd < 3 {
            return false;
        }
        // SAFETY: only queries descriptor flags; a closed fd returns -1.
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } == -1 {
            return false;
        }
        let mut sock_type: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: valid pointer and length for getsockopt(SO_TYPE).
        let type_ok = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_TYPE,
                (&mut sock_type as *mut libc::c_int).cast(),
                &mut len,
            ) == 0
        };
        if !type_ok || sock_type != libc::SOCK_STREAM {
            return false;
        }
        let mut accepting: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: valid pointer and length for getsockopt(SO_ACCEPTCONN).
        let listen_ok = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_ACCEPTCONN,
                (&mut accepting as *mut libc::c_int).cast(),
                &mut len,
            ) == 0
        };
        listen_ok && accepting != 0
    }

    fn validate_inherited_fd(fd: RawFd) -> Option<TcpListener> {
        if !is_listening_tcp_socket(fd) {
            return None;
        }
        // SAFETY: verified open listening SOCK_STREAM fd >= 3; wrap in
        // ManuallyDrop until local_addr confirms AF_INET/AF_INET6.
        let listener = ManuallyDrop::new(unsafe { TcpListener::from_raw_fd(fd) });
        if listener.local_addr().is_err() {
            return None;
        }
        // SAFETY: verified open fd; restore FD_CLOEXEC immediately.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            return None;
        }
        Some(ManuallyDrop::into_inner(listener))
    }

    pub(super) fn take_inherited(bind: SocketAddr) -> Option<TcpListener> {
        let listener = STASHED.lock().unwrap().take().or_else(|| {
            let fd: RawFd = std::env::var(INHERITED).ok()?.parse().ok()?;
            validate_inherited_fd(fd)
        })?;
        if listener.local_addr().ok() == Some(bind) {
            Some(listener)
        } else {
            // Port or bind address changed across reboot: close the old socket
            // immediately instead of leaving a zombie listener bound.
            drop(listener);
            None
        }
    }

    pub(super) fn configure_backlog(listener: &TcpListener) {
        // Raise backlog upfront so a reconnect storm during `Shutdown()` or a
        // warm-standby swap does not overflow Rust's default 128-entry queue.
        // SAFETY: valid listening socket borrowed for the call.
        let _ = unsafe { libc::listen(listener.as_raw_fd(), REBOOT_BACKLOG) };
    }

    /// DreamSeeker tries to reconnect only once, so the port has to stay open.
    pub(crate) fn prepare(command: &mut Command) {
        command.env_remove(INHERITED);
        let Some(&fd) = LISTENER.get() else { return };
        // SAFETY: the accept thread owns this listener until the process ends.
        let _ = unsafe { libc::listen(fd, REBOOT_BACKLOG) };
        if unsafe { libc::fcntl(fd, libc::F_SETFD, 0) } == 0 {
            command.env(INHERITED, fd.to_string());
        }
    }

    pub(super) fn remember(listener: &TcpListener) {
        let _ = LISTENER.set(listener.as_raw_fd());
    }

    pub(super) fn wait_for_arrival(listener: &TcpListener) -> bool {
        loop {
            let mut fd = libc::pollfd {
                fd: listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd for a listener borrowed for the whole call.
            let rc = unsafe { libc::poll(&mut fd, 1, -1) };
            if rc < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return false;
            }
            if fd.revents & libc::POLLNVAL != 0 {
                return false;
            }
            if fd.revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0 {
                return true;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::net::{TcpStream, UdpSocket};
        use std::os::unix::net::UnixListener;

        #[test]
        fn validate_inherited_fd_rejects_non_listening_and_non_tcp_descriptors() {
            for stdio in [0, 1, 2, -1] {
                assert!(validate_inherited_fd(stdio).is_none());
            }

            let file = tempfile::tempfile().unwrap();
            assert!(validate_inherited_fd(file.as_raw_fd()).is_none());

            let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
            assert!(validate_inherited_fd(udp.as_raw_fd()).is_none());

            let dir = tempfile::tempdir().unwrap();
            let unix = UnixListener::bind(dir.path().join("sock")).unwrap();
            assert!(validate_inherited_fd(unix.as_raw_fd()).is_none());
            // Rejected AF_UNIX socket must NOT have been closed.
            assert_ne!(unsafe { libc::fcntl(unix.as_raw_fd(), libc::F_GETFD) }, -1);

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (accepted, _) = listener.accept().unwrap();
            assert!(validate_inherited_fd(client.as_raw_fd()).is_none());
            assert!(validate_inherited_fd(accepted.as_raw_fd()).is_none());
        }

        #[test]
        fn validate_inherited_fd_restores_cloexec_and_mismatch_closes_old_port() {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            // Duplicate without FD_CLOEXEC to simulate an fd inherited across exec().
            let dup_fd = unsafe { libc::fcntl(listener.as_raw_fd(), libc::F_DUPFD, 3) };
            assert!(dup_fd >= 3);
            assert_eq!(unsafe { libc::fcntl(dup_fd, libc::F_GETFD) } & libc::FD_CLOEXEC, 0);
            drop(listener);

            let adopted = validate_inherited_fd(dup_fd).expect("listening TCP fd must be adopted");
            assert_eq!(adopted.local_addr().unwrap(), addr);
            assert_ne!(
                unsafe { libc::fcntl(adopted.as_raw_fd(), libc::F_GETFD) } & libc::FD_CLOEXEC,
                0,
                "FD_CLOEXEC must be restored immediately upon adoption"
            );

            // Stashing and requesting a different bind address must drop & close the old listener.
            *STASHED.lock().unwrap() = Some(adopted);
            let other_addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
            assert!(take_inherited(other_addr).is_none());
            let rebound = TcpListener::bind(addr)
                .expect("old port must be closed and immediately re-bindable after bind mismatch");
            drop(rebound);
        }
    }
}
