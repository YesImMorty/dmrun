//! Developer Studio backend APIs:
//! - Workspace & toolchain discovery, visual round archives and deterministic replay verification
//! - Live hot-reload & profiler HTTP proxy forwarding instance `admin_token`
//! - Isolated inline DM & Stock BYOND differential repro runner with strict 10s timeout

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

use crate::operator::config_files::unified_diff_summary;
use crate::operator::store::Store;
use crate::operator::supervisor::instance_http_base;
use crate::{detect_dmrun_bin, find_on_path, is_executable_file, platform_bin_name, StudioResponse};

pub(crate) mod replays;

const REPRO_TIMEOUT: Duration = Duration::from_secs(10);
const PROXY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Serialize)]
pub struct ToolPresence {
    pub available: bool,
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ByondPresence {
    pub available: bool,
    pub dream_maker: Option<String>,
    pub dream_daemon: Option<String>,
    pub version: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolchainReport {
    pub ok: bool,
    pub workspace_root: String,
    pub dmrun: ToolPresence,
    pub dmrun_lsp: ToolPresence,
    pub dmrun_dap: ToolPresence,
    pub dmrun_pack: ToolPresence,
    pub dm_cli: ToolPresence,
    pub byond: ByondPresence,
    pub vscode_extension: ToolPresence,
    pub dme_files: Vec<String>,
    pub replay_files: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ByondBinaries {
    pub dm: PathBuf,
    pub dd: PathBuf,
    pub version: Option<String>,
}

fn default_repro_ticks() -> u64 {
    2
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReproRequest {
    pub code: String,
    #[serde(default)]
    pub vs_byond: bool,
    #[serde(default = "default_repro_ticks")]
    pub ticks: u64,
    #[serde(default)]
    pub vm: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReproResponse {
    pub ok: bool,
    pub dmrun_log: String,
    pub byond_log: Option<String>,
    #[serde(rename = "match")]
    pub matched: Option<bool>,
    pub diff_lines: Vec<String>,
    pub dmrun_ms: u64,
    pub byond_ms: Option<u64>,
    pub byond_available: bool,
    pub dmrun_exit_code: i32,
    pub dmrun_stderr: String,
    pub byond_stderr: Option<String>,
    pub timed_out: bool,
}

/// Detect available DMRun developer tools, Stock BYOND binaries, worlds and replay files.
pub fn detect_toolchain(workspace_root: &Path, configured_dmrun: Option<&Path>) -> ToolchainReport {
    let root = crate::canonicalize_clean(workspace_root);
    let dmrun_path = detect_dmrun_bin(configured_dmrun, &root);
    let lsp_path = detect_workspace_binary(&root, "dmrun-lsp");
    let dap_path = detect_workspace_binary(&root, "dmrun-dap");
    let pack_path = detect_workspace_binary(&root, "dmrun-pack");
    let dm_cli_path = {
        let cand = root.join("dm");
        is_executable_file(&cand).then_some(cand)
    };
    let vscode_dir = root.join("tools/vscode-dmrun");
    let vscode_presence = ToolPresence {
        available: vscode_dir.is_dir(),
        path: vscode_dir
            .is_dir()
            .then(|| vscode_dir.to_string_lossy().into_owned()),
    };

    let byond = match find_byond() {
        Some(b) => ByondPresence {
            available: true,
            dream_maker: Some(b.dm.to_string_lossy().into_owned()),
            dream_daemon: Some(b.dd.to_string_lossy().into_owned()),
            version: b.version,
        },
        None => ByondPresence {
            available: false,
            dream_maker: None,
            dream_daemon: None,
            version: None,
        },
    };

    let (dme_files, replay_files) = scan_workspace_files(&root);

    ToolchainReport {
        ok: true,
        workspace_root: root.to_string_lossy().into_owned(),
        dmrun: to_presence(dmrun_path),
        dmrun_lsp: to_presence(lsp_path),
        dmrun_dap: to_presence(dap_path),
        dmrun_pack: to_presence(pack_path),
        dm_cli: to_presence(dm_cli_path),
        byond,
        vscode_extension: vscode_presence,
        dme_files,
        replay_files,
    }
}

fn to_presence(path: Option<PathBuf>) -> ToolPresence {
    ToolPresence {
        available: path.is_some(),
        path: path.map(|p| p.to_string_lossy().into_owned()),
    }
}

fn detect_workspace_binary(workspace_root: &Path, name: &str) -> Option<PathBuf> {
    let bin_name = platform_bin_name(name);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [dir.join(&bin_name), dir.join("bin").join(&bin_name)] {
                if is_executable_file(&cand) {
                    return Some(crate::canonicalize_clean(&cand));
                }
            }
        }
    }
    if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
        let base = PathBuf::from(client_home.trim());
        for cand in [base.join(&bin_name), base.join("bin").join(&bin_name)] {
            if is_executable_file(&cand) {
                return Some(crate::canonicalize_clean(&cand));
            }
        }
    }
    let candidates = [
        workspace_root.join("target/release").join(&bin_name),
        workspace_root.join("target/fast-release").join(&bin_name),
        workspace_root.join("target/dev-fast").join(&bin_name),
        workspace_root.join("target/debug").join(&bin_name),
        workspace_root.join("server/target/release").join(&bin_name),
        workspace_root.join("server/target/fast-release").join(&bin_name),
        workspace_root.join("server/target/dev-fast").join(&bin_name),
        workspace_root.join("server/target/debug").join(&bin_name),
    ];
    for cand in candidates {
        if is_executable_file(&cand) {
            return Some(crate::canonicalize_clean(&cand));
        }
    }
    find_on_path(&bin_name).or_else(|| find_on_path(name))
}

/// Discover Stock BYOND (`DreamMaker` and `DreamDaemon`) via `DM`/`DD`, `/nix/store`, or `PATH`.
pub fn find_byond() -> Option<ByondBinaries> {
    let dm_env = std::env::var("DM").ok().filter(|s| !s.trim().is_empty());
    let dd_env = std::env::var("DD").ok().filter(|s| !s.trim().is_empty());
    if dm_env.is_some() || dd_env.is_some() {
        let dm = find_on_path(dm_env.as_deref().unwrap_or("DreamMaker"))?;
        let dd = find_on_path(dd_env.as_deref().unwrap_or("DreamDaemon"))?;
        let version = extract_byond_version(&dm);
        return Some(ByondBinaries { dm, dd, version });
    }

    if let Ok(rd) = fs::read_dir("/nix/store") {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.contains("-byond-"))
            .collect();
        names.sort();
        for tag in ["-byond-516.1689", "-byond-516.1688", "-byond-"] {
            for name in &names {
                if !name.contains(tag) {
                    continue;
                }
                let base = Path::new("/nix/store").join(name);
                let dm = base.join("bin/DreamMaker");
                let dd = base.join("bin/DreamDaemon");
                if is_executable_file(&dm) && is_executable_file(&dd) {
                    let version = extract_byond_version(&dm);
                    return Some(ByondBinaries { dm, dd, version });
                }
            }
        }
    }

    let dm = find_on_path("DreamMaker")?;
    let dd = find_on_path("DreamDaemon")?;
    let version = extract_byond_version(&dm);
    Some(ByondBinaries { dm, dd, version })
}

fn extract_byond_version(path: &Path) -> Option<String> {
    let s = path.to_string_lossy();
    if let Some(idx) = s.find("-byond-") {
        let rest = &s[idx + 7..];
        let end = rest.find('/').unwrap_or(rest.len());
        return Some(rest[..end].to_string());
    }
    None
}

fn scan_workspace_files(root: &Path) -> (Vec<String>, Vec<String>) {
    const MAX_DEPTH: usize = 4;
    const MAX_FILES: usize = 64;
    const SKIP_DIRS: &[&str] = &[
        ".git",
        "target",
        "node_modules",
        "dist",
        "scratch",
        ".dmrun-cache",
        "out",
    ];

    let mut dmes = Vec::new();
    let mut replays = Vec::new();
    let mut archives = Vec::new();
    let mut partial = Vec::new();
    let mut recovered = Vec::new();
    let archive_dir = root.join("data/replays");
    let mut stack = vec![(root.to_path_buf(), 0usize)];

    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH || [&dmes, &replays, &archives, &partial, &recovered]
            .iter().all(|files| files.len() >= MAX_FILES)
        {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let fname = entry.file_name();
            let Some(name_s) = fname.to_str() else {
                continue;
            };
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                // Only inspect direct archive children of these hidden directories.
                // Reserve separate slots so a full archive never masks an interruption.
                match name_s {
                    ".pending" => replays::collect_archives(
                        root, &path, ".dmrec.partial", &mut partial, MAX_FILES,
                    ),
                    ".recovered" => replays::collect_archives(
                        root, &path, ".recovered.dmrec", &mut recovered, MAX_FILES,
                    ),
                    _ => {}
                }
                if SKIP_DIRS.contains(&name_s) || name_s.starts_with('.') {
                    continue;
                }
                // Skip `tests/diff` fixture flood so workspace list highlights actual worlds.
                if name_s == "diff" && dir.file_name().and_then(|s| s.to_str()) == Some("tests") {
                    continue;
                }
                // Give dated archives the same search depth as the workspace.
                let archive = path == archive_dir;
                stack.push((path, if archive { 0 } else { depth + 1 }));
            } else if kind.is_file() {
                let rel = || path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if name_s.ends_with(".dme") && dmes.len() < MAX_FILES {
                    dmes.push(rel());
                } else if name_s.ends_with(".dmreplay") || name_s.ends_with(".dmrec") {
                    // A full archive directory must not crowd out workspace repros.
                    let files = if path.starts_with(&archive_dir) { &mut archives } else { &mut replays };
                    if files.len() < MAX_FILES {
                        files.push(rel());
                    }
                }
            }
        }
    }

    dmes.sort();
    replays.extend(archives);
    replays.extend(partial);
    replays.extend(recovered);
    replays.sort();
    (dmes, replays)
}

/// Resolve a Developer Studio target (`instance_id` OR `http://host:port` OR `host:port`)
/// into `(base_http_url, optional_admin_token)`.
pub fn resolve_admin_target(
    store: &Store,
    target: Option<&str>,
    instance_id: Option<&str>,
) -> anyhow::Result<(String, Option<String>)> {
    if let Some(id) = instance_id.map(str::trim).filter(|s| !s.is_empty()) {
        let rec = store
            .get(id)
            .with_context(|| format!("instance '{id}' not found"))?;
        let token = (!rec.config.admin_token.trim().is_empty())
            .then(|| rec.config.admin_token.trim().to_string());
        return Ok((instance_http_base(&rec.config), token));
    }
    let raw = target
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("missing 'target' or 'instance_id'")?;

    // If `target` matches a known instance ID, use its address and admin_token!
    if let Some(rec) = store.get(raw) {
        let token = (!rec.config.admin_token.trim().is_empty())
            .then(|| rec.config.admin_token.trim().to_string());
        return Ok((instance_http_base(&rec.config), token));
    }

    let normalized = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.trim_end_matches('/').to_string()
    } else if !raw.contains("://") {
        format!("http://{}", raw.trim_end_matches('/'))
    } else {
        bail!("unsupported target scheme; use http:// or https://");
    };
    let parsed = url::Url::parse(&normalized)
        .with_context(|| format!("invalid target URL '{raw}'"))?;
    anyhow::ensure!(
        matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some(),
        "invalid target URL '{raw}'"
    );
    let base = format!(
        "{}://{}{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or("127.0.0.1"),
        parsed.port().map(|p| format!(":{p}")).unwrap_or_default()
    );
    Ok((base, None))
}

/// Proxy a GET/POST admin request to a target DMRun instance.
pub fn proxy_admin_request(
    store: &Store,
    target: Option<&str>,
    instance_id: Option<&str>,
    method: &str,
    admin_path_and_query: &str,
    json_body: Option<&serde_json::Value>,
    override_admin_token: Option<&str>,
) -> StudioResponse {
    let (base, instance_token) = match resolve_admin_target(store, target, instance_id) {
        Ok(v) => v,
        Err(e) => return StudioResponse::error(400, e.to_string()),
    };
    let token = override_admin_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(instance_token.as_deref());
    proxy_request(&base, method, admin_path_and_query, json_body, token)
}

pub(crate) fn proxy_request(
    base: &str,
    method: &str,
    path: &str,
    json_body: Option<&serde_json::Value>,
    token: Option<&str>,
) -> StudioResponse {
    let url = format!("{base}{path}");
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(PROXY_TIMEOUT).build();
    let mut req = agent.request(method, &url);
    if let Some(tok) = token {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }

    let result = if let Some(body) = json_body {
        req.set("Content-Type", "application/json")
            .send_string(&body.to_string())
    } else {
        req.call()
    };

    match result {
        Ok(resp) | Err(ureq::Error::Status(_, resp)) => {
            let status = resp.status();
            let ctype = resp
                .header("Content-Type")
                .unwrap_or("application/json; charset=utf-8")
                .to_string();
            let mut bytes = Vec::new();
            // An incident can contain 32 MiB of ticks plus its manifest, heap and stacks.
            let limit = if method == "GET" && path.starts_with("/admin/incidents/") {
                36 << 20
            } else {
                16 << 20
            };
            if resp.into_reader().take(limit + 1).read_to_end(&mut bytes).is_err()
                || bytes.len() as u64 > limit
            {
                return StudioResponse::error(502, "incomplete or oversized dmrun response");
            }
            StudioResponse::bytes(status, ctype, bytes)
        }
        Err(e) => StudioResponse::error(502, format!("failed to reach target {url}: {e}")),
    }
}

/// Wrap an inline DM snippet into `/world/New()` if it doesn't already define one.
pub fn wrap_inline_dm(code: &str) -> String {
    if code.contains("/world/New") || code.contains("world/New(") {
        return code.to_string();
    }
    let mut out = String::from("/world/New()\n");
    for line in code.lines() {
        out.push('\t');
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("\t..()\n");
    let has_exit = code.contains("shutdown(")
        || code.contains("del(world)")
        || code.contains("del world");
    if !has_exit {
        out.push_str("\tshutdown()\n");
    }
    out
}

/// Run an inline DM snippet in an isolated `TempDir` against `dmrun` and optionally Stock BYOND.
pub fn run_repro(
    req: &ReproRequest,
    dmrun_bin: Option<&Path>,
    workspace_root: &Path,
) -> anyhow::Result<ReproResponse> {
    if req.code.trim().is_empty() {
        bail!("repro code must not be empty");
    }
    if req.code.len() > 256 * 1024 {
        bail!("repro code exceeds 256 KiB limit");
    }
    let dmrun_path = detect_dmrun_bin(dmrun_bin, workspace_root)
        .context("dmrun binary not found; build dmrun or pass --dmrun-bin")?;

    let work = tempfile::tempdir().context("create isolated repro tempdir")?;
    let source = wrap_inline_dm(&req.code);
    let dme_file = work.path().join("repro.dme");
    fs::write(&dme_file, &source).context("write repro.dme")?;

    let ticks = req.ticks.clamp(1, 500);
    let mut dmrun_cmd = Command::new(&dmrun_path);
    dmrun_cmd
        .args([
            "run",
            "repro.dme",
            "--headless",
            "--fast",
            "--ticks",
            &ticks.to_string(),
            "--trusted",
        ])
        .current_dir(work.path())
        .env("DMRUN_CACHE", "0");
    if let Some(vm_mode) = req.vm.as_deref() {
        if matches!(vm_mode, "on" | "off") {
            dmrun_cmd.env("DMRUN_VM", vm_mode);
        }
    }

    let dmrun_out = run_command_with_timeout(dmrun_cmd, REPRO_TIMEOUT)
        .context("execute dmrun repro")?;
    let dmrun_log = extract_dmrun_world_log(&dmrun_out.stdout);

    let byond_bins = find_byond();
    let byond_available = byond_bins.is_some();

    let (byond_log, byond_ms, byond_stderr, byond_timed_out) = if req.vs_byond {
        if let Some(bins) = byond_bins {
            let t0 = Instant::now();
            let mut dm_cmd = Command::new(&bins.dm);
            dm_cmd.arg("repro.dme").current_dir(work.path());
            let dm_res = run_command_with_timeout(dm_cmd, REPRO_TIMEOUT)?;
            if dm_res.exit_code != 0 || dm_res.timed_out {
                let diag = format!("{}{}", dm_res.stdout, dm_res.stderr);
                (
                    Some(String::new()),
                    Some(t0.elapsed().as_millis() as u64),
                    Some(diag.trim().to_string()),
                    dm_res.timed_out,
                )
            } else {
                let mut dd_cmd = Command::new(&bins.dd);
                dd_cmd
                    .args(["repro.dmb", "-trusted", "-close", "-once", "-logself"])
                    .current_dir(work.path());
                let dd_res = run_command_with_timeout(dd_cmd, REPRO_TIMEOUT)?;
                let raw_log = fs::read_to_string(work.path().join("repro.log")).unwrap_or_default();
                let extracted = extract_byond_world_log(&raw_log).unwrap_or_default();
                let stderr = format!("{}{}", dd_res.stdout, dd_res.stderr);
                (
                    Some(extracted),
                    Some(t0.elapsed().as_millis() as u64),
                    (!stderr.trim().is_empty()).then(|| stderr.trim().to_string()),
                    dd_res.timed_out,
                )
            }
        } else {
            (
                None,
                None,
                Some("Stock BYOND (DreamMaker/DreamDaemon) not found".to_string()),
                false,
            )
        }
    } else {
        (None, None, None, false)
    };

    let (matched, diff_lines) = match &byond_log {
        Some(blog) => {
            if &dmrun_log == blog {
                (Some(true), Vec::new())
            } else {
                let (diff_text, _, _) = unified_diff_summary("byond", "dmrun", blog, &dmrun_log);
                let lines = diff_text.lines().map(str::to_string).collect();
                (Some(false), lines)
            }
        }
        None => (None, Vec::new()),
    };

    let timed_out = dmrun_out.timed_out || byond_timed_out;
    let ok = !timed_out && dmrun_out.exit_code == 0;

    Ok(ReproResponse {
        ok,
        dmrun_log,
        byond_log,
        matched,
        diff_lines,
        dmrun_ms: dmrun_out.elapsed_ms,
        byond_ms,
        byond_available,
        dmrun_exit_code: dmrun_out.exit_code,
        dmrun_stderr: dmrun_out.stderr.trim().to_string(),
        byond_stderr,
        timed_out,
    })
}

struct CapturedCmd {
    exit_code: i32,
    timed_out: bool,
    stdout: String,
    stderr: String,
    elapsed_ms: u64,
}

fn run_command_with_timeout(mut cmd: Command, timeout: Duration) -> std::io::Result<CapturedCmd> {
    let t0 = Instant::now();
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    #[cfg(windows)]
    let (mut child, job) = crate::job::spawn(&mut cmd)?;
    #[cfg(not(windows))]
    let mut child = cmd.spawn()?;
    #[cfg(unix)]
    let pid = child.id();
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();

    let (stdout_buf, stderr_buf, status, timed_out) = std::thread::scope(|s| {
        let out_h = s.spawn(move || {
            let mut buf = Vec::new();
            if let Some(ref mut p) = out_pipe {
                let _ = p.take(4 * 1024 * 1024).read_to_end(&mut buf);
            }
            buf
        });
        let err_h = s.spawn(move || {
            let mut buf = Vec::new();
            if let Some(ref mut p) = err_pipe {
                let _ = p.take(4 * 1024 * 1024).read_to_end(&mut buf);
            }
            buf
        });

        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) => {
                    if t0.elapsed() >= timeout {
                        timed_out = true;
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => {
                    let _ = child.kill();
                    break child.wait().ok();
                }
            }
        };

        // Descendants can hold the capture pipes open after a launcher exits.
        #[cfg(unix)]
        if !out_h.is_finished() || !err_h.is_finished() || timed_out {
            // SAFETY: the command was launched in its own process group.
            unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL); }
        }
        #[cfg(windows)]
        drop(job); // Descendants may still own stdout/stderr.
        let out = out_h.join().unwrap_or_default();
        let err = err_h.join().unwrap_or_default();
        (out, err, status, timed_out)
    });

    let exit_code = if timed_out {
        124
    } else {
        status.and_then(|s| s.code()).unwrap_or(1)
    };
    Ok(CapturedCmd {
        exit_code,
        timed_out,
        stdout: String::from_utf8_lossy(&stdout_buf).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_buf).into_owned(),
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Extract `[world.log] ` lines emitted by `dmrun`.
pub fn extract_dmrun_world_log(raw: &str) -> String {
    let mut out = String::new();
    for line in raw.split('\n') {
        let clean = line.strip_suffix('\r').unwrap_or(line);
        if let Some(body) = clean.strip_prefix("[world.log] ") {
            out.push_str(body);
            out.push('\n');
        }
    }
    out
}

/// Extract Stock BYOND `DreamDaemon` `world.log` lines after the `Welcome BYOND!` header.
pub fn extract_byond_world_log(raw: &str) -> Option<String> {
    let mut lines = raw.split('\n');
    let mut found = false;
    for line in lines.by_ref() {
        let clean = line.strip_suffix('\r').unwrap_or(line);
        if clean.starts_with("Welcome BYOND!") {
            found = true;
            break;
        }
    }
    if !found {
        return None;
    }
    let remaining: Vec<&str> = lines.collect();
    let end = if raw.ends_with('\n') && !remaining.is_empty() {
        remaining.len() - 1
    } else {
        remaining.len()
    };
    let mut out = String::new();
    for line in &remaining[..end] {
        let clean = line.strip_suffix('\r').unwrap_or(line);
        out.push_str(clean);
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_inline_snippets_and_extracts_logs() {
        let wrapped = wrap_inline_dm("world.log << 1 + 2");
        assert!(wrapped.starts_with("/world/New()\n"));
        assert!(wrapped.contains("\tworld.log << 1 + 2\n"));
        assert!(wrapped.contains("\tshutdown()\n"));

        let explicit = "/world/New()\n\tworld.log << \"hi\"\n";
        assert_eq!(wrap_inline_dm(explicit), explicit);

        let dmrun_raw = "[parse] repro.dme in 1ms\n[world.log] 3\n[world.log] ok\n";
        assert_eq!(extract_dmrun_world_log(dmrun_raw), "3\nok\n");

        let byond_raw = "Dream Daemon 516.1689\nWelcome BYOND!\n3\nok\n";
        assert_eq!(extract_byond_world_log(byond_raw).as_deref(), Some("3\nok\n"));
    }

    #[test]
    fn resolves_instance_and_url_targets() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .create(crate::operator::store::CreateInstanceRequest {
                id: Some("dev1".into()),
                name: "Dev 1".into(),
                http_port: Some(8391),
                admin_token: Some("tok-dev1".into()),
                ..Default::default()
            })
            .unwrap();

        let (base, tok) = resolve_admin_target(&store, Some("dev1"), None).unwrap();
        assert_eq!(base, "http://127.0.0.1:8391");
        assert_eq!(tok.as_deref(), Some("tok-dev1"));

        let (base2, tok2) = resolve_admin_target(&store, Some("127.0.0.1:8380"), None).unwrap();
        assert_eq!(base2, "http://127.0.0.1:8380");
        assert!(tok2.is_none());

        assert!(resolve_admin_target(&store, Some("file:///etc/passwd"), None).is_err());
    }
}
