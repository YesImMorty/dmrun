//! Track idle time across ticks. A new admission restarts the countdown.
//! Background DM `CHECK_TICK` continuations and periodic async DB/HTTP jobs do
//! not count as player activity and must not starve `--auto-reboot-idle`.
use super::*;

const WORK_IN_FLIGHT_GRACE_SECS: u64 = 10;

#[derive(Default)]
pub(super) struct IdleReboot {
    since: Option<Instant>,
    serial: u64,
    volatile_deferred: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VolatileDeferral {
    Proceed,
    DeferAndLog,
    DeferSilent,
}

impl IdleReboot {
    /// Update the idle timer state for a tick and return `true` when the server
    /// is eligible to execute the idle reboot on this tick.
    fn advance_timer(
        &mut self,
        now: Instant,
        player_busy: bool,
        work_in_flight: bool,
        update_pending: bool,
        auto_reboot_idle_secs: u64,
        serial: u64,
        idle: bool,
        verifying: bool,
        queue_empty: bool,
    ) -> (bool, bool) {
        if player_busy || auto_reboot_idle_secs == 0 || !update_pending {
            self.since = None;
            self.volatile_deferred = false;
            return (false, false);
        }
        if serial != self.serial || !idle || verifying || !queue_empty {
            self.since = None;
            self.volatile_deferred = false;
            self.serial = serial;
        }
        if !idle || verifying || !queue_empty {
            return (false, false);
        }
        let armed_now = self.since.is_none();
        let since = *self.since.get_or_insert(now);
        let elapsed = now.saturating_duration_since(since);
        let target = Duration::from_secs(auto_reboot_idle_secs);
        if elapsed < target {
            return (armed_now, false);
        }
        // Let a momentary CHECK_TICK continuation or in-flight async job finish cleanly
        // without ever resetting `self.since`, capped at WORK_IN_FLIGHT_GRACE_SECS.
        let grace_expired = elapsed >= target + Duration::from_secs(WORK_IN_FLIGHT_GRACE_SECS);
        let ready = !work_in_flight || grace_expired;
        (armed_now, ready)
    }

    fn check_volatile_deferral(&mut self, has_live_volatile: bool) -> VolatileDeferral {
        if has_live_volatile {
            if !self.volatile_deferred {
                self.volatile_deferred = true;
                VolatileDeferral::DeferAndLog
            } else {
                VolatileDeferral::DeferSilent
            }
        } else {
            self.volatile_deferred = false;
            VolatileDeferral::Proceed
        }
    }

    pub fn poll(
        &mut self,
        vm: &mut interp::Vm,
        player_busy: bool,
        work_in_flight: bool,
        staged_bin_pending: bool,
        dm_needs_reboot: bool,
        auto_reboot_idle_secs: u64,
        queue_empty: impl Fn() -> bool,
    ) {
        let update_pending = staged_bin_pending || dm_needs_reboot;
        if player_busy || auto_reboot_idle_secs == 0 || !update_pending {
            self.since = None;
            self.volatile_deferred = false;
            return;
        }
        let (serial, idle, verifying) = net::admission::snapshot();
        let q_empty = queue_empty();
        let (armed_now, ready) = self.advance_timer(
            Instant::now(),
            player_busy,
            work_in_flight,
            update_pending,
            auto_reboot_idle_secs,
            serial,
            idle,
            verifying,
            q_empty,
        );
        if armed_now {
            eprintln!(
                "[dmrun] idle server (0 players) has pending update (staged_binary={staged_bin_pending}, hot_reload_needs_reboot={dm_needs_reboot}): auto-rebooting in {auto_reboot_idle_secs}s if still empty"
            );
        }
        if ready && !shutdown::requested() {
            match self.check_volatile_deferral(vm.has_live_volatile_binary_savefiles()) {
                VolatileDeferral::DeferAndLog => {
                    eprintln!(
                        "[dmrun] idle reboot deferred: open memory-only binary savefile handle(s); waiting for handles to close"
                    );
                    return;
                }
                VolatileDeferral::DeferSilent => return,
                VolatileDeferral::Proceed => {}
            }
            if vm.flush_savefiles_at_exit().is_err() {
                // An idle update is optional. Keep the pending writes alive
                // and wait another full idle interval before retrying.
                self.since = Some(Instant::now());
                eprintln!("[dmrun] idle reboot deferred: savefile flush failed");
            } else if shutdown::requested()
                || !queue_empty()
                || !net::admission::close_if_idle(serial)
            {
                self.since = None;
                self.volatile_deferred = false;
            } else {
                // close_if_idle already fenced admission atomically.
                net::probe().set_shutting_down();
                let historical_warnings = metrics::global().binary_savefile_warnings();
                if historical_warnings > 0 {
                    eprintln!(
                        "[dmrun] idle reboot proceeding: {historical_warnings} historical read-only binary savefile warning(s) occurred with no open handles remaining (set DMRUN_BINARY_SAVEFILE_SIDECARS=1 to persist stock binary savefile mutations)"
                    );
                }
                eprintln!(
                    "[dmrun] idle server ({auto_reboot_idle_secs}s with 0 players) has pending update (staged_binary={staged_bin_pending}, hot_reload_needs_reboot={dm_needs_reboot}): rebooting cleanly"
                );
                let _=replay::finish_for_reboot(vm);
                let _=replay_visual::finish(vm);
                reboot();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_work_in_flight_does_not_starve_idle_reboot_countdown() {
        let mut r = IdleReboot::default();
        let t0 = Instant::now();
        // Start idle with 0 players; periodic CHECK_TICK / async DB ticks flicker `work_in_flight`.
        let (armed, ready) = r.advance_timer(t0, false, true, true, 180, 1, true, false, true);
        assert!(armed);
        assert!(!ready);

        // Even with work_in_flight=true throughout, timer is never reset.
        let (armed2, ready2) = r.advance_timer(
            t0 + Duration::from_secs(120),
            false,
            true,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(!armed2);
        assert!(!ready2);

        // At 180s with work_in_flight=true, defers briefly during grace window.
        let (_, ready_at_180_busy) = r.advance_timer(
            t0 + Duration::from_secs(180),
            false,
            true,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(!ready_at_180_busy);

        // Next quiet tick at 181s fires immediately!
        let (_, ready_at_181_quiet) = r.advance_timer(
            t0 + Duration::from_secs(181),
            false,
            false,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(ready_at_181_quiet);

        // If work_in_flight stays perpetually true, grace cap ensures it still fires at +10s.
        let (_, ready_after_grace) = r.advance_timer(
            t0 + Duration::from_secs(180 + WORK_IN_FLIGHT_GRACE_SECS),
            false,
            true,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(ready_after_grace);

        // Real player activity resets the countdown cleanly.
        let (_, ready_player) = r.advance_timer(
            t0 + Duration::from_secs(200),
            true,
            false,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(!ready_player);
        assert!(r.since.is_none());
    }

    #[test]
    fn live_volatile_binary_savefile_defers_once_without_rearming_and_proceeds_after_close() {
        const STOCK: &[u8] = include_bytes!("../../../tests/savefile/stock-516.1689.sav");
        let tmp = tempfile::tempdir().unwrap();
        let sav = tmp.path().join("legacy.sav");
        std::fs::write(&sav, STOCK).unwrap();

        let mut vm = interp::Vm::new(
            Box::leak(Box::default()),
            Box::leak(Box::new(dm::objtree::ObjectTree::with_builtins())),
            tmp.path().into(),
            Default::default(),
        );
        let arg = value::Value::str(sav.to_str().unwrap());
        let handle = value::ObjId(501);
        vm.savefile_open(handle, std::slice::from_ref(&arg)).unwrap();
        vm.savefile_write(handle, Some("dirty"), &value::Value::Num(1.0)).unwrap();
        assert!(vm.has_live_volatile_binary_savefiles());

        let mut r = IdleReboot::default();
        let t0 = Instant::now();
        let (armed, ready) = r.advance_timer(t0, false, false, true, 180, 1, true, false, true);
        assert!(armed);
        assert!(!ready);

        // At 180s, live dirty read-only binary handle defers and logs once, keeping `since`.
        let (armed_180, ready_180) = r.advance_timer(
            t0 + Duration::from_secs(180),
            false,
            false,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(!armed_180);
        assert!(ready_180);
        assert_eq!(
            r.check_volatile_deferral(vm.has_live_volatile_binary_savefiles()),
            VolatileDeferral::DeferAndLog
        );
        assert!(r.since.is_some(), "deferral must not reset idle timer");

        // Subsequent ticks neither re-arm nor re-log while the handle stays open.
        for extra_secs in [181, 360, 540] {
            let (armed_n, ready_n) = r.advance_timer(
                t0 + Duration::from_secs(extra_secs),
                false,
                false,
                true,
                180,
                1,
                true,
                false,
                true,
            );
            assert!(!armed_n, "must not re-arm timer at +{extra_secs}s");
            assert!(ready_n);
            assert_eq!(
                r.check_volatile_deferral(vm.has_live_volatile_binary_savefiles()),
                VolatileDeferral::DeferSilent,
                "must stay silent while still deferred at +{extra_secs}s"
            );
        }

        // Closing the handle drops the volatile data; the very next tick proceeds cleanly
        // even though historical binary_savefile_warnings() > 0.
        vm.savefile_closed(handle);
        assert!(!vm.has_live_volatile_binary_savefiles());
        assert!(metrics::global().binary_savefile_warnings() > 0);
        let (armed_after, ready_after) = r.advance_timer(
            t0 + Duration::from_secs(541),
            false,
            false,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(!armed_after);
        assert!(ready_after);
        assert_eq!(
            r.check_volatile_deferral(vm.has_live_volatile_binary_savefiles()),
            VolatileDeferral::Proceed
        );
        assert!(!r.volatile_deferred);

        // Player activity resets both `since` and `volatile_deferred`.
        let h2 = value::ObjId(502);
        vm.savefile_open(h2, std::slice::from_ref(&arg)).unwrap();
        vm.savefile_write(h2, Some("dirty2"), &value::Value::Num(2.0)).unwrap();
        assert_eq!(
            r.check_volatile_deferral(vm.has_live_volatile_binary_savefiles()),
            VolatileDeferral::DeferAndLog
        );
        assert!(r.volatile_deferred);
        let (_, ready_busy) = r.advance_timer(
            t0 + Duration::from_secs(542),
            true,
            false,
            true,
            180,
            1,
            true,
            false,
            true,
        );
        assert!(!ready_busy);
        assert!(r.since.is_none());
        assert!(!r.volatile_deferred);
        vm.savefile_closed(h2);
    }
}
