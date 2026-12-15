//! Fixed-cardinality round telemetry. The game thread never waits for a reader.
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

#[derive(Clone, Copy)]
pub enum Startup {
    Parsed,
    VmPrepared,
    WorldBoot,
    Listening,
    Normal,
    FirstTick,
    FirstView,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoundPhase {
    FastInit,
    First,
    Second,
    Steady,
}

impl RoundPhase {
    /// Time since leaving fast-init, or since entering the loop when disabled.
    pub fn at(elapsed: Option<Duration>) -> Self {
        match elapsed.map(|d| d.as_secs()) {
            None => Self::FastInit,
            Some(0..60) => Self::First,
            Some(60..120) => Self::Second,
            Some(_) => Self::Steady,
        }
    }
}

pub struct RoundTick {
    pub work: Duration,
    pub budget: Duration,
    pub input: Duration,
    pub vm: Duration,
    pub views: Duration,
    pub max_input_wait: Duration,
}

#[derive(Default)]
struct Totals {
    ticks: AtomicU64,
    overruns: AtomicU64,
    work_us: AtomicU64,
    input_us: AtomicU64,
    vm_us: AtomicU64,
    views_us: AtomicU64,
    max_work_us: AtomicU64,
    max_input_wait_us: AtomicU64,
}

#[derive(Default)]
pub struct RoundMetrics {
    // Process counter, with a per-promotion rolling window. Only the game
    // thread writes samples. Scrapers compute the median off the tick path.
    returns: AtomicU64,
    window_len: AtomicU64,
    last_ms: AtomicU64,
    samples: [[AtomicU64; 32]; 16],
    milestones_us: [AtomicU64; 7],
    phases: [Totals; 4],
}

fn micros(value: Duration) -> u64 {
    value.as_micros().min(u64::MAX as u128) as u64
}

impl RoundMetrics {
    pub fn reset(&self) {
        self.window_len.store(0, Relaxed);
        self.last_ms.store(0, Relaxed);
        for t in &self.milestones_us {
            t.store(0, Relaxed);
        }
        for p in &self.phases {
            for t in [
                &p.ticks,
                &p.overruns,
                &p.work_us,
                &p.input_us,
                &p.vm_us,
                &p.views_us,
                &p.max_work_us,
                &p.max_input_wait_us,
            ] {
                t.store(0, Relaxed);
            }
        }
    }
    pub fn warm_return(&self, elapsed: Duration) {
        let ms = elapsed.as_millis() as u64;
        let i = self.window_len.load(Relaxed) as usize % 512;
        self.samples[i / 32][i % 32].store(ms, Relaxed);
        self.last_ms.store(ms, Relaxed);
        self.window_len.fetch_add(1, Relaxed);
        self.returns.fetch_add(1, Relaxed);
    }

    pub fn mark(&self, stage: Startup, elapsed: Duration) {
        // Zero means the milestone hasn't been reached.
        self.milestones_us[stage as usize].store(micros(elapsed).max(1), Relaxed);
    }

    pub fn record(&self, phase: RoundPhase, tick: RoundTick) {
        let p = &self.phases[phase as usize];
        p.ticks.fetch_add(1, Relaxed);
        if tick.work > tick.budget {
            p.overruns.fetch_add(1, Relaxed);
        }
        p.work_us.fetch_add(micros(tick.work), Relaxed);
        p.input_us.fetch_add(micros(tick.input), Relaxed);
        p.vm_us.fetch_add(micros(tick.vm), Relaxed);
        p.views_us.fetch_add(micros(tick.views), Relaxed);
        p.max_work_us.fetch_max(micros(tick.work), Relaxed);
        p.max_input_wait_us.fetch_max(micros(tick.max_input_wait), Relaxed);
    }

    /// Small, fixed-cardinality overview for a managed Studio child. No
    /// account, address, file or input values leave the world.
    pub fn summary(&self) -> serde_json::Value {
        let window = |phase: RoundPhase| {
            let p = &self.phases[phase as usize];
            serde_json::json!({
                "ticks": p.ticks.load(Relaxed),
                "overruns": p.overruns.load(Relaxed),
                "max_ms": p.max_work_us.load(Relaxed) as f64 / 1_000.0,
                "input_wait_ms": p.max_input_wait_us.load(Relaxed) as f64 / 1_000.0,
            })
        };
        serde_json::json!({
            "fast_init": window(RoundPhase::FastInit),
            "first": window(RoundPhase::First),
            "second": window(RoundPhase::Second),
            "steady": window(RoundPhase::Steady),
            "first_view_ms": self.milestones_us[Startup::FirstView as usize].load(Relaxed) as f64 / 1_000.0,
        })
    }

    pub(super) fn render(&self, out: &mut String) {
        let n = self.window_len.load(Relaxed).min(512) as usize;
        let mut samples: Vec<_> = self.samples.iter().flatten().take(n).map(|x| x.load(Relaxed)).collect();
        samples.sort_unstable();
        let median = if n == 0 {
            0
        } else {
            samples[(n - 1) / 2].midpoint(samples[n / 2])
        };
        for (name, kind, value) in [
            ("returns_total", "counter", self.returns.load(Relaxed)),
            ("last_ms", "gauge", self.last_ms.load(Relaxed)),
            ("median_ms", "gauge", median),
        ] {
            let _ = writeln!(out, "# TYPE dmrun_warm_rejoin_{name} {kind}");
            let _ = writeln!(out, "dmrun_warm_rejoin_{name} {value}");
        }
        // Plain names also work with the launcher's legacy two-column parser.
        for (stage, name) in [
            (Startup::Parsed, "parsed"),
            (Startup::VmPrepared, "vm_prepared"),
            (Startup::WorldBoot, "world_boot"),
            (Startup::Listening, "listening"),
            (Startup::Normal, "normal"),
            (Startup::FirstTick, "first_tick"),
            (Startup::FirstView, "first_view"),
        ] {
            let ms = self.milestones_us[stage as usize].load(Relaxed) as f64 / 1000.0;
            let _ = writeln!(out, "# TYPE dmrun_round_ms_to_{name} gauge");
            let _ = writeln!(out, "dmrun_round_ms_to_{name} {ms:.3}");
        }
        for (phase, name) in [
            (RoundPhase::FastInit, "fast_init"),
            (RoundPhase::First, "first"),
            (RoundPhase::Second, "second"),
            (RoundPhase::Steady, "steady"),
        ] {
            let p = &self.phases[phase as usize];
            for (suffix, kind, field) in [
                ("ticks_total", "counter", &p.ticks),
                ("overruns_total", "counter", &p.overruns),
                ("work_us_total", "counter", &p.work_us),
                ("input_us_total", "counter", &p.input_us),
                ("vm_us_total", "counter", &p.vm_us),
                ("views_us_total", "counter", &p.views_us),
                ("max_work_us", "gauge", &p.max_work_us),
                ("max_input_wait_us", "gauge", &p.max_input_wait_us),
            ] {
                let _ = writeln!(out, "# TYPE dmrun_round_{name}_{suffix} {kind}");
                let _ = writeln!(out, "dmrun_round_{name}_{suffix} {}", field.load(Relaxed));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_latency_window_is_round_scoped() {
        let m = RoundMetrics::default();
        for ms in [200, 100, 600] {
            m.warm_return(Duration::from_millis(ms));
        }
        let mut out = String::new();
        m.render(&mut out);
        assert!(out.contains("dmrun_warm_rejoin_last_ms 600\n"));
        assert!(out.contains("dmrun_warm_rejoin_median_ms 200\n"));
        m.reset();
        out.clear();
        m.render(&mut out);
        assert!(out.contains("dmrun_warm_rejoin_returns_total 3\n"));
        assert!(out.contains("dmrun_warm_rejoin_median_ms 0\n"));
    }

    #[test]
    fn separates_fast_init_two_full_minutes_and_steady_with_actual_budgets() {
        let metrics = RoundMetrics::default();
        for (elapsed, phase, budget) in [
            (None, RoundPhase::FastInit, 1),
            (Some(0), RoundPhase::First, 11),
            (Some(59999), RoundPhase::First, 5),
            (Some(60000), RoundPhase::Second, 9),
            (Some(119999), RoundPhase::Second, 10),
            (Some(120000), RoundPhase::Steady, 12),
        ] {
            let actual = RoundPhase::at(elapsed.map(Duration::from_millis));
            assert_eq!(actual, phase);
            metrics.record(
                actual,
                RoundTick {
                    work: Duration::from_millis(10),
                    budget: Duration::from_millis(budget),
                    input: Duration::from_millis(1),
                    vm: Duration::from_millis(6),
                    views: Duration::from_millis(2),
                    max_input_wait: Duration::from_millis(budget),
                },
            );
        }
        metrics.mark(Startup::FirstView, Duration::from_micros(1234));
        let mut text = String::new();
        metrics.render(&mut text);
        for expected in [
            "ms_to_first_view 1.234",
            "ms_to_normal 0.000",
            "fast_init_overruns_total 1",
            "first_ticks_total 2",
            "first_overruns_total 1",
            "first_vm_us_total 12000",
            "first_max_input_wait_us 11000",
            "second_overruns_total 1",
            "second_views_us_total 4000",
            "steady_ticks_total 1",
            "steady_overruns_total 0",
        ] {
            assert!(text.contains(&format!("dmrun_round_{expected}\n")), "{expected}");
        }
    }
}
