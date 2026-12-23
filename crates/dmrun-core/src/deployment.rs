//! Private, bounded control messages on the supervisor-owned child stdin.
//! No HTTP privilege, persistent token or command-line secret is involved.
//! A probe identifies one boot. Each accepted handshake changes its serial.
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs::File, io::{self, Read}, path::Path};

mod workspace;
pub use workspace::{inherit_workspace, lock_workspace, lock_workspace_parent, WorkspaceLock};

fn try_lock(file: &File, shared: bool) -> io::Result<()> {
    // A concurrent fork can hold a CLOEXEC descriptor briefly before exec.
    for attempt in 0..=4 {
        let result = if shared { file.try_lock_shared() } else { file.try_lock() };
        match result {
            Err(std::fs::TryLockError::WouldBlock) if attempt < 4 =>
                std::thread::sleep(std::time::Duration::from_millis(5)),
            other => return other.map_err(Into::into),
        }
    }
    unreachable!()
}

pub const WORLD_LEASE: &str = "DMRUN_STUDIO_WORLD_LEASE";
pub const WORLD_TICKET: &str = "DMRUN_STUDIO_WORLD_TICKET";
/// Optional read-only parser image prepared in a separate mount namespace.
pub const PREPARED_CACHE: &str = "DMRUN_STUDIO_PREPARED_CACHE";

/// Validate the reservation *after* locking. A delayed child must not boot
/// once a successor has inspected the checkout and invalidated its ticket.
/// Both Windows and Unix allow a shared reader to read the locked file.
pub fn join_world(path: &Path, ticket: &str) -> io::Result<File> {
    let mut lease = File::open(path)?;
    try_lock(&lease, true)?;
    let mut expected = String::new();
    lease.by_ref().take(33).read_to_string(&mut expected)?;
    if ticket.len() != 32 || ticket != expected {
        return Err(io::Error::other("Studio world reservation changed"));
    }
    Ok(lease)
}

pub const PROTOCOL: &str = "dmrun-deploy-v1";
pub const DRAINED: i32 = 75;
/// Windows cannot exec in place. Only a cooperating Studio can replace
/// the PID without losing the process handle and private admission pipe.
pub const REBOOT_CHANNEL: &str = "DMRUN_STUDIO_REBOOT";
pub const REBOOT_PROTOCOL: &str = "dmrun-studio-reboot-v1";
pub const REBOOT_REQUESTED: i32 = 0x444d5201;
pub const REQUEST_LIFETIME_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Drain,
    Open,
    /// Arm the running world to hand off cleanly (`DRAINED`) on its next natural
    /// `world.Reboot()` round swap without disrupting connected players mid-round.
    RoundEndDrain,
    /// Clear a previously armed round-end handoff if the deployment was cancelled.
    CancelRoundEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub operation: Operation,
    pub epoch: u64,
    pub serial: u64,
    pub tick: u64,
    pub plan: u64,
    pub issued_ms: u64,
}

impl Request {
    pub fn encode(&self) -> String {
        let op = match self.operation {
            Operation::Drain => "drain",
            Operation::Open => "open",
            Operation::RoundEndDrain => "round_end_drain",
            Operation::CancelRoundEnd => "cancel_round_end",
        };
        format!(
            "{PROTOCOL} {op} {} {} {} {} {}\n",
            self.epoch, self.serial, self.tick, self.plan, self.issued_ms
        )
    }

    pub fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_ascii_whitespace();
        if fields.next()? != PROTOCOL {
            return None;
        }
        let request = Self {
            operation: match fields.next()? {
                "drain" => Operation::Drain,
                "open" => Operation::Open,
                "round_end_drain" => Operation::RoundEndDrain,
                "cancel_round_end" => Operation::CancelRoundEnd,
                _ => return None,
            },
            epoch: fields.next()?.parse().ok()?,
            serial: fields.next()?.parse().ok()?,
            tick: fields.next()?.parse().ok()?,
            plan: fields.next()?.parse().ok()?,
            issued_ms: fields.next()?.parse().ok()?,
        };
        (fields.next().is_none() && request.epoch != 0 && request.plan != 0 && request.tick != 0)
            .then_some(request)
    }

    pub fn valid_at(self, epoch: u64, tick: u64, now: u64) -> bool {
        self.epoch == epoch && self.tick <= tick
            && now.checked_sub(self.issued_ms).is_some_and(|age| age < REQUEST_LIFETIME_MS)
    }

    pub fn fresh(self, epoch: u64, tick: u64) -> bool {
        self.valid_at(epoch, tick, now_ms())
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_bound_to_the_sample_and_expire() {
        for operation in [
            Operation::Drain,
            Operation::Open,
            Operation::RoundEndDrain,
            Operation::CancelRoundEnd,
        ] {
            let request = Request {
                operation, epoch: 11, serial: 0, tick: 17, plan: 12, issued_ms: 120,
            };
            let line = request.encode();
            assert_eq!(Request::parse(&line), Some(request));
            assert!(Request::parse(&(line + "junk")).is_none());
            assert!(request.valid_at(11, 18, 120));
            assert!(!request.valid_at(11, 16, 120));
            assert!(!request.valid_at(12, 19, 120));
            assert!(!request.valid_at(11, 18, 119));
            assert!(!request.valid_at(11, 18, 120 + REQUEST_LIFETIME_MS));
        }
        assert!(Request::parse("dmrun-deploy-v1 drain 1 1 1 0 1").is_none());
        assert!(Request::parse("dmrun-deploy-v1 stop 1 1 1 1 1").is_none());
        assert!(Request::parse("drain").is_none());
    }
}
