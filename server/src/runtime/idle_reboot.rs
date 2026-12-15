//! Track idle time across ticks. A new admission restarts the countdown.
use super::*;

#[derive(Default)]
pub(super) struct IdleReboot {
    since: Option<Instant>,
    serial: u64,
}

impl IdleReboot {
    pub fn poll(
        &mut self,
        vm: &mut interp::Vm,
        busy: bool,
        staged_bin_pending: bool,
        dm_needs_reboot: bool,
        auto_reboot_idle_secs: u64,
        queue_empty: impl Fn() -> bool,
    ) {
        if busy || auto_reboot_idle_secs == 0 || !(staged_bin_pending || dm_needs_reboot) {
            self.since = None;
        } else {
            let (serial, idle, verifying) = net::admission::snapshot();
            if serial != self.serial || !idle || verifying || !queue_empty() {
                self.since = None;
                self.serial = serial;
            }
            let since = *self.since.get_or_insert_with(Instant::now);
            if idle
                && !verifying
                && !shutdown::requested()
                && since.elapsed() >= Duration::from_secs(auto_reboot_idle_secs)
            {
                if metrics::global().binary_savefile_warnings() > 0 {
                    self.since = None;
                    eprintln!("[dmrun] idle reboot deferred: memory-only binary savefile changes");
                } else if vm.flush_savefiles_at_exit().is_err() {
                    // An idle update is optional. Keep the pending writes alive
                    // and wait another full idle interval before retrying.
                    self.since = Some(Instant::now());
                    eprintln!("[dmrun] idle reboot deferred: savefile flush failed");
                } else if shutdown::requested()
                    || !queue_empty()
                    || !net::admission::close_if_idle(serial)
                {
                    self.since = None;
                } else {
                    // close_if_idle already fenced admission atomically.
                    net::probe().set_shutting_down();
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
}
