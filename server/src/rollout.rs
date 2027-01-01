//! Cooperative, opt-in supervision. The world thread is the only thread allowed
//! to close admission. A disconnect, stale sample or rejected write never
//! becomes permission to stop a running world.
use crate::{metrics, net::admission};
use dmrun_core::deployment::{
    join_world, Operation, Request, WorkspaceLock, PROTOCOL, WORLD_LEASE, WORLD_TICKET,
};
use serde_json::{json, Value};
use std::cell::Cell;
use std::io::{self, BufRead, Read};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

struct State {
    epoch: u64,
    hold: Option<u64>,
    control_socket: bool,
    /// Armed deployment plan waiting for the next natural `world.Reboot()` round swap.
    round_end_plan: Mutex<Option<u64>>,
    // Echo the sampled tick alongside the result. Two opens for the same
    // plan/epoch can otherwise mistake an old refusal for the new response.
    last: Mutex<(u64, u64, &'static str)>,
}

static STATE: OnceLock<State> = OnceLock::new();
static STUDIO_LOGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HANDOFF_WORKSPACE: OnceLock<Arc<WorkspaceLock>> = OnceLock::new();
#[cfg(unix)]
static ACTIVE_SOCKET_WRITER: Mutex<Option<(u64, std::os::unix::net::UnixStream)>> = Mutex::new(None);
#[cfg(unix)]
static NEXT_SOCKET_CONN_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Studio and the role launcher replace binaries by verified handover.
/// A natural reboot must stay on the running Linux image even if the
/// original pathname has since been removed or atomically replaced.
#[cfg(target_os = "linux")]
pub(crate) fn managed() -> bool {
    STATE.get().is_some()
}

/// True when Studio has explicitly armed a verified round-end upgrade handoff
/// for this managed world. Allows `standby` to skip in-process warm swap and
/// `reboot()` to exit cleanly with `DRAINED` at the natural round boundary.
pub(crate) fn round_end_drain_armed() -> bool {
    STATE
        .get()
        .and_then(|s| *s.round_end_plan.lock().unwrap())
        .is_some()
}

pub(crate) fn studio_logs() -> bool {
    STUDIO_LOGS.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(unix)]
fn send_control_event(line: &str) {
    use std::io::Write;
    let mut guard = ACTIVE_SOCKET_WRITER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, stream)) = guard.as_mut() {
        let _ = stream.write_all(line.as_bytes());
        let _ = stream.flush();
    }
}

/// Notify any re-adopted Studio controller over the authenticated Unix control
/// socket right before exiting `DRAINED` at a natural `world.Reboot()` boundary.
pub(crate) fn notify_draining_round_end() {
    #[cfg(unix)]
    if let Some(state) = STATE.get() {
        if let Some(plan) = *state.round_end_plan.lock().unwrap() {
            send_control_event(&format!("drained {} {}\n", state.epoch, plan));
        }
    }
}

#[cfg(unix)]
fn notify_draining(epoch: u64, plan: u64) {
    send_control_event(&format!("drained {epoch} {plan}\n"));
}

#[cfg(not(unix))]
fn notify_draining(_epoch: u64, _plan: u64) {}

pub(crate) struct Channel {
    requests: mpsc::Receiver<Request>,
    orphan: OrphanPolicy,
    orphan_idle: Cell<Option<(u64, Instant)>>,
    socket_path: Option<PathBuf>,
}

impl Drop for Channel {
    fn drop(&mut self) {
        if let Some(path) = self.socket_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OrphanPolicy { Unmanaged, Serve, Drain }

pub(crate) fn acquire_world_lease() -> anyhow::Result<Option<(std::fs::File, Arc<WorkspaceLock>)>> {
    let Some(path) = std::env::var_os(WORLD_LEASE) else { return Ok(None) };
    anyhow::ensure!(std::env::var("DMRUN_DEPLOY_CHANNEL").as_deref() == Ok(PROTOCOL),
        "missing Studio control channel");
    let lease = join_world(std::path::Path::new(&path), &std::env::var(WORLD_TICKET)?)?;
    STUDIO_LOGS.store(true, std::sync::atomic::Ordering::Relaxed);
    let workspace = Arc::new(dmrun_core::deployment::inherit_workspace(&std::env::current_dir()?)?);
    let _ = HANDOFF_WORKSPACE.set(Arc::clone(&workspace));
    Ok(Some((lease, workspace)))
}

#[cfg(unix)]
fn verify_peer_same_uid(stream: &std::os::unix::net::UnixStream) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        rc == 0 && cred.uid == unsafe { libc::geteuid() }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = stream;
        true
    }
}

#[cfg(unix)]
struct ActiveSocketGuard<'a> {
    slot: &'a Mutex<Option<(u64, std::os::unix::net::UnixStream)>>,
    conn_id: u64,
}

#[cfg(unix)]
impl Drop for ActiveSocketGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|(id, _)| *id == self.conn_id) {
            *guard = None;
        }
    }
}

#[cfg(unix)]
fn handle_control_client(
    stream: std::os::unix::net::UnixStream,
    ticket: &str,
    tx: &mpsc::SyncSender<Request>,
    workspace: Option<&Arc<WorkspaceLock>>,
) {
    handle_control_client_with_events(stream, ticket, tx, workspace, Some(&ACTIVE_SOCKET_WRITER));
}

#[cfg(unix)]
fn handle_control_client_with_events(
    stream: std::os::unix::net::UnixStream,
    ticket: &str,
    tx: &mpsc::SyncSender<Request>,
    workspace: Option<&Arc<WorkspaceLock>>,
    active_writer: Option<&Mutex<Option<(u64, std::os::unix::net::UnixStream)>>>,
) {
    use dmrun_core::deployment::{constant_time_eq, DEPLOY_SOCKET_AUTH_PREFIX};
    use std::io::{BufReader, Write};

    if !verify_peer_same_uid(&stream) {
        return;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(mut writer) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    let mut auth_line = String::new();
    if reader.by_ref().take(128).read_line(&mut auth_line).is_err() || !auth_line.ends_with('\n') {
        return;
    }
    let Some(supplied) = auth_line
        .trim_end_matches(['\r', '\n'])
        .strip_prefix(DEPLOY_SOCKET_AUTH_PREFIX)
    else {
        let _ = writer.write_all(b"err unauthorized\n");
        return;
    };
    if !constant_time_eq(supplied.as_bytes(), ticket.as_bytes()) {
        let _ = writer.write_all(b"err unauthorized\n");
        return;
    }
    if writer.write_all(b"ok\n").is_err() || writer.flush().is_err() {
        return;
    }
    let _ = reader.get_ref().set_read_timeout(None);

    let _active_guard = active_writer.and_then(|slot| {
        let conn_id = NEXT_SOCKET_CONN_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let event_writer = writer.try_clone().ok()?;
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((conn_id, event_writer));
        Some(ActiveSocketGuard { slot, conn_id })
    });

    loop {
        let mut line = String::new();
        match reader.by_ref().take(256).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if !line.ends_with('\n') => break,
            Ok(_) => {}
        }
        match line.as_str() {
            "ping\n" => {
                let _lock = active_writer.map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()));
                if writer.write_all(b"pong\n").is_err() || writer.flush().is_err() {
                    break;
                }
            }
            "adopt\n" => {
                // Serialize against concurrent send_control_event() writes so an
                // async event line can never interleave between the header line
                // and the SCM_RIGHTS workspace lock payload.
                let _lock = active_writer.map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()));
                if let Some(ws) = workspace {
                    if writer.write_all(b"workspace\n").is_err() || writer.flush().is_err() {
                        break;
                    }
                    if ws.send_over_unix(&writer).is_err() {
                        break;
                    }
                } else if writer.write_all(b"no_workspace\n").is_err() || writer.flush().is_err() {
                    break;
                }
            }
            "stop\n" => {
                let _lock = active_writer.map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()));
                let _ = writer.write_all(b"stopping\n");
                let _ = writer.flush();
                crate::shutdown::request();
                break;
            }
            _ => {
                if let Some(request) = Request::parse(&line) {
                    if tx.send(request).is_err() {
                        break;
                    }
                    let _lock = active_writer.map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()));
                    let _ = writer.write_all(b"accepted\n");
                    let _ = writer.flush();
                }
            }
        }
    }
}

#[cfg(unix)]
fn start_control_socket(
    tx: mpsc::SyncSender<Request>,
) -> Option<PathBuf> {
    use dmrun_core::deployment::DEPLOY_SOCKET;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let raw_path = std::env::var_os(DEPLOY_SOCKET).filter(|v| !v.is_empty())?;
    let ticket = std::env::var(WORLD_TICKET).ok().filter(|t| t.len() == 32)?;
    let socket_path = PathBuf::from(raw_path);
    let _ = std::fs::remove_file(&socket_path);
    let listener = match UnixListener::bind(&socket_path) {
        Ok(l) => l,
        Err(err) => {
            eprintln!(
                "[deploy] failed to bind control socket {}: {err}",
                socket_path.display()
            );
            return None;
        }
    };
    let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
    let workspace = HANDOFF_WORKSPACE.get().cloned();
    if let Err(err) = std::thread::Builder::new()
        .name("dmrun-deploy-sock".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                match incoming {
                    Ok(stream) => handle_control_client(stream, &ticket, &tx, workspace.as_ref()),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        })
    {
        eprintln!("[deploy] failed to spawn control socket listener thread: {err}");
        let _ = std::fs::remove_file(&socket_path);
        return None;
    }
    Some(socket_path)
}

pub(crate) fn configure() -> anyhow::Result<Option<Channel>> {
    // These directives have meaning only for the inherited process pipe or
    // Studio-authenticated Unix control socket. Do not read them from DM configs.
    let hold = std::env::var("DMRUN_DEPLOY_HOLD").ok();
    if std::env::var("DMRUN_DEPLOY_CHANNEL").as_deref() != Ok(PROTOCOL) {
        anyhow::ensure!(hold.is_none(), "unrecognized deployment channel for held candidate");
        return Ok(None);
    }
    let hold = hold.map(|v| v.parse::<u64>()).transpose()?;
    anyhow::ensure!(hold != Some(0), "invalid deployment plan");
    if hold.is_some() {
        admission::hold();
    }
    let (tx, requests) = mpsc::sync_channel(1);
    #[cfg(unix)]
    let socket_path = start_control_socket(tx.clone());
    #[cfg(not(unix))]
    let socket_path: Option<PathBuf> = None;
    let control_socket = socket_path.is_some();

    STATE.set(State {
        // The epoch is public. Authority is possession of the parent's pipe or
        // the authenticated Unix control socket. Stay inside exact JSON int range.
        epoch: (rand::random::<u64>() >> 12).max(1),
        hold,
        control_socket,
        round_end_plan: Mutex::new(None),
        last: Mutex::new((0, 0, "")),
    }).map_err(|_| anyhow::anyhow!("deployment channel already initialized"))?;
    std::thread::Builder::new().name("dmrun-deploy".into()).spawn(move || {
        let mut stdin = io::stdin().lock();
        loop {
            let mut line = String::new();
            if stdin.by_ref().take(256).read_line(&mut line).is_err() || !line.ends_with('\n') {
                // A held candidate is never handed off across Studio restarts; if its
                // launching pipe closes before admission opens, shut down cleanly so
                // it cannot linger orphaned.
                if control_socket && admission::snapshot().2 {
                    crate::shutdown::request();
                }
                break;
            }
            #[cfg(windows)]
            if line == "stop\n" && studio_logs() {
                crate::shutdown::request();
                break;
            }
            if let Some(request) = Request::parse(&line) {
                if tx.send(request).is_err() { break; }
            }
        }
    })?;
    let orphan = if !studio_logs() {
        OrphanPolicy::Unmanaged
    } else if std::env::var("DMRUN_STUDIO_ORPHAN_POLICY").as_deref() == Ok("drain") {
        OrphanPolicy::Drain
    } else {
        OrphanPolicy::Serve
    };
    Ok(Some(Channel {
        requests,
        orphan,
        orphan_idle: Cell::new(None),
        socket_path,
    }))
}

pub(crate) fn status() -> Option<Value> {
    let state = STATE.get()?;
    let (serial, idle, verifying) = admission::snapshot();
    let (plan, result_tick, result) = *state.last.lock().unwrap();
    let round_end_plan = *state.round_end_plan.lock().unwrap();
    Some(json!({
        "protocol": PROTOCOL, "epoch": state.epoch, "serial": serial,
        "idle": idle, "holding": verifying, "plan": plan, "result_tick": result_tick, "result": result,
        "round_end_plan": round_end_plan,
        "control_socket": state.control_socket,
        "save_warnings": metrics::global().binary_savefile_warnings(),
        "runtime_errors": metrics::global().runtime_errors(),
        "vm_defects": metrics::global().vm_defects(),
        "round": metrics::global().round.summary(),
    }))
}

impl Channel {
    /// Called after processing the input slice and finishing a world tick.
    pub(crate) fn poll(
        &self, tick: u64, busy: bool, flush: impl FnOnce() -> bool,
    ) -> Option<u64> {
        let request = match self.requests.try_recv() {
            Ok(request) => request,
            Err(mpsc::TryRecvError::Disconnected) if self.orphan != OrphanPolicy::Unmanaged => {
                // An orphan keeps serving until the same in-world fence as a
                // planned drain succeeds. Never trust or signal a stored PID.
                let (serial, idle, held) = admission::snapshot();
                // A still-held candidate has never admitted a player and can
                // no longer open without its controller's private pipe.
                if !held && self.orphan == OrphanPolicy::Serve { return None; }
                if busy || !idle || metrics::global().binary_savefile_warnings() > 0 {
                    self.orphan_idle.set(None);
                    return None;
                }
                let Some((_, since)) = self.orphan_idle.get().filter(|(s, _)| *s == serial) else {
                    self.orphan_idle.set(Some((serial, Instant::now())));
                    return None;
                };
                if since.elapsed() < Duration::from_secs(120) { return None; }
                self.orphan_idle.set(None);
                if flush() && (held || admission::close_if_idle(serial)) {
                    return Some(0);
                }
                return None;
            }
            Err(_) => return None,
        };
        let state = STATE.get()?;
        let (serial, idle, verifying) = admission::snapshot();
        let fresh = || request.fresh(state.epoch, tick) && !crate::shutdown::requested();
        let result = match request.operation {
            Operation::RoundEndDrain => {
                if !fresh() {
                    "expired"
                } else if verifying {
                    "wrong_plan"
                } else if metrics::global().binary_savefile_warnings() > 0 {
                    "volatile_saves"
                } else {
                    *state.round_end_plan.lock().unwrap() = Some(request.plan);
                    "armed_round_end"
                }
            }
            Operation::CancelRoundEnd => {
                if !fresh() {
                    "expired"
                } else {
                    let mut slot = state.round_end_plan.lock().unwrap();
                    if *slot == Some(request.plan) {
                        *slot = None;
                    }
                    "cancelled_round_end"
                }
            }
            _ if !fresh() => "expired",
            _ if busy || !idle || serial != request.serial => "busy",
            _ if metrics::global().binary_savefile_warnings() > 0 => "volatile_saves",
            Operation::Open if verifying && state.hold == Some(request.plan) => {
                if metrics::global().runtime_errors() > 0 || metrics::global().vm_defects() > 0 {
                    "startup_errors"
                } else if !flush() {
                    "flush_failed"
                } else if fresh() && admission::open(serial) {
                    "opened"
                } else {
                    "expired"
                }
            }
            Operation::Drain if !verifying => {
                if !flush() {
                    "flush_failed"
                } else if fresh() && admission::close_if_idle(serial) {
                    "drained"
                } else {
                    "changed"
                }
            }
            _ => "wrong_plan",
        };
        *state.last.lock().unwrap() = (request.plan, request.tick, result);
        eprintln!("[deploy] plan={} result={result}", request.plan);
        if result == "drained" {
            notify_draining(state.epoch, request.plan);
            Some(request.plan)
        } else {
            None
        }
    }
}

#[cfg(all(test, unix))]
mod socket_tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    /// Read a single `\n`-terminated line directly from the `UnixStream` without
    /// buffering ahead into any following `SCM_RIGHTS` / `recv_over_unix` payload.
    fn read_line_exact(stream: &mut UnixStream) -> io::Result<String> {
        let mut buf = Vec::with_capacity(64);
        let mut byte = [0u8; 1];
        loop {
            stream.read_exact(&mut byte)?;
            buf.push(byte[0]);
            if byte[0] == b'\n' || buf.len() >= 256 {
                break;
            }
        }
        String::from_utf8(buf).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    #[test]
    fn control_socket_authenticates_forwards_requests_and_transfers_workspace_lock() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(dmrun_core::deployment::lock_workspace(dir.path()).unwrap());
        let ticket = "0123456789abcdef0123456789abcdef";
        let (tx, rx) = mpsc::sync_channel(4);

        // Wrong ticket is rejected immediately without binding process-global state.
        {
            let (s_srv, mut s_cli) = UnixStream::pair().unwrap();
            s_cli.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            s_cli.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            let tx_bad = tx.clone();
            let ws_bad = Arc::clone(&ws);
            let h = std::thread::spawn(move || {
                handle_control_client_with_events(s_srv, ticket, &tx_bad, Some(&ws_bad), None);
            });
            s_cli.write_all(b"auth wrong-ticket\n").unwrap();
            let reply = read_line_exact(&mut s_cli).unwrap();
            assert!(reply.starts_with("err"), "got {reply:?}");
            h.join().unwrap();
        }

        // Valid ticket supports ping, SCM_RIGHTS adopt, and Request forwarding,
        // using an isolated active-writer slot so parallel tests calling
        // send_control_event() cannot interleave into this stream.
        let (s_srv, mut s_cli) = UnixStream::pair().unwrap();
        s_cli.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s_cli.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        let ws_srv = Arc::clone(&ws);
        let active_slot = Arc::new(Mutex::new(None));
        let active_srv = Arc::clone(&active_slot);
        let h = std::thread::spawn(move || {
            handle_control_client_with_events(
                s_srv,
                ticket,
                &tx,
                Some(&ws_srv),
                Some(&active_srv),
            );
        });

        s_cli.write_all(format!("auth {ticket}\n").as_bytes()).unwrap();
        assert_eq!(read_line_exact(&mut s_cli).unwrap(), "ok\n");

        // Process-global send_control_event must not disturb this isolated client.
        send_control_event("drained 99 99\n");

        s_cli.write_all(b"ping\n").unwrap();
        assert_eq!(read_line_exact(&mut s_cli).unwrap(), "pong\n");
        // Processing "ping" happens strictly after _active_guard installs into active_slot.
        assert!(active_slot.lock().unwrap().is_some());

        s_cli.write_all(b"adopt\n").unwrap();
        assert_eq!(read_line_exact(&mut s_cli).unwrap(), "workspace\n");
        let adopted = WorkspaceLock::recv_over_unix(&s_cli, dir.path()).unwrap();
        adopted.verify(dir.path()).unwrap();

        let req = Request {
            operation: Operation::RoundEndDrain,
            epoch: 9,
            serial: 3,
            tick: 100,
            plan: 7,
            issued_ms: dmrun_core::deployment::now_ms(),
        };
        s_cli.write_all(req.encode().as_bytes()).unwrap();
        assert_eq!(read_line_exact(&mut s_cli).unwrap(), "accepted\n");
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), req);

        drop(s_cli);
        h.join().unwrap();
        assert!(active_slot.lock().unwrap().is_none());
    }

    #[test]
    fn adopt_does_not_buffer_ahead_into_workspace_lock_payload() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(dmrun_core::deployment::lock_workspace(dir.path()).unwrap());
        let (mut s_srv, mut s_cli) = UnixStream::pair().unwrap();
        s_cli.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s_cli.set_write_timeout(Some(Duration::from_secs(5))).unwrap();

        let (sent_tx, sent_rx) = mpsc::sync_channel(1);
        let ws_srv = Arc::clone(&ws);
        let h = std::thread::spawn(move || {
            s_srv.write_all(b"workspace\n").unwrap();
            s_srv.flush().unwrap();
            ws_srv.send_over_unix(&s_srv).unwrap();
            sent_tx.send(()).unwrap();
        });

        // Wait until BOTH "workspace\n" and the SCM_RIGHTS/marker payload are
        // sitting in the kernel socket buffer before reading the header line.
        sent_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(read_line_exact(&mut s_cli).unwrap(), "workspace\n");
        let adopted = WorkspaceLock::recv_over_unix(&s_cli, dir.path()).unwrap();
        adopted.verify(dir.path()).unwrap();
        h.join().unwrap();
    }
}
