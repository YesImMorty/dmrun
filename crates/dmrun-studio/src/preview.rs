//! Bounded, transient Atelier playtests. No operator instance, project path,
//! network listener, saved world or executable is selected by the request.
use crate::{auth::generate_hex_token, StudioResponse as Response};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{mpsc, Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const LIMIT: usize = 4;
const IDLE: Duration = Duration::from_secs(120);
const START_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(6);
const MAX_STDERR_BYTES: usize = 2048;
const MAX_DETAIL_CHARS: usize = 400;
pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;

struct Process {
    child: Child,
    stderr_thread: Option<JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

impl Process {
    /// Wait briefly for a child whose stdout already closed so we capture its real
    /// exit status and flush its stderr pipe; kill it if it does not exit in time.
    fn finish_and_join_stderr(&mut self, grace: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + grace;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => {
                    let _ = self.child.kill();
                    break self.child.wait().ok();
                }
                Err(_) => break None,
            }
        };
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
        status
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Only ever the child we spawned and whose handle we still own.
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}

struct Worker {
    process: Process,
    requests: mpsc::SyncSender<Vec<u8>>,
    replies: mpsc::Receiver<Value>,
    stderr_buf: Arc<Mutex<Vec<u8>>>,
    pipe_err: Arc<Mutex<Option<String>>>,
}

fn build_worker_command(binary: &Path, work_dir: &Path, child_tmp: &Path) -> Command {
    let clean_bin = crate::canonicalize_clean(binary);
    let clean_work = crate::strip_windows_verbatim_prefix(work_dir.to_path_buf());
    let clean_tmp = crate::strip_windows_verbatim_prefix(child_tmp.to_path_buf());

    let mut cmd = Command::new(&clean_bin);
    cmd.arg("atelier-preview")
        .current_dir(&clean_work)
        .env_clear()
        // Provide a private writable temp directory inside our managed TempDir.
        // Without TMP/TEMP on Windows, Win32 GetTempPathW falls back to C:\Windows,
        // causing `tempfile::tempdir()` in `dmrun atelier-preview` to fail with
        // ERROR_ACCESS_DENIED (os error 5) for standard users.
        .env("TEMP", &clean_tmp)
        .env("TMP", &clean_tmp)
        .env("TMPDIR", &clean_tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    for key in [
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "LD_LIBRARY_PATH",
        "DYLD_LIBRARY_PATH",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    #[cfg(windows)]
    {
        // Windows equivalent of LD_LIBRARY_PATH/DYLD_LIBRARY_PATH for runtime DLL lookup.
        if let Some(path_val) = std::env::var_os("PATH") {
            cmd.env("PATH", path_val);
        }
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn spawn_stderr_drainer(
    mut pipe: impl Read + Send + 'static,
    buf: Arc<Mutex<Vec<u8>>>,
) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name("atelier-stderr".into())
        .spawn(move || {
            let mut chunk = [0u8; 512];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = buf.lock() {
                            guard.extend_from_slice(&chunk[..n]);
                            if guard.len() > MAX_STDERR_BYTES {
                                let excess = guard.len() - MAX_STDERR_BYTES;
                                guard.drain(..excess);
                            }
                        }
                    }
                }
            }
        })
        .ok()
}

fn format_diagnostic_snippet(raw: &str, keep_tail: bool) -> String {
    let mut normalized = String::new();
    let mut prev_ws = true;
    for ch in raw.chars() {
        let c = if ch.is_control() || ch.is_whitespace() {
            ' '
        } else {
            ch
        };
        if c == ' ' {
            if !prev_ws {
                normalized.push(' ');
                prev_ws = true;
            }
        } else {
            normalized.push(c);
            prev_ws = false;
        }
    }
    let trimmed = normalized.trim();
    let count = trimmed.chars().count();
    if count <= MAX_DETAIL_CHARS {
        return trimmed.to_string();
    }
    if keep_tail {
        trimmed
            .chars()
            .skip(count - MAX_DETAIL_CHARS)
            .collect::<String>()
            .trim()
            .to_string()
    } else {
        trimmed
            .chars()
            .take(MAX_DETAIL_CHARS)
            .collect::<String>()
            .trim()
            .to_string()
    }
}

fn snapshot_stderr(buf: &Arc<Mutex<Vec<u8>>>) -> String {
    let Ok(guard) = buf.lock() else {
        return String::new();
    };
    if guard.is_empty() {
        return String::new();
    }
    format_diagnostic_snippet(&String::from_utf8_lossy(&guard), true)
}

fn snapshot_pipe_err(pipe_err: &Arc<Mutex<Option<String>>>) -> Option<String> {
    pipe_err
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .map(|s| format_diagnostic_snippet(&s, false))
        .filter(|s| !s.is_empty())
}

impl Worker {
    fn start(binary: &Path) -> Result<Self, String> {
        let dir = tempfile::Builder::new()
            .prefix("dmrun-atelier-")
            .tempdir()
            .map_err(|e| format!("create preview tempdir: {e}"))?;
        let child_tmp = dir.path().join("tmp");
        std::fs::create_dir(&child_tmp)
            .map_err(|e| format!("create preview child tempdir: {e}"))?;

        let mut cmd = build_worker_command(binary, dir.path(), &child_tmp);
        // On Linux, spawning a freshly written executable/script while another thread
        // forks can transiently return ETXTBSY (os error 26); retry briefly.
        let mut child = {
            let mut attempt = 0u8;
            loop {
                match cmd.spawn() {
                    Ok(c) => break c,
                    Err(e) if e.raw_os_error() == Some(26) && attempt < 8 => {
                        attempt += 1;
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(e) => {
                        let name = binary
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("dmrun");
                        return Err(format!("spawn {name} atelier-preview: {e}"));
                    }
                }
            }
        };

        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| "missing child stdin pipe".to_string())?;
        let mut output = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| "missing child stdout pipe".to_string())?,
        );
        let stderr_buf = Arc::new(Mutex::new(Vec::new()));
        let stderr_thread = child
            .stderr
            .take()
            .and_then(|pipe| spawn_stderr_drainer(pipe, Arc::clone(&stderr_buf)));

        let process = Process {
            child,
            stderr_thread,
            _dir: dir,
        };

        let (requests, queue) = mpsc::sync_channel::<Vec<u8>>(1);
        let (ready, replies) = mpsc::sync_channel(1);
        let pipe_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let pipe_err_writer = Arc::clone(&pipe_err);

        // Both reads and writes may stall (including a large initial map).
        // Keep them off the HTTP thread so the deadline covers the entire RPC.
        thread::Builder::new()
            .name("atelier-pipe".into())
            .spawn(move || {
                let record_err = |msg: String| {
                    if let Ok(mut guard) = pipe_err_writer.lock() {
                        if guard.is_none() {
                            *guard = Some(msg);
                        }
                    }
                };
                let mut line = Vec::new();
                loop {
                    line.clear();
                    let mut reader = (&mut output).take((MAX_BODY + 1) as u64);
                    match reader.read_until(b'\n', &mut line) {
                        Err(e) => {
                            record_err(format!("stdout read error: {e}"));
                            break;
                        }
                        Ok(0) => {
                            record_err("stdout closed before reply".to_string());
                            break;
                        }
                        Ok(_) if line.len() > MAX_BODY => {
                            record_err("stdout line exceeded maximum body size".to_string());
                            break;
                        }
                        Ok(_) if !line.ends_with(b"\n") => {
                            let sample = format_diagnostic_snippet(&String::from_utf8_lossy(&line), false);
                            if sample.is_empty() {
                                record_err("stdout closed mid-line".to_string());
                            } else {
                                record_err(format!("unterminated stdout: {sample}"));
                            }
                            break;
                        }
                        Ok(_) => {}
                    }
                    let reply = match serde_json::from_slice(&line) {
                        Ok(v) => v,
                        Err(_) => {
                            let sample = format_diagnostic_snippet(&String::from_utf8_lossy(&line), false);
                            record_err(format!("invalid JSON on stdout: {sample}"));
                            break;
                        }
                    };
                    if ready.send(reply).is_err() {
                        break;
                    }
                    let Ok(bytes) = queue.recv() else {
                        break;
                    };
                    if let Err(e) = input.write_all(&bytes).and_then(|_| input.flush()) {
                        record_err(format!("stdin write error: {e}"));
                        break;
                    }
                }
            })
            .map_err(|e| format!("spawn atelier-pipe thread: {e}"))?;

        let mut worker = Self {
            process,
            requests,
            replies,
            stderr_buf,
            pipe_err,
        };

        let expected = json!({"ok":true, "ready":true, "protocol":1});
        match worker.replies.recv_timeout(START_TIMEOUT) {
            Ok(reply) if reply == expected => Ok(worker),
            Ok(other) => {
                let _ = worker.process.finish_and_join_stderr(Duration::ZERO);
                let stderr = snapshot_stderr(&worker.stderr_buf);
                let got = format_diagnostic_snippet(&other.to_string(), false);
                if stderr.is_empty() {
                    Err(format!("atelier-preview protocol mismatch (got {got})"))
                } else {
                    Err(format!("atelier-preview protocol mismatch (got {got}): {stderr}"))
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let _ = worker.process.finish_and_join_stderr(Duration::ZERO);
                let stderr = snapshot_stderr(&worker.stderr_buf);
                let secs = START_TIMEOUT.as_secs();
                if stderr.is_empty() {
                    Err(format!("atelier-preview timed out after {secs}s"))
                } else {
                    Err(format!("atelier-preview timed out after {secs}s: {stderr}"))
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = worker
                    .process
                    .finish_and_join_stderr(Duration::from_millis(200));
                let stderr = snapshot_stderr(&worker.stderr_buf);
                let pipe_note = snapshot_pipe_err(&worker.pipe_err);
                let status_label = match status.and_then(|s| s.code()) {
                    Some(code) => format!("atelier-preview exited (code {code})"),
                    None => "atelier-preview terminated before ready".to_string(),
                };
                if !stderr.is_empty() {
                    Err(format!("{status_label}: {stderr}"))
                } else if let Some(note) = pipe_note {
                    Err(format!("{status_label}: {note}"))
                } else {
                    Err(status_label)
                }
            }
        }
    }

    fn exchange(&self, data: Vec<u8>) -> Option<Value> {
        self.requests.try_send(data).ok()?;
        let reply = self.replies.recv_timeout(TIMEOUT).ok()?;
        match reply["ok"].as_bool()? {
            true if reply["player"].is_object() && reply["changes"].is_array() => Some(reply),
            false
                if reply["error"]
                    .as_str()
                    .is_some_and(|v| !matches!(v, "runtime_error" | "not_loaded")) =>
            {
                Some(reply)
            }
            _ => None,
        }
    }

    fn diagnostic_tail(&self) -> Option<String> {
        let stderr = snapshot_stderr(&self.stderr_buf);
        if !stderr.is_empty() {
            return Some(stderr);
        }
        snapshot_pipe_err(&self.pipe_err)
    }
}

struct Session {
    last: Instant,
    seq: u64,
    worker: Option<Worker>,
}

#[derive(Default)]
pub(crate) struct Worlds(Mutex<HashMap<String, Arc<Mutex<Session>>>>);

impl Worlds {
    // Called from the existing accept loop, including when Studio is idle.
    pub(crate) fn reap(&self) {
        self.0.lock().unwrap().retain(|_, slot| {
            Arc::strong_count(slot) > 1 || slot.lock().is_ok_and(|s| s.last.elapsed() < IDLE)
        });
    }

    pub(crate) fn active_count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub(crate) fn request(&self, binary: Option<&Path>, body: &[u8]) -> Response {
        let Ok(Value::Object(mut request)) = serde_json::from_slice(body) else {
            return Response::error(400, "invalid_request");
        };
        let (load, close) = match request.get("op").and_then(Value::as_str) {
            Some("load") => (true, false),
            Some("close") => (false, true),
            Some("place" | "use" | "move" | "patch" | "look") => (false, false),
            _ => return Response::error(400, "invalid_request"),
        };
        let session = request.remove("session");
        let seq = request.remove("seq");
        let (id, expected) = match (load, session, seq) {
            (true, None, None) => (generate_hex_token(24), 0),
            (false, Some(Value::String(token)), Some(Value::Number(num)))
                if token.len() == 48 && num.is_u64() =>
            {
                (token, num.as_u64().unwrap())
            }
            _ => return Response::error(400, "invalid_session"),
        };
        // Re-encode one JSON object so embedded newlines never form pipe commands.
        let mut bytes = serde_json::to_vec(&request).unwrap();
        bytes.push(b'\n');
        if bytes.len() > MAX_BODY {
            return Response::error(413, "map_too_large");
        }
        if load {
            self.reap();
        }
        let slot = {
            let mut sessions = self.0.lock().unwrap();
            if load {
                if sessions.len() >= LIMIT {
                    return Response::error(429, "preview_limit");
                }
                sessions.insert(
                    id.clone(),
                    Arc::new(Mutex::new(Session {
                        last: Instant::now(),
                        seq: 0,
                        worker: None,
                    })),
                );
            }
            let Some(slot) = sessions.get(&id) else {
                return Response::error(410, "preview_expired");
            };
            Arc::clone(slot)
        };
        let Ok(mut s) = slot.try_lock() else {
            return Response::error(409, "preview_busy");
        };
        let remove = || {
            self.0.lock().unwrap().remove(&id);
        };
        if s.last.elapsed() >= IDLE || (!load && s.worker.is_none()) {
            remove();
            return Response::error(410, "preview_expired");
        }
        if expected != s.seq {
            return Response::error(409, "stale_revision");
        }
        if close {
            remove();
            s.worker = None;
            return Response::json(200, json!({"ok":true, "closed":true}));
        }
        if load {
            let started = match binary {
                Some(path) => Worker::start(path).map_err(|reason| {
                    eprintln!(
                        "[studio][preview] failed to start {} atelier-preview: {reason}",
                        path.display()
                    );
                    reason
                }),
                None => {
                    eprintln!("[studio][preview] unavailable: dmrun binary not found");
                    Err("dmrun executable not found".to_string())
                }
            };
            match started {
                Ok(worker) => s.worker = Some(worker),
                Err(detail) => {
                    remove();
                    return Response::json(
                        503,
                        json!({
                            "ok": false,
                            "error": "preview_unavailable",
                            "detail": detail,
                        }),
                    );
                }
            }
        }
        let Some(mut reply) = s.worker.as_ref().and_then(|w| w.exchange(bytes)) else {
            let detail = s.worker.take().and_then(|mut w| {
                let _ = w.process.finish_and_join_stderr(Duration::from_millis(100));
                w.diagnostic_tail()
            });
            remove();
            if let Some(detail) = detail {
                eprintln!("[studio][preview] playtest session lost: {detail}");
                return Response::json(
                    502,
                    json!({
                        "ok": false,
                        "error": "preview_lost",
                        "detail": detail,
                    }),
                );
            }
            return Response::error(502, "preview_lost");
        };
        if reply["ok"] != true {
            if load {
                remove();
                s.worker = None;
            }
            return Response::json(422, reply);
        }
        s.seq += 1;
        s.last = Instant::now();
        reply["session"] = json!(id);
        reply["seq"] = json!(s.seq);
        Response::json(200, reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn resp_json(resp: &Response) -> Value {
        serde_json::from_slice(&resp.body).expect("valid JSON response")
    }

    fn minimal_load_body() -> Vec<u8> {
        serde_json::to_vec(&json!({
            "op": "load",
            "width": 1,
            "height": 1,
            "cells": [{"ground": "floor", "props": []}]
        }))
        .unwrap()
    }

    #[test]
    fn worker_command_configures_private_temp_dirs_and_cleans_verbatim_paths() {
        let bin = Path::new(r"\\?\C:\Users\Player\AppData\Local\DMRunClient\dmrun.exe");
        let work = Path::new(r"\\?\C:\Users\Player\AppData\Local\Temp\dmrun-atelier-test");
        let child_tmp =
            Path::new(r"\\?\C:\Users\Player\AppData\Local\Temp\dmrun-atelier-test\tmp");

        let cmd = build_worker_command(bin, work, child_tmp);
        assert_eq!(
            cmd.get_program(),
            std::ffi::OsStr::new(r"C:\Users\Player\AppData\Local\DMRunClient\dmrun.exe")
        );
        assert_eq!(
            cmd.get_current_dir(),
            Some(Path::new(
                r"C:\Users\Player\AppData\Local\Temp\dmrun-atelier-test"
            ))
        );
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, vec![std::ffi::OsStr::new("atelier-preview")]);

        let envs: BTreeMap<OsString, Option<OsString>> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_os_string(), v.map(|x| x.to_os_string())))
            .collect();
        let expected_tmp = Some(OsString::from(
            r"C:\Users\Player\AppData\Local\Temp\dmrun-atelier-test\tmp",
        ));
        assert_eq!(envs.get(&OsString::from("TEMP")), Some(&expected_tmp));
        assert_eq!(envs.get(&OsString::from("TMP")), Some(&expected_tmp));
        assert_eq!(envs.get(&OsString::from("TMPDIR")), Some(&expected_tmp));
        assert!(
            !envs
                .keys()
                .any(|k| k.to_string_lossy().starts_with("DMRUN_")),
            "sandboxed preview child must never inherit DMRUN_* vars: {envs:?}"
        );
        assert!(
            !envs.contains_key(&OsString::from("USERPROFILE")),
            "sandboxed preview child must not inherit USERPROFILE"
        );
    }

    #[test]
    fn missing_binary_returns_503_preview_unavailable_with_detail() {
        let worlds = Worlds::default();
        let resp = worlds.request(None, &minimal_load_body());
        assert_eq!(resp.status, 503);
        let j = resp_json(&resp);
        assert_eq!(j["ok"], false);
        assert_eq!(j["error"], "preview_unavailable");
        assert!(
            j["detail"]
                .as_str()
                .is_some_and(|d| d.contains("dmrun executable not found")),
            "expected actionable detail in 503 response: {j}"
        );
    }

    #[test]
    fn missing_executable_path_returns_spawn_error_detail() {
        let worlds = Worlds::default();
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("definitely-missing-dmrun");
        let resp = worlds.request(Some(&missing), &minimal_load_body());
        assert_eq!(resp.status, 503);
        let j = resp_json(&resp);
        assert_eq!(j["ok"], false);
        assert_eq!(j["error"], "preview_unavailable");
        assert!(
            j["detail"]
                .as_str()
                .is_some_and(|d| d.contains("spawn") && d.contains("atelier-preview")),
            "expected spawn failure detail: {j}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn failing_child_captures_stderr_without_pipe_deadlock() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake-dmrun-fail.sh");
        // Emit >16 KiB to stderr before exiting to prove the stderr drainer never blocks.
        std::fs::write(
            &fake,
            "#!/bin/sh\n\
             i=0\n\
             while [ \"$i\" -lt 200 ]; do\n\
               printf 'noise-padding-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\\n' >&2\n\
               i=$((i+1))\n\
             done\n\
             echo 'Error: Access is denied (os error 5)' >&2\n\
             exit 7\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let worlds = Worlds::default();
        let resp = worlds.request(Some(&fake), &minimal_load_body());
        assert_eq!(resp.status, 503);
        let j = resp_json(&resp);
        assert_eq!(j["ok"], false);
        assert_eq!(j["error"], "preview_unavailable");
        let detail = j["detail"].as_str().unwrap_or("");
        assert!(
            detail.contains("code 7") && detail.contains("Access is denied"),
            "expected exit code and stderr tail in detail, got: {detail}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn preview_worker_receives_writable_private_temp_dir_and_round_trips() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake-dmrun-ok.sh");
        // Verify TEMP, TMP, and TMPDIR are all set and writable inside the worker's temp dir.
        std::fs::write(
            &fake,
            "#!/bin/sh\n\
             if [ \"$1\" != \"atelier-preview\" ]; then echo 'bad arg' >&2; exit 2; fi\n\
             if [ -z \"$TEMP\" ] || [ -z \"$TMP\" ] || [ -z \"$TMPDIR\" ]; then\n\
               echo 'missing TEMP/TMP/TMPDIR' >&2; exit 3;\n\
             fi\n\
             : > \"$TEMP/probe.dme\" || { echo 'TEMP not writable' >&2; exit 4; }\n\
             printf '{\"ok\":true,\"ready\":true,\"protocol\":1}\\n'\n\
             while IFS= read -r _line; do\n\
               printf '{\"ok\":true,\"player\":{\"x\":1,\"y\":1,\"dir\":2},\"changes\":[],\"event\":\"loaded\"}\\n'\n\
             done\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let worlds = Worlds::default();
        let load = worlds.request(Some(&fake), &minimal_load_body());
        assert_eq!(load.status, 200, "{}", String::from_utf8_lossy(&load.body));
        let lj = resp_json(&load);
        assert_eq!(lj["ok"], true);
        let session = lj["session"].as_str().unwrap().to_string();
        assert_eq!(lj["seq"], 1);

        let close_body = serde_json::to_vec(&json!({
            "op": "close",
            "session": session,
            "seq": 1,
        }))
        .unwrap();
        let close = worlds.request(Some(&fake), &close_body);
        assert_eq!(close.status, 200);
        assert_eq!(resp_json(&close)["closed"], true);
    }

    #[test]
    fn real_dmrun_binary_runs_atelier_preview_if_present() {
        // Exercise the real `dmrun[.exe]` binary (including on Windows CI!) whenever built.
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."));
        let Some(dmrun_bin) = crate::detect_dmrun_bin(None, workspace_root) else {
            return;
        };
        let worlds = Worlds::default();
        let load = worlds.request(Some(&dmrun_bin), &minimal_load_body());
        assert_eq!(
            load.status,
            200,
            "real dmrun ({}) atelier-preview failed: {}",
            dmrun_bin.display(),
            String::from_utf8_lossy(&load.body)
        );
        let lj = resp_json(&load);
        assert_eq!(lj["ok"], true);
        assert_eq!(lj["event"], "loaded");
        assert_eq!(lj["player"], json!({"x": 1, "y": 1, "dir": 2}));
        let session = lj["session"].as_str().unwrap().to_string();
        let close_body = serde_json::to_vec(&json!({
            "op": "close",
            "session": session,
            "seq": lj["seq"],
        }))
        .unwrap();
        let close = worlds.request(Some(&dmrun_bin), &close_body);
        assert_eq!(close.status, 200);
        assert_eq!(resp_json(&close)["closed"], true);
        let _ = PathBuf::new();
    }
}
