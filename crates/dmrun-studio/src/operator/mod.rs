//! Operator Native-TGS Control Plane: multi-instance persistence, Git sync & PR test-merges,
//! sandboxed visual config editing, live process supervision, and background schedulers.

pub mod config_files;
pub mod git;
pub mod store;
pub mod supervisor;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::Serialize;

use crate::now_ms;

use self::git::{GitRollbackResult, GitStatusInfo, GitSyncResult};
use self::store::{InstanceView, Store};
use self::supervisor::{ArmUpgradeResult, PrewarmResult, Supervisor};

/// Combined result returned by `deploy_instance` (`sync -> prewarm -> arm/restart`).
#[derive(Clone, Debug, Serialize)]
pub struct DeployResult {
    pub ok: bool,
    pub mode: String,
    pub sync: Option<GitSyncResult>,
    pub prewarm: Option<PrewarmResult>,
    pub arm_upgrade: Option<ArmUpgradeResult>,
    pub restarted_pid: Option<u32>,
    pub message: String,
}

/// High-level Operator coordinator wiring Store + Git + ConfigFiles + Supervisor + background loops.
pub struct OperatorManager {
    pub store: Arc<Store>,
    pub supervisor: Arc<Supervisor>,
    shutdown: Arc<AtomicBool>,
    scheduler_thread: Mutex<Option<JoinHandle<()>>>,
}

impl OperatorManager {
    pub fn new(
        data_dir: PathBuf,
        dmrun_bin: Option<PathBuf>,
        shutdown: Arc<AtomicBool>,
        enable_background_loops: bool,
    ) -> anyhow::Result<Arc<Self>> {
        let store = Arc::new(Store::open(&data_dir)?);
        let supervisor = Arc::new(Supervisor::new(
            Arc::clone(&store),
            dmrun_bin,
            Arc::clone(&shutdown),
        ));
        let mgr = Arc::new(Self {
            store,
            supervisor,
            shutdown,
            scheduler_thread: Mutex::new(None),
        });

        if enable_background_loops {
            let mgr_bg = Arc::clone(&mgr);
            let handle = thread::Builder::new()
                .name("studio-operator-bg".to_string())
                .spawn(move || mgr_bg.background_loop())?;
            *mgr.scheduler_thread.lock().unwrap() = Some(handle);
        }

        Ok(mgr)
    }

    pub fn shutdown_and_join(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.supervisor.stop_all();
        if let Some(handle) = self.scheduler_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
    }

    /// Background loop:
    /// - Polls live telemetry every ~3 seconds for running instances
    /// - Checks due auto-pull schedules every ~30 seconds
    fn background_loop(self: Arc<Self>) {
        let mut last_telemetry = Instant::now() - Duration::from_secs(10);
        let mut last_autopull_check = Instant::now();
        while !self.shutdown.load(Ordering::Relaxed) {
            if last_telemetry.elapsed() >= Duration::from_secs(3) {
                self.supervisor.poll_telemetry_tick();
                last_telemetry = Instant::now();
            }
            if last_autopull_check.elapsed() >= Duration::from_secs(30) {
                self.run_due_auto_pulls();
                last_autopull_check = Instant::now();
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn run_due_auto_pulls(&self) {
        let now = now_ms();
        let records = self.store.list_records();
        for rec in records {
            if self.shutdown.load(Ordering::Relaxed) {
                break;
            }
            if rec.config.auto_pull_interval_mins == 0 || rec.config.repo_url.trim().is_empty() {
                continue;
            }
            let interval_ms = u64::from(rec.config.auto_pull_interval_mins) * 60_000;
            let last = rec.runtime.last_pull_at_ms.unwrap_or(0);
            if now.saturating_sub(last) < interval_ms {
                continue;
            }
            let id = rec.config.id.clone();
            self.supervisor
                .push_studio_log(&id, "auto-pull timer triggered; syncing git repository...");
            match self.sync_git(&id) {
                Ok(sync_res) => {
                    let changed = sync_res
                        .previous_commit
                        .as_deref()
                        .is_none_or(|prev| prev != sync_res.commit);
                    if changed && rec.config.auto_deploy_mode != "manual" {
                        let _ = self.deploy_after_sync(&id, &rec.config.auto_deploy_mode, Some(sync_res));
                    }
                }
                Err(e) => {
                    self.supervisor
                        .push_studio_log(&id, format!("auto-pull failed: {e:#}"));
                }
            }
        }
    }

    /// Inspect live git worktree status for `instance_id` and sync cached runtime metadata.
    pub fn git_status(&self, instance_id: &str) -> anyhow::Result<GitStatusInfo> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        let status = git::inspect_repo_status(&worktree);
        let _ = self.store.mutate_record(instance_id, false, |r| {
            if status.initialized {
                r.runtime.git_commit = status.commit.clone();
                r.runtime.git_branch = status.branch.clone();
                r.runtime.git_dirty = status.dirty;
            }
        });
        Ok(status)
    }

    /// Sync git branch & enabled PR test-merges, persisting updated commits & merge statuses.
    pub fn sync_git(&self, instance_id: &str) -> anyhow::Result<GitSyncResult> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        if rec.config.repo_url.trim().is_empty() {
            bail!("instance '{instance_id}' has no repo_url configured");
        }
        let worktree = self.store.resolve_worktree_dir(&rec.config);
        self.supervisor.push_studio_log(
            instance_id,
            format!(
                "syncing {} (branch={}, {} test-merges)",
                rec.config.repo_url,
                rec.config.branch,
                rec.test_merges.iter().filter(|t| t.enabled).count()
            ),
        );

        let res = git::sync_instance(
            &worktree,
            &rec.config.repo_url,
            &rec.config.branch,
            &rec.test_merges,
            rec.runtime.git_commit.as_deref(),
        )?;

        let pulled_at = now_ms();
        let _ = self.store.mutate_record(instance_id, true, |r| {
            if let Some(ref prev) = res.previous_commit {
                if prev != &res.commit {
                    r.runtime.previous_commit = Some(prev.clone());
                }
            }
            r.runtime.git_commit = Some(res.commit.clone());
            r.runtime.git_branch = Some(res.branch.clone());
            r.runtime.git_dirty = false;
            r.runtime.last_pull_at_ms = Some(pulled_at);
            for mr in &res.merge_results {
                if let Some(tm) = r
                    .test_merges
                    .iter_mut()
                    .find(|t| t.pr_number == mr.pr_number)
                {
                    tm.commit_sha = mr.commit_sha.clone();
                    tm.last_status = mr.status.clone();
                    tm.last_message = mr.message.clone();
                }
            }
        });

        self.supervisor
            .push_studio_log(instance_id, res.message.clone());
        Ok(res)
    }

    /// Roll back an instance worktree to `target_commit` (or its recorded `previous_commit`).
    pub fn rollback_git(
        &self,
        instance_id: &str,
        target_commit: Option<&str>,
    ) -> anyhow::Result<GitRollbackResult> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let commit = target_commit
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| rec.runtime.previous_commit.clone())
            .context("no target commit provided and no previous_commit recorded")?;

        let worktree = self.store.resolve_worktree_dir(&rec.config);
        let res = git::rollback_instance(&worktree, &commit)?;

        let _ = self.store.mutate_record(instance_id, true, |r| {
            r.runtime.previous_commit = res.previous_commit.clone();
            r.runtime.git_commit = Some(res.commit.clone());
            r.runtime.git_dirty = false;
        });
        self.supervisor
            .push_studio_log(instance_id, res.message.clone());
        Ok(res)
    }

    /// Execute full deploy pipeline: git sync (when repo_url configured) -> prewarm ->
    /// immediate restart OR round-end arm-upgrade / deferred swap.
    pub fn deploy_instance(
        &self,
        instance_id: &str,
        mode_override: Option<&str>,
    ) -> anyhow::Result<DeployResult> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        let mode = mode_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(rec.config.auto_deploy_mode.as_str())
            .to_string();
        store::validate_deploy_mode(&mode)?;

        let sync_res = if !rec.config.repo_url.trim().is_empty() {
            Some(self.sync_git(instance_id)?)
        } else {
            None
        };
        self.deploy_after_sync(instance_id, &mode, sync_res)
    }

    fn deploy_after_sync(
        &self,
        instance_id: &str,
        mode: &str,
        sync_res: Option<GitSyncResult>,
    ) -> anyhow::Result<DeployResult> {
        // Attempt cache prewarm if dmrun binary is available (non-fatal if not configured).
        let prewarm = if self.supervisor.dmrun_bin().is_some() {
            match self.supervisor.prewarm(instance_id) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.supervisor
                        .push_studio_log(instance_id, format!("prewarm skipped/error: {e:#}"));
                    None
                }
            }
        } else {
            None
        };

        let running = self.supervisor.is_running(instance_id);
        match mode {
            "immediate" => {
                let pid = if running {
                    Some(self.supervisor.restart(instance_id)?)
                } else {
                    Some(self.supervisor.start(instance_id)?)
                };
                Ok(DeployResult {
                    ok: true,
                    mode: mode.to_string(),
                    sync: sync_res,
                    prewarm,
                    arm_upgrade: None,
                    restarted_pid: pid,
                    message: format!(
                        "immediate deploy complete (pid={})",
                        pid.map(|p| p.to_string()).unwrap_or_else(|| "none".into())
                    ),
                })
            }
            "round_end" => {
                if running {
                    let arm = self.supervisor.arm_upgrade(instance_id)?;
                    Ok(DeployResult {
                        ok: true,
                        mode: mode.to_string(),
                        sync: sync_res,
                        prewarm,
                        arm_upgrade: Some(arm),
                        restarted_pid: None,
                        message: "round-end deploy staged (prewarmed & armed)".to_string(),
                    })
                } else {
                    Ok(DeployResult {
                        ok: true,
                        mode: mode.to_string(),
                        sync: sync_res,
                        prewarm,
                        arm_upgrade: None,
                        restarted_pid: None,
                        message: "sync & prewarm complete (instance is stopped)".to_string(),
                    })
                }
            }
            _ => Ok(DeployResult {
                ok: true,
                mode: mode.to_string(),
                sync: sync_res,
                prewarm,
                arm_upgrade: None,
                restarted_pid: None,
                message: "manual deploy synced & prewarmed (restart manually to activate)".to_string(),
            }),
        }
    }

    pub fn delete_instance(&self, instance_id: &str) -> anyhow::Result<bool> {
        let _ = self.supervisor.stop(instance_id);
        self.store.delete(instance_id)
    }

    pub fn get_view(&self, instance_id: &str) -> Option<InstanceView> {
        self.store.get_view(instance_id)
    }

    /// Handle a verified GitHub webhook event for `instance_id`.
    pub fn handle_github_webhook_event(
        &self,
        instance_id: &str,
        event_name: &str,
        payload: &serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        let rec = self
            .store
            .get(instance_id)
            .with_context(|| format!("instance '{instance_id}' not found"))?;
        match event_name {
            "ping" => Ok(serde_json::json!({
                "ok": true,
                "event": "ping",
                "instance_id": instance_id,
                "action": "pong",
            })),
            "push" => {
                let expected_ref = format!("refs/heads/{}", rec.config.branch);
                let got_ref = payload.get("ref").and_then(|v| v.as_str()).unwrap_or("");
                if !got_ref.is_empty() && got_ref != expected_ref {
                    return Ok(serde_json::json!({
                        "ok": true,
                        "event": "push",
                        "instance_id": instance_id,
                        "action": "ignored",
                        "reason": format!("ref '{got_ref}' does not match branch '{expected_ref}'"),
                    }));
                }
                if rec.config.repo_url.trim().is_empty() {
                    return Ok(serde_json::json!({
                        "ok": true,
                        "event": "push",
                        "instance_id": instance_id,
                        "action": "ignored",
                        "reason": "instance has no repo_url configured",
                    }));
                }
                let deploy = self.deploy_instance(instance_id, None)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "event": "push",
                    "instance_id": instance_id,
                    "action": "deployed",
                    "deploy": deploy,
                }))
            }
            "pull_request" => {
                let pr_num = payload
                    .get("number")
                    .and_then(|v| v.as_u64())
                    .or_else(|| {
                        payload
                            .get("pull_request")
                            .and_then(|pr| pr.get("number"))
                            .and_then(|v| v.as_u64())
                    });
                let matched = pr_num.is_some_and(|n| {
                    rec.test_merges
                        .iter()
                        .any(|tm| tm.enabled && tm.pr_number == n)
                });
                if !matched {
                    return Ok(serde_json::json!({
                        "ok": true,
                        "event": "pull_request",
                        "instance_id": instance_id,
                        "action": "ignored",
                        "reason": "PR is not an enabled test-merge on this instance",
                    }));
                }
                let sync = self.sync_git(instance_id)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "event": "pull_request",
                    "instance_id": instance_id,
                    "action": "synced",
                    "sync": sync,
                }))
            }
            other => Ok(serde_json::json!({
                "ok": true,
                "event": other,
                "instance_id": instance_id,
                "action": "ignored",
            })),
        }
    }
}
