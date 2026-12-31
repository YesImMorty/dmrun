//! Player slots cover the handshake through disconnect on both transports.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{LazyLock, Mutex, OnceLock, RwLock};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

const UNKNOWN: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 0));
static OPTIONS: OnceLock<Options> = OnceLock::new();
static SLOTS: LazyLock<Counts> = LazyLock::new(Default::default);

#[derive(Default)]
struct Options {
    behind_proxy: bool,
    max: usize,
    per_ip: usize,
}

pub(crate) fn configure(args: &[String]) -> anyhow::Result<()> {
    fn limit(args: &[String], flag: &str, default: usize) -> anyhow::Result<usize> {
        let Some(i) = args.iter().position(|s| s == flag) else { return Ok(default) };
        args.get(i + 1).and_then(|s| s.parse().ok()).ok_or_else(|| anyhow::anyhow!("{flag} requires a nonnegative integer"))
    }
    OPTIONS.set(Options {
        behind_proxy: args.iter().any(|s| matches!(s.as_str(), "--behind-proxy" | "--no-localhost-trust"))
            || crate::settings::env_var("DMRUN_BEHIND_PROXY").as_deref() == Ok("1"),
        max: limit(args, "--max-players", 0)?,
        per_ip: limit(args, "--max-conns-per-ip", 32)?,
    }).map_err(|_| anyhow::anyhow!("network admission already configured"))
}

fn options() -> &'static Options { OPTIONS.get_or_init(Options::default) }

pub(super) fn population()->usize {SLOTS.total.load(Relaxed)}
pub(super) fn behind_proxy() -> bool { options().behind_proxy }

pub(crate) fn address(peer: Option<IpAddr>, forwarded: Option<&str>) -> IpAddr {
    resolve(peer, forwarded, options().behind_proxy)
}

fn resolve(peer: Option<IpAddr>, forwarded: Option<&str>, proxy: bool) -> IpAddr {
    let Some(peer) = peer.map(|p| p.to_canonical()) else { return UNKNOWN };
    if !peer.is_loopback() { return peer; }
    if let Some(value) = forwarded {
        // Only the nearest, loopback proxy is trusted. It must overwrite or
        // append the peer it observed. A client controls all earlier entries.
        if let Some(ip) = value.rsplit(',').next().and_then(|p| p.trim().parse::<IpAddr>().ok()) {
            let ip = ip.to_canonical();
            if !proxy || !(ip.is_loopback() || ip.is_unspecified()) { return ip; }
        }
    }
    if proxy { UNKNOWN } else { peer }
}

// Telemetry only. Never identify, authenticate or restore a client by boot ID.
static REJOIN: Mutex<Option<(u64, std::time::Instant)>> = Mutex::new(None);

pub(crate) fn announce_promotion(boot: u64) {
    *REJOIN.lock().unwrap() = Some((boot, std::time::Instant::now()));
}

pub(crate) fn joined_from(boot: u64) {
    if let Some((previous, sent)) = *REJOIN.lock().unwrap() {
        if previous == boot {
            crate::metrics::global().round.warm_return(sent.elapsed());
        }
    }
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeAcceptGate {
    /// Hold queued connections in the kernel backlog until the world can serve them.
    Wait,
    /// Admitting normally; accept once the world reaches an event turn.
    OnTurn,
    /// Fresh startup or deployment hold; accept and close without touching InputQueue.
    RejectNow,
}

/// A fresh server or held deployment turns early clients away; a rebooted or
/// stopping world leaves queued connections for the next world.
#[cfg(unix)]
pub(crate) fn native_accept_gate(rebooted: bool) -> NativeAcceptGate {
    SLOTS.native_accept_gate(rebooted, crate::shutdown::requested())
}

pub(crate) fn swapping() -> bool { SLOTS.phase.load(Relaxed) & SWAPPING != 0 }

const SWAPPING: usize=8;
pub(crate) fn begin_round_swap(){SLOTS.set(SWAPPING,true);}
pub(crate) fn finish_round_swap(){SLOTS.set(SWAPPING,false);}
const STOPPING: usize = 1;
const INITIALIZING: usize = 2;
const VERIFYING: usize = 4;

#[derive(Default)]
struct Counts {
    // Reservations share the gate. Only a lifecycle transition needs exclusive
    // access, so a join cannot race an idle serial check and shutdown.
    gate: RwLock<()>,
    phase: AtomicUsize,
    handshakes: AtomicUsize,
    serial: AtomicU64,
    total: AtomicUsize,
    ips: [Mutex<HashMap<IpAddr, usize>>; 32],
    hasher: foldhash::fast::RandomState,
}

fn increment_below(counter: &AtomicUsize, max: usize) -> bool {
    let mut current = counter.load(Relaxed);
    while max == 0 || current < max {
        match counter.compare_exchange_weak(current, current + 1, Relaxed, Relaxed) {
            Ok(_) => return true,
            Err(observed) => current = observed,
        }
    }
    false
}

impl Counts {
    fn set(&self, flag: usize, enabled: bool) {
        let _gate = self.gate.write().unwrap();
        if enabled { self.phase.fetch_or(flag, Relaxed); }
        else { self.phase.fetch_and(!flag, Relaxed); }
    }

    fn closed_phase(&self) -> Option<&'static str> {
        let state = self.phase.load(Relaxed);
        if state & STOPPING != 0 { Some("shutting_down") }
        else if state & (INITIALIZING|SWAPPING) != 0 { Some("booting") }
        else if state & VERIFYING != 0 { Some("verifying") }
        else { None }
    }

    fn admitting(&self) -> bool { self.phase.load(Relaxed) == 0 }

    #[cfg(unix)]
    fn native_accept_gate(&self, rebooted: bool, shutdown_requested: bool) -> NativeAcceptGate {
        if shutdown_requested {
            return NativeAcceptGate::Wait;
        }
        let phase = self.phase.load(Relaxed);
        let booting = if rebooted { INITIALIZING } else { 0 };
        if phase & (STOPPING | SWAPPING | booting) != 0 {
            NativeAcceptGate::Wait
        } else if phase == 0 {
            NativeAcceptGate::OnTurn
        } else {
            NativeAcceptGate::RejectNow
        }
    }

    fn shard(&self, ip: IpAddr) -> std::sync::MutexGuard<'_, HashMap<IpAddr, usize>> {
        use std::hash::BuildHasher;
        self.ips[self.hasher.hash_one(ip) as usize % self.ips.len()].lock().unwrap()
    }

    fn take(&self, ip: IpAddr, opt: &Options) -> bool {
        let _gate = self.gate.read().unwrap();
        if !self.admitting() { return false; }
        let mut ips = (!ip.is_loopback() && opt.per_ip != 0).then(|| self.shard(ip));
        if ips.as_ref().is_some_and(|m| m.get(&ip).copied().unwrap_or(0) >= opt.per_ip) { return false; }
        if !increment_below(&self.total, opt.max) {
            return false;
        }
        if let Some(ref mut m) = ips { *m.entry(ip).or_default() += 1; }
        self.serial.fetch_add(1, Relaxed);
        true
    }

    fn begin_handshake(&self) -> bool {
        let _gate = self.gate.read().unwrap();
        if !self.admitting() || !increment_below(&self.handshakes, 256) { return false; }
        self.serial.fetch_add(1, Relaxed);
        true
    }

    fn idle(&self) -> bool {
        self.phase.load(Relaxed) & STOPPING == 0 && self.handshakes.load(Relaxed) == 0 && self.total.load(Relaxed) == 0
    }

    fn close_if_idle(&self, serial: u64) -> bool {
        let _gate = self.gate.write().unwrap();
        if !self.idle() || !self.admitting() || serial != self.serial.load(Relaxed) { return false; }
        self.phase.store(STOPPING, Relaxed);
        true
    }

    fn release(&self, ip: IpAddr, opt: &Options) {
        if !ip.is_loopback() && opt.per_ip != 0 {
            let mut ips = self.shard(ip);
            let count = ips.get_mut(&ip).unwrap();
            *count -= 1;
            if *count == 0 { ips.remove(&ip); }
        }
        self.total.fetch_sub(1, Relaxed);
    }
}

pub(crate) struct Slot(IpAddr);
impl Drop for Slot {
    fn drop(&mut self) { SLOTS.release(self.0, options()); }
}

pub(crate) fn reserve(ip: IpAddr) -> Option<Slot> {
    if SLOTS.take(ip, options()) { Some(Slot(ip)) } else { None }
}

/// Covers the gap between accepting a dedicated game socket or HTTP upgrade
/// and knowing the forwarded address, transport kind and player slot.
pub(crate) struct Handshake;
impl Drop for Handshake {
    fn drop(&mut self) { SLOTS.handshakes.fetch_sub(1, Relaxed); }
}

pub(crate) fn handshake() -> Option<Handshake> {
    SLOTS.begin_handshake().then(|| Handshake)
}

pub(crate) fn hold() {
    SLOTS.set(VERIFYING, true);
}

/// Gameplay startup and the supervisor's private hold are independent. Reaching
/// the game's readiness signal must not release a pending deployment.
pub(crate) fn set_initializing(value: bool) {
    SLOTS.set(INITIALIZING, value);
}

/// Listing eligibility follows the lifecycle gates, independent of player capacity.
pub(crate) fn closed_phase() -> Option<&'static str> {
    if crate::shutdown::requested() {
        Some("shutting_down")
    } else {
        SLOTS.closed_phase()
    }
}

pub(crate) fn can_advertise() -> bool {
    closed_phase().is_none()
}

pub(crate) fn verifying() -> bool {
    SLOTS.phase.load(Relaxed) & VERIFYING != 0
}

pub(crate) fn open(serial: u64) -> bool {
    let _gate = SLOTS.gate.write().unwrap();
    if SLOTS.phase.load(Relaxed) != VERIFYING || !SLOTS.idle() || serial != SLOTS.serial.load(Relaxed) { return false; }
    SLOTS.phase.store(0, Relaxed);
    true
}

pub(crate) fn snapshot() -> (u64, bool, bool) {
    let _gate = SLOTS.gate.write().unwrap();
    (SLOTS.serial.load(Relaxed), SLOTS.idle(), verifying())
}

/// Linearization point shared with both transport admission paths. Do the
/// potentially slow save flush first. A join during it invalidates the serial
/// even if that client has already left again when the flush completes.
pub(crate) fn close_if_idle(serial: u64) -> bool {
    SLOTS.close_if_idle(serial)
}

pub(crate) fn stop() {
    SLOTS.set(STOPPING, true);
}

pub(crate) fn drain(timeout: std::time::Duration) {
    let deadline = std::time::Instant::now() + timeout;
    while SLOTS.total.load(Relaxed) != 0 && std::time::Instant::now() < deadline {
        // A 10ms polling interval dominates an otherwise millisecond-scale swap.
        let delay = if swapping() { 250 } else { 10_000 };
        std::thread::sleep(std::time::Duration::from_micros(delay));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_describes_the_gate_even_when_multiple_conditions_apply() {
        let c = Counts::default();
        assert_eq!(c.closed_phase(), None);
        c.set(VERIFYING, true);
        assert_eq!(c.closed_phase(), Some("verifying"));
        c.set(INITIALIZING, true);
        assert_eq!(c.closed_phase(), Some("booting"));
        c.set(STOPPING, true);
        assert_eq!(c.closed_phase(), Some("shutting_down"));
    }

    #[test]
    fn a_join_during_flush_revokes_the_grant_even_after_disconnect() {
        let c = Counts::default();
        assert!(c.admitting());
        c.set(INITIALIZING, true);
        assert!(!c.admitting());
        assert!(!c.begin_handshake());
        assert!(!c.take(UNKNOWN, &Options::default()));
        assert!(!c.close_if_idle(c.serial.load(Relaxed)));
        c.set(INITIALIZING, false);
        let sample = c.serial.load(Relaxed);
        assert!(c.begin_handshake());
        assert!(!c.close_if_idle(c.serial.load(Relaxed)));
        assert!(c.take(UNKNOWN, &Options::default()));
        c.handshakes.fetch_sub(1, Relaxed);
        assert!(!c.close_if_idle(c.serial.load(Relaxed)));
        c.release(UNKNOWN, &Options::default());
        assert!(!c.close_if_idle(sample));
        c.set(VERIFYING, true);
        assert!(!c.admitting());
        assert!(!c.close_if_idle(c.serial.load(Relaxed)));
        assert!(!c.begin_handshake());
        assert!(!c.take(UNKNOWN, &Options::default()));
        c.set(VERIFYING, false);
        assert!(c.admitting());
        assert!(c.close_if_idle(c.serial.load(Relaxed)));
        assert!(!c.admitting());
        assert!(!c.take(UNKNOWN, &Options::default()));
        assert!(!c.begin_handshake());
        assert!(!c.close_if_idle(c.serial.load(Relaxed)));
    }
    #[test]
    fn proxy_headers_and_mapped_addresses_never_grant_local_trust_in_proxy_mode() {
        let local = Some(Ipv4Addr::LOCALHOST.into());
        let remote: IpAddr = "203.0.113.4".parse().unwrap();
        for value in [None, Some("garbage"), Some("::1"), Some("::ffff:127.0.0.2"), Some("0.0.0.0")] {
            assert_eq!(resolve(local, value, true), UNKNOWN);
        }
        assert_eq!(resolve(local, Some("127.0.0.1, 203.0.113.4"), true), remote);
        assert_eq!(resolve(Some(remote), Some("::1"), false), remote);
        assert_eq!(resolve(local, None, false), local.unwrap());
    }
    #[test]
    fn shared_limits_release_on_disconnect_and_allow_local_fanout() {
        let counts = Counts::default();
        let options = Options { max: 3, per_ip: 1, behind_proxy: false };
        let local = Ipv4Addr::LOCALHOST.into();
        assert!(counts.take(UNKNOWN, &options));
        assert!(!counts.take(UNKNOWN, &options));
        assert!(counts.take(local, &options));
        assert!(counts.take(local, &options));
        assert!(!counts.take(local, &options));
        counts.release(UNKNOWN, &options);
        assert!(counts.take(UNKNOWN, &options));
    }

    #[cfg(unix)]
    #[test]
    fn native_accept_gate_distinguishes_wait_turn_and_immediate_reject() {
        let c = Counts::default();
        assert_eq!(c.native_accept_gate(false, false), NativeAcceptGate::OnTurn);
        assert_eq!(c.native_accept_gate(true, false), NativeAcceptGate::OnTurn);
        assert_eq!(c.native_accept_gate(false, true), NativeAcceptGate::Wait);

        // Fresh boot and deployment hold reject immediately without touching InputQueue.
        c.set(INITIALIZING, true);
        assert_eq!(c.native_accept_gate(false, false), NativeAcceptGate::RejectNow);
        assert_eq!(c.native_accept_gate(true, false), NativeAcceptGate::Wait);
        c.set(INITIALIZING, false);

        c.set(VERIFYING, true);
        assert_eq!(c.native_accept_gate(false, false), NativeAcceptGate::RejectNow);
        assert_eq!(c.native_accept_gate(true, false), NativeAcceptGate::RejectNow);

        // Stopping or swapping always holds queued connections for the next world.
        c.set(SWAPPING, true);
        assert_eq!(c.native_accept_gate(false, false), NativeAcceptGate::Wait);
        assert_eq!(c.native_accept_gate(true, false), NativeAcceptGate::Wait);
        c.set(SWAPPING, false);
        c.set(STOPPING, true);
        assert_eq!(c.native_accept_gate(false, false), NativeAcceptGate::Wait);
        assert_eq!(c.native_accept_gate(true, false), NativeAcceptGate::Wait);
    }
}
