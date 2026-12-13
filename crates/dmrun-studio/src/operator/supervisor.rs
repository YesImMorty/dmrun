//! Live DMRun process supervisor, 2000-line ring buffer + SSE log broadcaster,
//! prewarm runner, round-end deploy coordinator, and live telemetry poller.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::Serialize;

use crate::now_ms;

use super::store::{InstanceConfig, LiveTelemetry, Store};

const MAX_LOG_LINES: usize = 2_000;
const STOP_GRACE_MS: u64 = 5_000;

/// One log line stored in an instance's ring buffer and broadcast over SSE.
#[derive(Clone, Debug, Serialize)]
pub struct LogLine {
    pub seq: u64,
    pub ts_ms: u64,
    pub stream: String,
    pub text: String,
}

/// Result of running cache prewarm (`dmrun run <dme> --headless --fast --ticks 0`).
#[derive(Clone, Debug, Serialize)]
pub struct PrewarmResult {
    pub ok: bool,
    pub exit_code: i32,
    pub elapsed_ms: u64,
    pub message: String,
}

/// Result of attempting `/admin/arm-upgrade` on a running instance.
#[derive(Clone, Debug, Serialize)]
pub struct ArmUpgradeResult {
    pub ok: bool,
    pub armed_on_server: bool,
    pub pending_deploy: bool,
    pub message: String,
}

struct LogHubInner {
    next_seq: u64,
    lines: VecDeque<LogLine>,
    subscribers: Vec<mpsc::Sender<LogLine>>,
}

/// Thread-safe bounded log ring buffer with fan-out to live SSE subscribers.
pub struct LogHub {
    inner: Mutex<LogHubInner>,
}

impl Default for LogHub {
    fn default() -> Self {
        Self::new()
    }
}

impl LogHub {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(LogHubInner {
                next_seq: 1,
                lines: VecDeque::with_capacity(MAX_LOG_LINES),
                subscribers: Vec::new(),
            }),
        }
    }

    pub fn push(&self, stream: &str, text: String) -> LogLine {
        let mut inner = self.inner.lock().unwrap();
        let line = LogLine {
            seq: inner.next_seq,
            ts_ms: now_ms(),
            stream: stream.to_string(),
            text,
        };
        inner.next_seq += 1;
        if inner.lines.len() >= MAX_LOG_LINES {
            inner.lines.pop_front();
        }
        inner.lines.push_back(line.clone());
        inner
            .subscribers
            .retain(|tx| tx.send(line.clone()).is_ok());
        line
    }

    pub fn snapshot(&self, tail: usize, since_seq: u64) -> Vec<LogLine> {
        let inner = self.inner.lock().unwrap();
        let filtered: Vec<LogLine> = inner
            .lines
            .iter()
            .filter(|l| l.seq > since_seq)
            .cloned()
            .collect();
        if tail > 0 && filtered.len() > tail {
            filtered[filtered.len() - tail..].to_vec()
        } else {
            filtered
        }
    }

    /// Atomically take a backlog snapshot and subscribe to all subsequent lines.
    pub fn subscribe(&self, tail: usize, since_seq: u64) -> (Vec<LogLine>, mpsc::Receiver<LogLine>) {
        let mut inner = self.inner.lock().unwrap();
        let filtered: Vec<LogLine> = inner
            .lines
            .iter()
            .filter(|l| l.seq > since_seq)
            .cloned()
            .collect();
        let backlog = if tail > 0 && filtered.len() > tail {
            filtered[filtered.len() - tail..].to_vec()
        } else {
            filtered
        };
        let (tx, rx) = mpsc::channel();
        inner.subscribers.push(tx);
        (backlog, rx)
    }
}

struct ManagedChild {
    generation: u64,
    pid: u32,
    stop_requested: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

/// Manages live child processes, log buffers, telemetry polling, and lifecycle actions.
pub struct Supervisor {
    store: Arc<Store>,
    dmrun_bin: RwLock<Option<PathBuf>>,
    processes: Mutex<HashMap<String, Arc<ManagedChild>>>,
    logs: Mutex<HashMap<String, Arc<LogHub>>>,
    next_gen: AtomicU64,
    shutdown: Arc<AtomicBool>,
}

impl Supervisor {
    pub fn new(
        store: Arc<Store>,
        dmrun_bin: Option<PathBuf>,
        shutdown: Arc<AtomicBool>,
    ) -> Self {
        Self {
            store,
            dmrun_bin: RwLock::new(dmrun_bin),
            processes: Mutex::new(HashMap::new()),
            logs: Mutex::new(HashMap::new()),
            next_gen: AtomicU64::new(1),
            shutdown,
        }
    }

    pub fn dmrun_bin(&self) -> Option<PathBuf> {
        self.dmrun_bin.read().unwrap().clone()
    }

    pub fn log_hub(&self, instance_id: &str) -> Arc<LogHub> {
        let mut map = self.logs.lock().unwrap();
        map.entry(instance_id.to_string())
            .or_insert_with(|| Arc::new(LogHub::new()))
            .clone()
    }

    pub fn push_studio_log(&self, instance_id: &str, message: impl Into<String>) {
        self.log_hub(instance_id).push("studio", message.into());
    }

    pub fn is_running(&self, instance_id: &str) -> bool {
        self.processes.lock().unwrap().contains_key(instance_id)
    }

    /// Start the managed `dmrun` process for `instance_id`.
    pub fn start(self: &Arc<Self>, instance_id: &str) -> anyhow::Result<u32> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        if self.is_running(instance_id) {
            bail!("instance '{instance_id}' is already running");
        }
        let dmrun_bin = self
            .dmrun_bin()
            .context("dmrun executable not found; pass --dmrun-bin or build dmrun")?;
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        if !worktree.exists() {
            bail!(
                "worktree directory does not exist: {} (sync git first or set worktree_dir)",
                worktree.display()
            );
        }

        let mut cmd = build_run_command(&dmrun_bin, &worktree, &rec.config);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let hub = self.log_hub(instance_id);
        hub.push(
            "studio",
            format!(
                "starting {} (dme={}, http={}:{})",
                rec.config.id, rec.config.dme_path, rec.config.bind_addr, rec.config.http_port
            ),
        );

        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn {}", dmrun_bin.display()))?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let generation = self.next_gen.fetch_add(1, Ordering::Relaxed);
        let stop_requested = Arc::new(AtomicBool::new(false));
        let child_slot = Arc::new(Mutex::new(Some(child)));

        let managed = Arc::new(ManagedChild {
            generation,
            pid,
            stop_requested: stop_requested.clone(),
            child: child_slot.clone(),
        });

        {
            let mut map = self.processes.lock().unwrap();
            map.insert(instance_id.to_string(), managed);
        }

        let started_at = now_ms();
        let _ = self.store.mutate_record(instance_id, false, |r| {
            r.runtime.state = "starting".to_string();
            r.runtime.pid = Some(pid);
            r.runtime.started_at_ms = Some(started_at);
            r.runtime.telemetry = None;
        });

        if let Some(out) = stdout {
            let hub_out = hub.clone();
            let name = format!("studio-out-{instance_id}");
            let _ = thread::Builder::new().name(name).spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    hub_out.push("stdout", line);
                }
            });
        }

        if let Some(err) = stderr {
            let hub_err = hub.clone();
            let name = format!("studio-err-{instance_id}");
            let _ = thread::Builder::new().name(name).spawn(move || {
                let reader = BufReader::new(err);
                for line in reader.lines().map_while(Result::ok) {
                    hub_err.push("stderr", line);
                }
            });
        }

        // Spawn process exit monitor & auto-restart watchdog for this child.
        let sup = Arc::clone(self);
        let id_owned = instance_id.to_string();
        let hub_watch = hub;
        let _ = thread::Builder::new()
            .name(format!("studio-watch-{instance_id}"))
            .spawn(move || {
                let exit_status = loop {
                    let polled = {
                        let mut guard = child_slot.lock().unwrap();
                        match guard.as_mut() {
                            Some(ch) => ch.try_wait().ok().flatten(),
                            None => break None,
                        }
                    };
                    if let Some(st) = polled {
                        *child_slot.lock().unwrap() = None;
                        break Some(st);
                    }
                    thread::sleep(Duration::from_millis(75));
                };

                // Remove from active table only if we are still the active generation.
                let removed_self = {
                    let mut map = sup.processes.lock().unwrap();
                    let matches_gen = map
                        .get(&id_owned)
                        .is_some_and(|m| m.generation == generation);
                    if matches_gen {
                        map.remove(&id_owned);
                        true
                    } else {
                        false
                    }
                };
                if !removed_self {
                    return;
                }

                let was_stopped = stop_requested.load(Ordering::Relaxed)
                    || sup.shutdown.load(Ordering::Relaxed);
                let code = exit_status.and_then(|s| s.code());
                let crashed = !was_stopped && code != Some(0);

                let (should_auto_restart, had_pending_deploy) = sup
                    .store
                    .mutate_record(&id_owned, true, |r| {
                        r.runtime.pid = None;
                        r.runtime.telemetry = None;
                        if crashed {
                            r.runtime.state = "crashed".to_string();
                            r.runtime.crash_count = r.runtime.crash_count.saturating_add(1);
                        } else {
                            r.runtime.state = "stopped".to_string();
                        }
                        let pending = r.runtime.pending_deploy;
                        if !was_stopped && pending {
                            r.runtime.pending_deploy = false;
                        }
                        (r.config.auto_restart && crashed, pending && !was_stopped)
                    })
                    .unwrap_or((false, false));

                if crashed {
                    hub_watch.push(
                        "studio",
                        format!(
                            "process exited unexpectedly (pid={pid}, code={})",
                            code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into())
                        ),
                    );
                } else {
                    hub_watch.push(
                        "studio",
                        format!(
                            "process stopped cleanly (pid={pid}, code={})",
                            code.map(|c| c.to_string()).unwrap_or_else(|| "0".into())
                        ),
                    );
                }

                if had_pending_deploy && !sup.shutdown.load(Ordering::Relaxed) {
                    hub_watch.push(
                        "studio",
                        "pending deploy detected after exit; restarting instance...".into(),
                    );
                    thread::sleep(Duration::from_millis(400));
                    if !sup.shutdown.load(Ordering::Relaxed) {
                        if let Err(e) = sup.start(&id_owned) {
                            hub_watch.push(
                                "studio",
                                format!("pending deploy restart failed: {e:#}"),
                            );
                        }
                    }
                } else if should_auto_restart && !sup.shutdown.load(Ordering::Relaxed) {
                    hub_watch.push(
                        "studio",
                        "auto_restart enabled; restarting in 2 seconds...".into(),
                    );
                    for _ in 0..20 {
                        if sup.shutdown.load(Ordering::Relaxed) {
                            return;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                    if !sup.shutdown.load(Ordering::Relaxed) && !sup.is_running(&id_owned) {
                        if let Err(e) = sup.start(&id_owned) {
                            hub_watch.push("studio", format!("auto_restart failed: {e:#}"));
                        }
                    }
                }
            });

        Ok(pid)
    }

    /// Gracefully stop a managed instance (`SIGTERM`, then `SIGKILL` after grace period).
    pub fn stop(&self, instance_id: &str) -> anyhow::Result<bool> {
        let managed = { self.processes.lock().unwrap().remove(instance_id) };
        let Some(managed) = managed else {
            let _ = self.store.mutate_record(instance_id, false, |r| {
                r.runtime.state = "stopped".to_string();
                r.runtime.pid = None;
                r.runtime.telemetry = None;
            });
            return Ok(false);
        };

        managed.stop_requested.store(true, Ordering::Relaxed);
        self.push_studio_log(instance_id, format!("stopping pid {}...", managed.pid));

        // Send SIGTERM on Unix for graceful world shutdown.
        #[cfg(unix)]
        unsafe {
            libc::kill(managed.pid as libc::pid_t, libc::SIGTERM);
        }

        let deadline = Instant::now() + Duration::from_millis(STOP_GRACE_MS);
        loop {
            let done = {
                let mut guard = managed.child.lock().unwrap();
                match guard.as_mut() {
                    Some(ch) => match ch.try_wait() {
                        Ok(Some(_)) => {
                            *guard = None;
                            true
                        }
                        Ok(None) => false,
                        Err(_) => true,
                    },
                    None => true,
                }
            };
            if done {
                break;
            }
            if Instant::now() >= deadline {
                let mut guard = managed.child.lock().unwrap();
                if let Some(ch) = guard.as_mut() {
                    let _ = ch.kill();
                    let _ = ch.wait();
                }
                *guard = None;
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }

        let _ = self.store.mutate_record(instance_id, false, |r| {
            r.runtime.state = "stopped".to_string();
            r.runtime.pid = None;
            r.runtime.telemetry = None;
        });
        self.push_studio_log(instance_id, format!("stopped pid {}", managed.pid));
        Ok(true)
    }

    pub fn restart(self: &Arc<Self>, instance_id: &str) -> anyhow::Result<u32> {
        let _ = self.stop(instance_id)?;
        self.start(instance_id)
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.processes.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.stop(&id);
        }
    }

    /// Run `dmrun run <dme> --headless --fast --ticks 0` to warm `.dmrunc` compiled cache.
    pub fn prewarm(&self, instance_id: &str) -> anyhow::Result<PrewarmResult> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let dmrun_bin = self
            .dmrun_bin()
            .context("dmrun executable not found; pass --dmrun-bin or build dmrun")?;
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        if !worktree.exists() {
            bail!("worktree directory does not exist: {}", worktree.display());
        }

        let dme_arg = resolve_dme_arg(&worktree, &rec.config.dme_path);
        let mut cmd = Command::new(&dmrun_bin);
        cmd.arg("run")
            .arg(&dme_arg)
            .args(["--headless", "--fast", "--ticks", "0"]);
        if rec.config.lenient {
            cmd.arg("--lenient");
        }
        for def in &rec.config.defines {
            let trimmed = def.trim();
            if !trimmed.is_empty() {
                cmd.arg("-D").arg(trimmed);
            }
        }
        cmd.current_dir(&worktree)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let hub = self.log_hub(instance_id);
        hub.push(
            "studio",
            format!("prewarming cache for {} ({})", rec.config.id, rec.config.dme_path),
        );
        let t0 = Instant::now();
        let output = cmd
            .output()
            .with_context(|| format!("spawn prewarm {}", dmrun_bin.display()))?;
        let elapsed_ms = t0.elapsed().as_millis() as u64;
        let code = output.status.code().unwrap_or(1);

        for line in String::from_utf8_lossy(&output.stdout).lines() {
            hub.push("stdout", line.to_string());
        }
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            hub.push("stderr", line.to_string());
        }

        let ok = code == 0;
        let message = if ok {
            format!("prewarm completed in {elapsed_ms} ms")
        } else {
            format!("prewarm exited with code {code} after {elapsed_ms} ms")
        };
        hub.push("studio", message.clone());
        Ok(PrewarmResult {
            ok,
            exit_code: code,
            elapsed_ms,
            message,
        })
    }

    /// Ask a running instance to arm round-end upgrade via `POST /admin/arm-upgrade`,
    /// and record `pending_deploy = true` in instance runtime state.
    pub fn arm_upgrade(&self, instance_id: &str) -> anyhow::Result<ArmUpgradeResult> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let base = instance_http_base(&rec.config);
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(3))
            .build();
        let mut req = agent.post(&format!("{base}/admin/arm-upgrade"));
        if !rec.config.admin_token.trim().is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", rec.config.admin_token.trim()));
        }
        let armed_on_server = match req.call() {
            Ok(resp) => resp.status() < 300,
            Err(_) => false,
        };
        let _ = self.store.mutate_record(instance_id, true, |r| {
            r.runtime.pending_deploy = true;
        });
        let message = if armed_on_server {
            "armed round-end upgrade on target dmrun instance".to_string()
        } else {
            "marked pending_deploy=true (will restart cleanly when players reach 0 or round exits)"
                .to_string()
        };
        self.push_studio_log(instance_id, message.clone());
        Ok(ArmUpgradeResult {
            ok: true,
            armed_on_server,
            pending_deploy: true,
            message,
        })
    }

    /// Poll `/healthz`, `/readyz`, and `/status` for all active instances, updating telemetry
    /// and triggering deferred round-end deploys when the lobby empties.
    pub fn poll_telemetry_tick(self: &Arc<Self>) {
        let active_ids: Vec<String> = self.processes.lock().unwrap().keys().cloned().collect();
        if active_ids.is_empty() {
            return;
        }
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_millis(1200))
            .build();

        for id in active_ids {
            let Some(rec) = self.store.get(&id) else {
                continue;
            };
            let base = instance_http_base(&rec.config);
            let telemetry = poll_instance_telemetry(&agent, &base);
            let prev_boot = rec
                .runtime
                .telemetry
                .as_ref()
                .map(|t| t.boot)
                .unwrap_or(0);

            let mut should_swap = false;
            let _ = self.store.mutate_record(&id, false, |r| {
                if let Some(ref t) = telemetry {
                    if r.runtime.state == "starting" && (t.ready || t.online) {
                        r.runtime.state = "running".to_string();
                    }
                    if r.runtime.pending_deploy {
                        if prev_boot > 0 && t.boot > 0 && t.boot != prev_boot {
                            // Server self-rebooted via armed upgrade.
                            r.runtime.pending_deploy = false;
                        } else if t.online && t.ready && t.players == 0 {
                            should_swap = true;
                        }
                    }
                }
                r.runtime.telemetry = telemetry.clone();
            });

            if should_swap && !self.shutdown.load(Ordering::Relaxed) {
                let _ = self.store.mutate_record(&id, true, |r| {
                    r.runtime.pending_deploy = false;
                    r.runtime.state = "deploying".to_string();
                });
                self.push_studio_log(
                    &id,
                    "round-end deploy: 0 players online, restarting instance to apply update",
                );
                if let Err(e) = self.restart(&id) {
                    self.push_studio_log(&id, format!("round-end deploy restart failed: {e:#}"));
                }
            }
        }
    }

    /// Read lines from `<worktree>/data/logs/runtime.log` (or the latest `runtime*.log`
    /// under `data/logs/`).
    pub fn read_runtime_log(&self, instance_id: &str, tail: usize) -> anyhow::Result<Vec<LogLine>> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        let direct = worktree.join("data/logs/runtime.log");
        let target = if direct.is_file() {
            Some(direct)
        } else {
            find_latest_runtime_log(&worktree.join("data/logs"))
        };
        let Some(log_file) = target else {
            return Ok(Vec::new());
        };
        let raw = std::fs::read_to_string(&log_file)
            .with_context(|| format!("read {}", log_file.display()))?;
        let all: Vec<&str> = raw.lines().collect();
        let start = if tail > 0 && all.len() > tail {
            all.len() - tail
        } else {
            0
        };
        let ts = now_ms();
        Ok(all[start..]
            .iter()
            .enumerate()
            .map(|(i, line)| LogLine {
                seq: (start + i + 1) as u64,
                ts_ms: ts,
                stream: "runtime".to_string(),
                text: (*line).to_string(),
            })
            .collect())
    }
}

/// Build the `Command` used to spawn a managed `dmrun` instance.
pub fn build_run_command(
    dmrun_bin: &Path,
    worktree_dir: &Path,
    config: &InstanceConfig,
) -> Command {
    let dme_arg = resolve_dme_arg(worktree_dir, &config.dme_path);
    let mut cmd = Command::new(dmrun_bin);
    cmd.arg("run")
        .arg(&dme_arg)
        .arg("--http")
        .arg(config.http_port.to_string());

    if let Some(native_port) = config.byond_native_port.filter(|&p| p > 0) {
        cmd.arg("--byond-native").arg(native_port.to_string());
    }
    if let Some(topic_port) = config.byond_topic_port.filter(|&p| p > 0) {
        cmd.arg("--byond-topic").arg(topic_port.to_string());
    }
    if config.lenient {
        cmd.arg("--lenient");
    }
    if config.fast_init {
        cmd.arg("--fast-init");
    } else {
        cmd.arg("--no-fast-init");
    }
    if config.no_cache {
        cmd.arg("--no-cache");
    }
    if config.hot_reload_watch {
        cmd.arg("--watch");
    } else if config.hot_reload {
        cmd.arg("--hot-reload");
    }
    for def in &config.defines {
        let trimmed = def.trim();
        if !trimmed.is_empty() {
            cmd.arg("-D").arg(trimmed);
        }
    }
    let cli_auth_mode = match config.auth_mode.as_str() {
        "pubkey" => "pubkey",
        "email" => "email",
        "email-verify" => "email-verify",
        _ => "legacy",
    };
    cmd.arg("--auth-mode").arg(cli_auth_mode);

    for arg in &config.extra_args {
        cmd.arg(arg);
    }

    cmd.current_dir(worktree_dir);

    if !config.server_name.trim().is_empty() {
        cmd.env("DMRUN_SERVER_NAME", config.server_name.trim());
    }
    if !config.server_desc.trim().is_empty() {
        cmd.env("DMRUN_SERVER_TAGLINE", config.server_desc.trim());
        cmd.env("DMRUN_SERVER_DESC", config.server_desc.trim());
    }
    if !config.server_region.trim().is_empty() {
        cmd.env("DMRUN_SERVER_REGION", config.server_region.trim());
    }
    if !config.server_tags.is_empty() {
        let tags = config
            .server_tags
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        if !tags.is_empty() {
            cmd.env("DMRUN_SERVER_TAGS", tags);
        }
    }
    if !config.public_url.trim().is_empty() {
        cmd.env("DMRUN_PUBLIC_URL", config.public_url.trim());
    }
    if !config.hub_url.trim().is_empty() {
        cmd.env("DMRUN_HUB_URL", config.hub_url.trim());
    }
    if !config.hub_public_key.trim().is_empty() {
        cmd.env("DMRUN_HUB_PUBLIC_KEY", config.hub_public_key.trim());
    }
    if !config.admin_token.trim().is_empty() {
        cmd.env("DMRUN_ADMIN_TOKEN", config.admin_token.trim());
    }
    if !config.bind_addr.trim().is_empty() {
        cmd.env("DMRUN_BIND", config.bind_addr.trim());
    }
    for (k, v) in &config.extra_env {
        if !k.trim().is_empty() {
            cmd.env(k.trim(), v);
        }
    }

    cmd
}

pub fn instance_http_base(config: &InstanceConfig) -> String {
    let host = match config.bind_addr.trim() {
        "" | "0.0.0.0" | "*" => "127.0.0.1".to_string(),
        "::" | "[::]" => "[::1]".to_string(),
        ip if ip.contains(':') && !ip.starts_with('[') => format!("[{ip}]"),
        other => other.to_string(),
    };
    format!("http://{host}:{}", config.http_port)
}

fn resolve_dme_arg(worktree_dir: &Path, dme_path: &str) -> PathBuf {
    let p = Path::new(dme_path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        worktree_dir.join(p)
    }
}

fn poll_instance_telemetry(agent: &ureq::Agent, base: &str) -> Option<LiveTelemetry> {
    let health = get_json_opt(agent, &format!("{base}/healthz"));
    let ready = get_json_opt(agent, &format!("{base}/readyz"));
    let status = get_json_opt(agent, &format!("{base}/status"));
    if health.is_none() && ready.is_none() && status.is_none() {
        return None;
    }

    let uptime_secs = health
        .as_ref()
        .and_then(|v| v.get("uptime_secs"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let boot = health
        .as_ref()
        .and_then(|v| v.get("boot"))
        .and_then(|v| v.as_u64())
        .or_else(|| status.as_ref().and_then(|v| v.get("boot")).and_then(|v| v.as_u64()))
        .unwrap_or(0);

    let is_ready = ready
        .as_ref()
        .and_then(|v| v.get("ready"))
        .and_then(|v| v.as_bool())
        .unwrap_or(status.is_some());
    let phase = ready
        .as_ref()
        .and_then(|v| v.get("phase"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| if is_ready { "ready".into() } else { "booting".into() });
    let players = ready
        .as_ref()
        .and_then(|v| v.get("players"))
        .and_then(|v| v.as_u64())
        .or_else(|| {
            status
                .as_ref()
                .and_then(|v| v.get("players"))
                .and_then(|v| v.as_u64())
        })
        .unwrap_or(0);
    let tick = ready
        .as_ref()
        .and_then(|v| v.get("tick"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let tick_lag_ms = ready
        .as_ref()
        .and_then(|v| v.get("tick_lag_ms"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let world_name = status
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Some(LiveTelemetry {
        online: true,
        ready: is_ready,
        phase,
        players,
        tick,
        tick_lag_ms,
        uptime_secs,
        boot,
        world_name,
        sampled_at_ms: now_ms(),
        raw_status: status,
    })
}

fn get_json_opt(agent: &ureq::Agent, url: &str) -> Option<serde_json::Value> {
    let resp = match agent.get(url).call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(_) => return None,
    };
    let text = resp.into_string().ok()?;
    serde_json::from_str(&text).ok()
}

fn find_latest_runtime_log(logs_dir: &Path) -> Option<PathBuf> {
    if !logs_dir.is_dir() {
        return None;
    }
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut stack = vec![(logs_dir.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let Some(name_s) = name.to_str() else {
                continue;
            };
            if path.is_dir() {
                stack.push((path, depth + 1));
            } else if path.is_file() && name_s.contains("runtime") && name_s.ends_with(".log") {
                if let Ok(mtime) = entry.metadata().and_then(|m| m.modified()) {
                    if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                        best = Some((mtime, path));
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn log_hub_caps_at_2000_and_broadcasts_to_subscribers() {
        let hub = LogHub::new();
        for i in 1..=2050 {
            hub.push("stdout", format!("line-{i}"));
        }
        let snap = hub.snapshot(0, 0);
        assert_eq!(snap.len(), 2000);
        assert_eq!(snap.first().unwrap().text, "line-51");
        assert_eq!(snap.last().unwrap().text, "line-2050");

        let (backlog, rx) = hub.subscribe(5, 0);
        assert_eq!(backlog.len(), 5);
        assert_eq!(backlog.last().unwrap().text, "line-2050");

        hub.push("stderr", "live-event".into());
        let received = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(received.stream, "stderr");
        assert_eq!(received.text, "live-event");
        assert_eq!(received.seq, 2051);
    }

    #[test]
    fn build_run_command_wires_flags_defines_and_env() {
        let cfg = InstanceConfig {
            id: "nova".into(),
            name: "Nova Sector".into(),
            repo_url: String::new(),
            branch: "master".into(),
            dme_path: "tgstation.dme".into(),
            worktree_dir: None,
            auto_pull_interval_mins: 0,
            auto_deploy_mode: "round_end".into(),
            webhook_secret: "sec".into(),
            http_port: 8390,
            bind_addr: "0.0.0.0".into(),
            byond_native_port: Some(8392),
            byond_topic_port: Some(8393),
            lenient: true,
            fast_init: true,
            no_cache: true,
            hot_reload: true,
            hot_reload_watch: true,
            defines: vec!["CBT".into(), "UNIT_TESTS=0".into()],
            auth_mode: "pubkey".into(),
            server_name: "Nova HRP".into(),
            server_desc: "Heavy RP".into(),
            server_region: "AP".into(),
            server_tags: vec!["HRP".into(), "zh".into()],
            public_url: "https://nova.example".into(),
            hub_url: "https://hub.dmrun.org".into(),
            hub_public_key: "abc123".into(),
            admin_token: "adm-secret".into(),
            auto_restart: true,
            extra_args: vec!["--behind-proxy".into()],
            extra_env: BTreeMap::from([("CUSTOM_VAR".into(), "42".into())]),
        };

        let cmd = build_run_command(Path::new("/usr/bin/dmrun"), Path::new("/srv/nova"), &cfg);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"run".into()));
        assert!(args.contains(&"/srv/nova/tgstation.dme".into()));
        assert!(args.contains(&"--http".into()));
        assert!(args.contains(&"8390".into()));
        assert!(args.contains(&"--byond-native".into()));
        assert!(args.contains(&"8392".into()));
        assert!(args.contains(&"--byond-topic".into()));
        assert!(args.contains(&"8393".into()));
        assert!(args.contains(&"--lenient".into()));
        assert!(args.contains(&"--fast-init".into()));
        assert!(args.contains(&"--no-cache".into()));
        assert!(args.contains(&"--watch".into()));
        assert!(args.contains(&"CBT".into()));
        assert!(args.contains(&"--auth-mode".into()));
        assert!(args.contains(&"pubkey".into()));
        assert!(args.contains(&"--behind-proxy".into()));

        let envs: HashMap<String, String> = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(envs.get("DMRUN_SERVER_NAME").map(String::as_str), Some("Nova HRP"));
        assert_eq!(envs.get("DMRUN_SERVER_TAGS").map(String::as_str), Some("HRP,zh"));
        assert_eq!(envs.get("DMRUN_ADMIN_TOKEN").map(String::as_str), Some("adm-secret"));
        assert_eq!(envs.get("DMRUN_HUB_PUBLIC_KEY").map(String::as_str), Some("abc123"));
        assert_eq!(envs.get("CUSTOM_VAR").map(String::as_str), Some("42"));
    }
}
