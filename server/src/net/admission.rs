//! Player slots cover the handshake through disconnect on both transports.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{LazyLock, Mutex, OnceLock};

const UNKNOWN: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 0));
static OPTIONS: OnceLock<Options> = OnceLock::new();
static SLOTS: LazyLock<Mutex<Counts>> = LazyLock::new(Default::default);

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

#[derive(Default)]
struct Counts {
    stopping: bool,
    verifying: bool,
    initializing: bool,
    handshakes: usize,
    serial: u64,
    total: usize,
    ips: HashMap<IpAddr, usize>,
}

impl Counts {
    fn closed_phase(&self) -> Option<&'static str> {
        if self.stopping {
            Some("shutting_down")
        } else if self.initializing {
            Some("booting")
        } else if self.verifying {
            Some("verifying")
        } else {
            None
        }
    }
    fn admitting(&self) -> bool {
        self.closed_phase().is_none()
    }
    fn take(&mut self, ip: IpAddr, opt: &Options) -> bool {
        if !self.admitting() || (opt.max > 0 && self.total >= opt.max) { return false; }
        let n = self.ips.entry(ip).or_default();
        if !ip.is_loopback() && opt.per_ip > 0 && *n >= opt.per_ip { return false; }
        *n += 1;
        self.total += 1;
        self.serial = self.serial.wrapping_add(1);
        true
    }
    fn begin_handshake(&mut self) -> bool {
        const MAX_CONCURRENT_HANDSHAKES: usize = 256;
        if !self.admitting() || self.handshakes >= MAX_CONCURRENT_HANDSHAKES { return false; }
        self.serial = self.serial.wrapping_add(1);
        self.handshakes += 1;
        true
    }
    fn idle(&self) -> bool {
        !self.stopping && self.handshakes == 0 && self.total == 0
    }
    fn close_if_idle(&mut self, serial: u64) -> bool {
        if !self.idle() || self.initializing || self.verifying || serial != self.serial { return false; }
        self.stopping = true;
        true
    }
    fn release(&mut self, ip: IpAddr) {
        let count = self.ips.get_mut(&ip).unwrap();
        *count -= 1;
        self.total -= 1;
        if *count == 0 { self.ips.remove(&ip); }
    }
}

pub(crate) struct Slot(IpAddr);
impl Drop for Slot {
    fn drop(&mut self) { SLOTS.lock().unwrap().release(self.0); }
}

pub(crate) fn reserve(ip: IpAddr) -> Option<Slot> {
    if SLOTS.lock().unwrap().take(ip, options()) { Some(Slot(ip)) } else { None }
}

/// Covers the gap between accepting a dedicated game socket or HTTP upgrade
/// and knowing the forwarded address, transport kind and player slot.
pub(crate) struct Handshake;
impl Drop for Handshake {
    fn drop(&mut self) { SLOTS.lock().unwrap().handshakes -= 1; }
}

pub(crate) fn handshake() -> Option<Handshake> {
    SLOTS.lock().unwrap().begin_handshake().then(|| Handshake)
}

pub(crate) fn hold() {
    SLOTS.lock().unwrap().verifying = true;
}

/// Gameplay startup and the supervisor's private hold are independent. Reaching
/// the game's readiness signal must not release a pending deployment.
pub(crate) fn set_initializing(value: bool) {
    SLOTS.lock().unwrap().initializing = value;
}

/// Listing eligibility follows the lifecycle gates, independent of player capacity.
pub(crate) fn closed_phase() -> Option<&'static str> {
    if crate::shutdown::requested() {
        Some("shutting_down")
    } else {
        SLOTS.lock().unwrap().closed_phase()
    }
}

pub(crate) fn can_advertise() -> bool {
    closed_phase().is_none()
}

pub(crate) fn verifying() -> bool {
    SLOTS.lock().unwrap().verifying
}

pub(crate) fn open(serial: u64) -> bool {
    let mut slots = SLOTS.lock().unwrap();
    if !slots.verifying || slots.initializing || !slots.idle() || serial != slots.serial { return false; }
    slots.verifying = false;
    true
}

pub(crate) fn snapshot() -> (u64, bool, bool) {
    let slots = SLOTS.lock().unwrap();
    (slots.serial, slots.idle(), slots.verifying)
}

/// Linearization point shared with both transport admission paths. Do the
/// potentially slow save flush first. A join during it invalidates the serial
/// even if that client has already left again when the flush completes.
pub(crate) fn close_if_idle(serial: u64) -> bool {
    SLOTS.lock().unwrap().close_if_idle(serial)
}

pub(crate) fn stop() {
    SLOTS.lock().unwrap().stopping = true;
}

pub(crate) fn drain(timeout: std::time::Duration) {
    let deadline = std::time::Instant::now() + timeout;
    while SLOTS.lock().unwrap().total != 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_describes_the_gate_even_when_multiple_conditions_apply() {
        let mut c = Counts::default();
        assert_eq!(c.closed_phase(), None);
        c.verifying = true;
        assert_eq!(c.closed_phase(), Some("verifying"));
        c.initializing = true;
        assert_eq!(c.closed_phase(), Some("booting"));
        c.stopping = true;
        assert_eq!(c.closed_phase(), Some("shutting_down"));
    }

    #[test]
    fn a_join_during_flush_revokes_the_grant_even_after_disconnect() {
        let mut c = Counts::default();
        assert!(c.admitting());
        c.initializing = true;
        assert!(!c.admitting());
        assert!(!c.begin_handshake());
        assert!(!c.take(UNKNOWN, &Options::default()));
        assert!(!c.close_if_idle(c.serial));
        c.initializing = false;
        let sample = c.serial;
        assert!(c.begin_handshake());
        assert!(!c.close_if_idle(c.serial));
        assert!(c.take(UNKNOWN, &Options::default()));
        c.handshakes -= 1;
        assert!(!c.close_if_idle(c.serial));
        c.release(UNKNOWN);
        assert!(!c.close_if_idle(sample));
        c.verifying = true;
        assert!(!c.admitting());
        assert!(!c.close_if_idle(c.serial));
        assert!(!c.begin_handshake());
        assert!(!c.take(UNKNOWN, &Options::default()));
        c.verifying = false;
        assert!(c.admitting());
        assert!(c.close_if_idle(c.serial));
        assert!(!c.admitting());
        assert!(!c.take(UNKNOWN, &Options::default()));
        assert!(!c.begin_handshake());
        assert!(!c.close_if_idle(c.serial));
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
        let mut counts = Counts::default();
        let options = Options { max: 3, per_ip: 1, behind_proxy: false };
        let local = Ipv4Addr::LOCALHOST.into();
        assert!(counts.take(UNKNOWN, &options));
        assert!(!counts.take(UNKNOWN, &options));
        assert!(counts.take(local, &options));
        assert!(counts.take(local, &options));
        assert!(!counts.take(local, &options));
        counts.release(UNKNOWN);
        assert!(counts.take(UNKNOWN, &options));
    }
}
