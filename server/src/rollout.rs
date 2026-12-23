//! Cooperative, opt-in supervision. The world thread is the only thread allowed
//! to close admission. A disconnect, stale sample or rejected write never
//! becomes permission to stop a running world.
use crate::{metrics, net::admission};
use dmrun_core::deployment::{join_world, Operation, Request, PROTOCOL, WORLD_LEASE, WORLD_TICKET};
use std::cell::Cell;
use std::time::{Duration, Instant};
use serde_json::{json, Value};
use std::io::{self, BufRead, Read};
use std::sync::{mpsc, Mutex, OnceLock};

struct State {
    epoch: u64,
    hold: Option<u64>,
    /// Armed deployment plan waiting for the next natural `world.Reboot()` round swap.
    round_end_plan: Mutex<Option<u64>>,
    // Echo the sampled tick alongside the result. Two opens for the same
    // plan/epoch can otherwise mistake an old refusal for the new response.
    last: Mutex<(u64, u64, &'static str)>,
}

static STATE: OnceLock<State> = OnceLock::new();
static STUDIO_LOGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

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

pub(crate) struct Channel {
    requests: mpsc::Receiver<Request>,
    orphan: OrphanPolicy,
    orphan_idle: Cell<Option<(u64, Instant)>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OrphanPolicy { Unmanaged, Serve, Drain }

pub(crate) fn acquire_world_lease() -> anyhow::Result<Option<(std::fs::File, dmrun_core::deployment::WorkspaceLock)>> {
    let Some(path) = std::env::var_os(WORLD_LEASE) else { return Ok(None) };
    anyhow::ensure!(std::env::var("DMRUN_DEPLOY_CHANNEL").as_deref() == Ok(PROTOCOL),
        "missing Studio control channel");
    let lease = join_world(std::path::Path::new(&path), &std::env::var(WORLD_TICKET)?)?;
    STUDIO_LOGS.store(true, std::sync::atomic::Ordering::Relaxed);
    let workspace = dmrun_core::deployment::inherit_workspace(&std::env::current_dir()?)?;
    Ok(Some((lease, workspace)))
}

pub(crate) fn configure() -> anyhow::Result<Option<Channel>> {
    // These directives have meaning only for the inherited process pipe.
    // Do not read them from a DM project or its config overrides.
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
    STATE.set(State {
        // The epoch is public. Authority is possession of the parent's pipe.
        // Stay inside the exact JSON integer range for the browser console.
        epoch: (rand::random::<u64>() >> 12).max(1),
        hold,
        round_end_plan: Mutex::new(None),
        last: Mutex::new((0, 0, "")),
    }).map_err(|_| anyhow::anyhow!("deployment channel already initialized"))?;
    std::thread::Builder::new().name("dmrun-deploy".into()).spawn(move || {
        let mut stdin = io::stdin().lock();
        loop {
            let mut line = String::new();
            if stdin.by_ref().take(256).read_line(&mut line).is_err() || !line.ends_with('\n') {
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
    Ok(Some(Channel { requests, orphan,
        orphan_idle: Cell::new(None) }))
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
        "save_warnings": metrics::global().binary_savefile_warnings(),
        "runtime_errors": metrics::global().runtime_errors(),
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
                if metrics::global().runtime_errors() > 0 {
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
        (result == "drained").then_some(request.plan)
    }
}
