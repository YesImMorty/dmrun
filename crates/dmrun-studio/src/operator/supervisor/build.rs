use super::*;
use crate::operator::git;
use sha2::{Digest, Sha256};
use std::ffi::OsString;

const BUILD_LIMIT: Duration = Duration::from_secs(30 * 60);
const OUTPUT_GRACE: Duration = Duration::from_secs(5);
const MAX_BUILD_LINE_BYTES: usize = 16 * 1024;

impl Supervisor {
    /// Build a staged candidate before prewarm so a failing build never reaches a drain.
    /// Caller holds the deployment lock.
    pub(super) fn build_candidate(&self, rec: &InstanceRecord) -> anyhow::Result<()> {
        if rec.config.build_command.is_empty() || rec.runtime.deployment.candidate_commit.is_none() {
            return Ok(());
        }
        let dir = self.store.candidate_dir(&rec.config)?;
        let _candidate = lock_checkout(&dir, false)?;
        let result = run_build(
            &self.log_hub(&rec.config.id),
            &rec.config,
            &dir,
            "candidate",
            BUILD_LIMIT,
            &self.shutdown,
        );
        if let Err(error) = &result {
            self.push_studio_log(&rec.config.id, format!("build failed: {error:#}"));
            self.store.mutate_record(&rec.config.id, true, |r| {
                r.runtime.deployment.transition("failed", Some("build_failed"));
            })?;
        }
        result.context("build failed after sync, activation cancelled")
    }

    /// Bring build outputs in the live checkout up to date with its revision before a launch.
    pub(super) fn build_live(&self, config: &InstanceConfig, worktree: &Path) -> anyhow::Result<()> {
        if config.build_command.is_empty() {
            return Ok(());
        }
        let layout = git::Layout::of(config);
        let stamp = build_stamp(
            git::inspect_repo_status(worktree, &layout).commit.as_deref(),
            &config.build_command,
        );
        let current = self.store.get(&config.id).and_then(|r| r.runtime.build_stamp);
        if current.as_deref() == Some(stamp.as_str()) {
            return Ok(());
        }
        // A partial build leaves outputs for no revision, so a rollback rebuilds too.
        self.store.mutate_record(&config.id, true, |r| r.runtime.build_stamp = None)?;
        run_build(
            &self.log_hub(&config.id),
            config,
            worktree,
            "live",
            BUILD_LIMIT,
            &self.shutdown,
        )
        .context("build failed before startup")?;
        self.store.mutate_record(&config.id, true, |r| r.runtime.build_stamp = Some(stamp))?;
        Ok(())
    }
}

fn build_stamp(commit: Option<&str>, argv: &[String]) -> String {
    let mut hash = Sha256::new();
    hash.update(commit.unwrap_or_default());
    for arg in argv {
        hash.update([0]);
        hash.update(arg);
    }
    format!("{:x}", hash.finalize())
}

fn is_allowed_host_env_key(key: &str) -> bool {
    if crate::rbac::is_sensitive_env_key(key) {
        return false;
    }
    let upper = key.to_ascii_uppercase();
    if upper.starts_with("DMRUN_") {
        return false;
    }
    if upper.starts_with("LC_") {
        return true;
    }
    if matches!(
        upper.as_str(),
        "PATH"
            | "HOME"
            | "USER"
            | "LOGNAME"
            | "SHELL"
            | "LANG"
            | "TZ"
            | "TMPDIR"
            | "TEMP"
            | "TMP"
            | "XDG_CACHE_HOME"
            | "XDG_CONFIG_HOME"
            | "XDG_DATA_HOME"
            | "CARGO_HOME"
            | "RUSTUP_HOME"
            | "TERM"
    ) {
        return true;
    }
    #[cfg(windows)]
    {
        matches!(
            upper.as_str(),
            "SYSTEMROOT"
                | "WINDIR"
                | "COMSPEC"
                | "PATHEXT"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "PROGRAMDATA"
                | "PROGRAMFILES"
                | "PROGRAMFILES(X86)"
                | "USERPROFILE"
                | "HOMEDRIVE"
                | "HOMEPATH"
                | "NUMBER_OF_PROCESSORS"
                | "PROCESSOR_ARCHITECTURE"
                | "OS"
                | "COMPUTERNAME"
        )
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn resolve_build_program(dir: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    let has_sep = raw.contains('/') || raw.contains('\\');
    let has_prefix_or_root = p.is_absolute()
        || p.has_root()
        || matches!(p.components().next(), Some(std::path::Component::Prefix(_)));
    if has_prefix_or_root || !has_sep {
        return p.to_path_buf();
    }
    // Normalize relative path separators and redundant '.' components so
    // checkout-relative scripts like "./tools/build.cmd" work cleanly on Windows.
    let mut out = dir.to_path_buf();
    for seg in raw.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn pump_build_output(pipe: Box<dyn Read + Send>, hub: &LogHub) {
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::with_capacity(256);
    loop {
        line.clear();
        let mut saw_newline = false;
        let mut eof = false;
        while line.len() < MAX_BUILD_LINE_BYTES {
            let chunk = match reader.fill_buf() {
                Ok([]) => {
                    eof = true;
                    break;
                }
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    eof = true;
                    break;
                }
            };
            let remaining = MAX_BUILD_LINE_BYTES - line.len();
            let capped = &chunk[..chunk.len().min(remaining)];
            if let Some(pos) = capped.iter().position(|&b| b == b'\n') {
                line.extend_from_slice(&capped[..pos]);
                reader.consume(pos + 1);
                saw_newline = true;
                break;
            }
            let take = capped.len();
            line.extend_from_slice(capped);
            reader.consume(take);
        }
        if !line.is_empty() || saw_newline {
            if (saw_newline || eof) && line.ends_with(b"\r") {
                line.pop();
            }
            hub.push("build", String::from_utf8_lossy(&line).into_owned());
        }
        if eof {
            break;
        }
    }
}

#[cfg(unix)]
fn child_exited_without_reaping(pid: u32) -> std::io::Result<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: P_PID + WEXITED | WNOHANG | WNOWAIT peeks at our direct child without
    // reaping it, keeping its PID and PGID reserved until child.wait() is called.
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(err);
    }
    // SAFETY: waitid succeeded with WEXITED | WNOHANG | WNOWAIT; si_pid is 0 if still running.
    let exited_pid = unsafe { info.si_pid() };
    Ok(exited_pid != 0)
}

fn run_build(
    hub: &Arc<LogHub>,
    config: &InstanceConfig,
    dir: &Path,
    stage: &str,
    limit: Duration,
    shutdown: &AtomicBool,
) -> anyhow::Result<()> {
    let dir = crate::strip_windows_verbatim_prefix(
        dir.canonicalize().context("resolve build directory")?,
    );
    let layout = git::Layout::of(config);
    let status = git::inspect_repo_status(&dir, &layout);
    let before = if status.initialized {
        git::tracked_changes(&dir, &layout)?
    } else {
        Vec::new()
    };
    let mut env = vec![
        ("DMRUN_STUDIO_INSTANCE", config.id.clone()),
        ("DMRUN_STUDIO_CHECKOUT", dir.to_string_lossy().into_owned()),
        ("DMRUN_STUDIO_BUILD_STAGE", stage.to_string()),
        ("DMRUN_STUDIO_DME", config.dme_path.clone()),
        ("DMRUN_STUDIO_BRANCH", config.branch.clone()),
    ];
    if let Some(commit) = &status.commit {
        env.push(("DMRUN_STUDIO_COMMIT", commit.clone()));
    }
    let program_label = config.build_command.first().map(String::as_str).unwrap_or("");
    let arg_count = config.build_command.len().saturating_sub(1);
    hub.push(
        "studio",
        if arg_count == 0 {
            format!("building {stage} checkout: {program_label}")
        } else {
            format!("building {stage} checkout: {program_label} (+{arg_count} arg(s))")
        },
    );
    let started = Instant::now();
    let hook_result = run_hook(&config.build_command, &dir, &env, hub, limit, shutdown);
    if status.initialized {
        let added: Vec<String> = git::tracked_changes(&dir, &layout)?
            .into_iter()
            .filter(|p| !before.contains(p))
            .collect();
        if !added.is_empty() {
            if let Err(revert_err) = git::revert_tracked_paths(&dir, &added) {
                hub.push(
                    "studio",
                    format!(
                        "failed to revert build-dirtied tracked files ({}): {revert_err:#}",
                        added.join(", ")
                    ),
                );
            }
            if hook_result.is_ok() {
                bail!("build changed tracked files: {}", added.join(", "));
            }
        }
    }
    hook_result?;
    hub.push("studio", format!("build finished in {} ms", started.elapsed().as_millis()));
    Ok(())
}

fn run_hook(
    argv: &[String],
    dir: &Path,
    env: &[(&str, String)],
    hub: &Arc<LogHub>,
    limit: Duration,
    shutdown: &AtomicBool,
) -> anyhow::Result<()> {
    run_hook_with_host_env(argv, dir, std::env::vars_os(), env, hub, limit, shutdown)
}

fn run_hook_with_host_env<I>(
    argv: &[String],
    dir: &Path,
    host_env: I,
    env: &[(&str, String)],
    hub: &Arc<LogHub>,
    limit: Duration,
    shutdown: &AtomicBool,
) -> anyhow::Result<()>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    if shutdown.load(Ordering::Relaxed) {
        bail!("build cancelled: supervisor is shutting down");
    }
    let dir = crate::strip_windows_verbatim_prefix(
        dir.canonicalize().context("resolve build directory")?,
    );
    let (program, args) = argv.split_first().context("empty build command")?;
    let program = resolve_build_program(&dir, program);
    let mut cmd = Command::new(&program);
    cmd.args(args)
        .current_dir(&dir)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in host_env {
        if key.to_str().is_some_and(is_allowed_host_env_key) {
            cmd.env(key, value);
        }
    }
    for (key, value) in env {
        cmd.env(key, value);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    let (mut child, job) = crate::job::spawn(&mut cmd)
        .with_context(|| format!("spawn build command {}", program.display()))?;
    #[cfg(not(windows))]
    let mut child = cmd
        .spawn()
        .with_context(|| format!("spawn build command {}", program.display()))?;

    let (done_tx, done_rx) = mpsc::channel();
    for pipe in [
        child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
        child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let (hub, done) = (hub.clone(), done_tx.clone());
        thread::spawn(move || {
            pump_build_output(pipe, &hub);
            let _ = done.send(());
        });
    }
    drop(done_tx);

    let deadline = Instant::now() + limit;
    enum WaitResult {
        Exited(std::process::ExitStatus),
        TimedOut,
        Shutdown,
    }

    #[cfg(unix)]
    let outcome = {
        let pid = child.id();
        let stop_reason = loop {
            if shutdown.load(Ordering::Relaxed) {
                break Some(false);
            }
            if child_exited_without_reaping(pid)? {
                break None;
            }
            if Instant::now() >= deadline {
                break Some(true);
            }
            thread::sleep(Duration::from_millis(50));
        };
        // Kill the dedicated process group BEFORE reaping child.wait() so pid/pgid
        // remains reserved by the kernel and cannot be reused by an unrelated process.
        let pgid = pid as libc::pid_t;
        if pgid > 0 {
            // SAFETY: child ran with process_group(0) and has not been reaped yet.
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGKILL);
            }
        }
        let status = child.wait()?;
        match stop_reason {
            None => WaitResult::Exited(status),
            Some(true) => WaitResult::TimedOut,
            Some(false) => WaitResult::Shutdown,
        }
    };

    #[cfg(not(unix))]
    let outcome = {
        let outcome = loop {
            if shutdown.load(Ordering::Relaxed) {
                break WaitResult::Shutdown;
            }
            if let Some(status) = child.try_wait()? {
                break WaitResult::Exited(status);
            }
            if Instant::now() >= deadline {
                break WaitResult::TimedOut;
            }
            thread::sleep(Duration::from_millis(50));
        };
        #[cfg(windows)]
        drop(job);
        if !matches!(outcome, WaitResult::Exited(_)) {
            let _ = child.kill();
            let _ = child.wait();
        }
        outcome
    };

    let grace = Instant::now() + OUTPUT_GRACE;
    while done_rx
        .recv_timeout(grace.saturating_duration_since(Instant::now()))
        .is_ok()
    {}

    match outcome {
        WaitResult::Shutdown => bail!("build cancelled: supervisor is shutting down"),
        WaitResult::TimedOut => bail!("build timed out after {} s", limit.as_secs()),
        WaitResult::Exited(s) if !s.success() => bail!(
            "build exited with code {}",
            s.code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".into())
        ),
        WaitResult::Exited(_) => Ok(()),
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn resolve_build_program_normalizes_relative_paths_and_preserves_bare_commands() {
        let dir = Path::new("/srv/checkout");
        assert_eq!(resolve_build_program(dir, "npm"), PathBuf::from("npm"));
        assert_eq!(
            resolve_build_program(dir, "./tools/build.cmd"),
            dir.join("tools").join("build.cmd")
        );
        assert_eq!(
            resolve_build_program(dir, r".\tools\build.cmd"),
            dir.join("tools").join("build.cmd")
        );
        assert_eq!(
            resolve_build_program(dir, "./build.sh"),
            dir.join("build.sh")
        );
        assert_eq!(
            resolve_build_program(dir, "/usr/bin/make"),
            PathBuf::from("/usr/bin/make")
        );
    }

    #[test]
    fn allowlist_strips_host_secrets_and_dmrun_env() {
        assert!(is_allowed_host_env_key("PATH"));
        assert!(is_allowed_host_env_key("HOME"));
        assert!(is_allowed_host_env_key("LC_ALL"));
        assert!(is_allowed_host_env_key("CARGO_HOME"));
        assert!(!is_allowed_host_env_key("GITHUB_TOKEN"));
        assert!(!is_allowed_host_env_key("SSH_AUTH_SOCK"));
        assert!(!is_allowed_host_env_key("DMRUN_ADMIN_TOKEN"));
        assert!(!is_allowed_host_env_key("DMRUN_STUDIO_TOKEN"));
        assert!(!is_allowed_host_env_key("DMRUN_ANYTHING"));
        assert!(!is_allowed_host_env_key("AWS_SECRET_ACCESS_KEY"));
        assert!(!is_allowed_host_env_key("LC_AUTH_TOKEN"));
    }

    #[test]
    fn stamp_follows_revision_and_command() {
        let cmd = vec!["sh".into(), "-c".into(), "make".into()];
        let cmd2 = vec!["sh".into(), "-c".into(), "make all".into()];
        assert_eq!(build_stamp(Some("a"), &cmd), build_stamp(Some("a"), &cmd));
        assert_ne!(build_stamp(Some("a"), &cmd), build_stamp(Some("b"), &cmd));
        assert_ne!(build_stamp(Some("a"), &cmd), build_stamp(Some("a"), &cmd2));
        assert_ne!(
            build_stamp(None, &["ab".into()]),
            build_stamp(None, &["a".into(), "b".into()])
        );
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    fn argv(script: &str) -> Vec<String> {
        vec!["sh".into(), "-c".into(), script.into()]
    }

    #[test]
    fn hook_streams_output_and_reports_failure() {
        let dir = tempfile::tempdir().unwrap();
        let hub = Arc::new(LogHub::new());
        let shutdown = AtomicBool::new(false);
        let env = [("DMRUN_STUDIO_BUILD_STAGE", "live".to_string())];
        run_hook(
            &argv("echo out-$DMRUN_STUDIO_BUILD_STAGE; echo err >&2; pwd > where"),
            dir.path(),
            &env,
            &hub,
            BUILD_LIMIT,
            &shutdown,
        )
        .unwrap();
        let lines: Vec<String> = hub
            .snapshot(10, 0)
            .into_iter()
            .map(|l| format!("{}:{}", l.stream, l.text))
            .collect();
        assert!(lines.contains(&"build:out-live".to_string()), "{lines:?}");
        assert!(lines.contains(&"build:err".to_string()), "{lines:?}");
        let cwd = fs::read_to_string(dir.path().join("where")).unwrap();
        assert_eq!(
            Path::new(cwd.trim()).canonicalize().unwrap(),
            dir.path().canonicalize().unwrap()
        );

        let error = run_hook(&argv("exit 7"), dir.path(), &[], &hub, BUILD_LIMIT, &shutdown).unwrap_err();
        assert!(error.to_string().contains("code 7"), "{error:#}");
    }

    #[test]
    fn hook_strips_secret_host_env_vars_while_preserving_path_and_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let clean_dir = crate::strip_windows_verbatim_prefix(dir.path().canonicalize().unwrap());
        let hub = Arc::new(LogHub::new());
        let shutdown = AtomicBool::new(false);
        let mut host_env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        host_env.push(("GITHUB_TOKEN".into(), "ghp_super_secret".into()));
        host_env.push(("SSH_AUTH_SOCK".into(), "/tmp/agent.sock".into()));
        host_env.push(("DMRUN_ADMIN_TOKEN".into(), "admin-secret".into()));
        host_env.push(("AWS_SECRET_ACCESS_KEY".into(), "aws-secret".into()));
        let extra = [(
            "DMRUN_STUDIO_CHECKOUT",
            clean_dir.to_string_lossy().into_owned(),
        )];
        let script = r#"
            set -e
            test -z "$GITHUB_TOKEN"
            test -z "$SSH_AUTH_SOCK"
            test -z "$DMRUN_ADMIN_TOKEN"
            test -z "$AWS_SECRET_ACCESS_KEY"
            test -n "$PATH"
            printf '%s' "$DMRUN_STUDIO_CHECKOUT" > checkout.txt
        "#;
        run_hook_with_host_env(&argv(script), dir.path(), host_env, &extra, &hub, BUILD_LIMIT, &shutdown)
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("checkout.txt")).unwrap(),
            clean_dir.to_string_lossy()
        );
    }

    #[test]
    fn hook_handles_non_utf8_and_oversized_lines_without_dropping_output() {
        let dir = tempfile::tempdir().unwrap();
        let hub = Arc::new(LogHub::new());
        let shutdown = AtomicBool::new(false);
        let script = r#"
            printf 'bad-\377\376-bytes\n'
            head -c 40000 /dev/zero | tr '\0' 'A'
            printf '\nafter-big-line\n'
        "#;
        run_hook(&argv(script), dir.path(), &[], &hub, BUILD_LIMIT, &shutdown).unwrap();
        let lines: Vec<String> = hub.snapshot(50, 0).into_iter().map(|l| l.text).collect();
        assert!(lines.iter().any(|l| l.starts_with("bad-") && l.ends_with("-bytes")), "{lines:?}");
        assert!(lines.iter().all(|l| l.len() <= MAX_BUILD_LINE_BYTES + 8), "line exceeded cap");
        assert!(lines.iter().any(|l| l == "after-big-line"), "{lines:?}");
    }

    #[test]
    fn timeout_stops_the_whole_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let hub = Arc::new(LogHub::new());
        let shutdown = AtomicBool::new(false);
        let started = Instant::now();
        let error = run_hook(
            &argv("sleep 30 & echo $! > bg; wait"),
            dir.path(),
            &[],
            &hub,
            Duration::from_millis(300),
            &shutdown,
        )
        .unwrap_err();
        assert!(error.to_string().contains("timed out"), "{error:#}");
        assert!(started.elapsed() < Duration::from_secs(10));
        let pid: i32 = fs::read_to_string(dir.path().join("bg")).unwrap().trim().parse().unwrap();
        let gone = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(20));
            // SAFETY: signal 0 only checks whether the process still exists.
            unsafe { libc::kill(pid, 0) != 0 }
        });
        assert!(gone, "background child of the hook survived");
    }

    #[test]
    fn shutdown_aborts_running_hook_and_kills_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let hub = Arc::new(LogHub::new());
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = shutdown.clone();
        let bg_file = dir.path().join("bg");
        let waiter = thread::spawn(move || {
            for _ in 0..100 {
                if bg_file.is_file() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let error = run_hook(
            &argv("sleep 30 & echo $! > bg; wait"),
            dir.path(),
            &[],
            &hub,
            Duration::from_secs(30),
            &shutdown,
        )
        .unwrap_err();
        waiter.join().unwrap();
        assert!(error.to_string().contains("shutting down"), "{error:#}");
        assert!(started.elapsed() < Duration::from_secs(10));
        let pid: i32 = fs::read_to_string(dir.path().join("bg")).unwrap().trim().parse().unwrap();
        let gone = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(20));
            // SAFETY: signal 0 only checks whether the process still exists.
            unsafe { libc::kill(pid, 0) != 0 }
        });
        assert!(gone, "background child survived shutdown");
    }
}
