use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::sync::mpsc::channel;
use std::sync::mpsc::Sender;

#[cfg(unix)]
use crate::net::admission;
use crate::net::NetEvent;

pub(super) struct GamePort {
    listener: TcpListener,
    #[cfg(unix)]
    inherited: bool,
}

#[cfg(unix)]
impl GamePort {
    pub(super) fn open(bind: SocketAddr) -> io::Result<Self> {
        let kept = handover::inherited(bind);
        let inherited = kept.is_some();
        let listener = kept.map_or_else(|| TcpListener::bind(bind), Ok)?;
        listener.set_nonblocking(true)?;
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
            handover::wait_for_arrival(&self.listener);
            if !self.world_has_a_turn(events) {
                std::thread::sleep(RETRY);
                continue;
            }
            loop {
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

    fn world_has_a_turn(&self, events: &Sender<NetEvent>) -> bool {
        let (reply, turn) = channel();
        !admission::between_rounds(self.inherited)
            && events.send(NetEvent::Turn(reply)).is_ok()
            && turn.recv().is_ok()
            && !admission::between_rounds(self.inherited)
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
    use std::mem::ManuallyDrop;
    use std::net::{SocketAddr, TcpListener};
    use std::os::fd::{AsRawFd, FromRawFd, RawFd};
    use std::process::Command;
    use std::sync::OnceLock;

    const INHERITED: &str = "DMRUN_INHERITED_NATIVE_LISTENER";
    const REBOOT_BACKLOG: i32 = 1024;
    static LISTENER: OnceLock<RawFd> = OnceLock::new();

    /// DreamSeeker tries to reconnect only once, so the port has to stay open.
    pub(crate) fn prepare(command: &mut Command) {
        let Some(&fd) = LISTENER.get() else { return };
        // SAFETY: the accept thread owns this listener until the process ends.
        let kept = unsafe {
            libc::listen(fd, REBOOT_BACKLOG) == 0 && libc::fcntl(fd, libc::F_SETFD, 0) == 0
        };
        if kept {
            command.env(INHERITED, fd.to_string());
        }
    }

    pub(super) fn inherited(bind: SocketAddr) -> Option<TcpListener> {
        let fd: RawFd = std::env::var(INHERITED).ok()?.parse().ok()?;
        // SAFETY: only queries the descriptor, a closed one returns -1.
        if fd < 0 || unsafe { libc::fcntl(fd, libc::F_GETFD) } == -1 {
            return None;
        }
        // SAFETY: the descriptor is open, and is not closed unless it is our listener.
        let listener = ManuallyDrop::new(unsafe { TcpListener::from_raw_fd(fd) });
        if listener.local_addr().ok()? != bind {
            return None;
        }
        // SAFETY: as above.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        Some(ManuallyDrop::into_inner(listener))
    }

    pub(super) fn remember(listener: &TcpListener) {
        let _ = LISTENER.set(listener.as_raw_fd());
    }

    pub(super) fn wait_for_arrival(listener: &TcpListener) {
        let mut fd = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd for a listener borrowed for the whole call.
        unsafe { libc::poll(&mut fd, 1, -1) };
    }
}
