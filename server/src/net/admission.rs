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
    total: usize,
    ips: HashMap<IpAddr, usize>,
}

impl Counts {
    fn take(&mut self, ip: IpAddr, opt: &Options) -> bool {
        if self.stopping || (opt.max > 0 && self.total >= opt.max) { return false; }
        let n = self.ips.entry(ip).or_default();
        if !ip.is_loopback() && opt.per_ip > 0 && *n >= opt.per_ip { return false; }
        *n += 1;
        self.total += 1;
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
