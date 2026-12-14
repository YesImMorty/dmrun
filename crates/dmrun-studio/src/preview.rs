//! Bounded, transient Atelier playtests. No operator instance, project path,
//! network listener, saved world or executable is selected by the request.
use crate::{auth::generate_hex_token, StudioResponse as Response};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 4;
const IDLE: Duration = Duration::from_secs(120);
const TIMEOUT: Duration = Duration::from_secs(6);
pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;

struct Process {
    child: Child,
    _dir: tempfile::TempDir,
}

impl Drop for Process {
    fn drop(&mut self) {
        // Only ever the child we spawned and whose handle we still own.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Worker {
    _process: Process,
    requests: mpsc::SyncSender<Vec<u8>>,
    replies: mpsc::Receiver<Value>,
}

impl Worker {
    fn start(binary: &Path) -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("dmrun-atelier-")
            .tempdir()?;
        let mut cmd = Command::new(binary.canonicalize()?);
        cmd.arg("atelier-preview")
            .current_dir(dir.path())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for key in [
            "SystemRoot",
            "WINDIR",
            "LD_LIBRARY_PATH",
            "DYLD_LIBRARY_PATH",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut process = Process {
            child: cmd.spawn()?,
            _dir: dir,
        };
        let mut input = process.child.stdin.take().unwrap();
        let mut output = BufReader::new(process.child.stdout.take().unwrap());
        let (requests, queue) = mpsc::sync_channel::<Vec<u8>>(1);
        let (ready, replies) = mpsc::sync_channel(1);
        // Both reads and writes may stall (including a large initial map).
        // Keep them off the HTTP thread so the deadline covers the entire RPC.
        thread::Builder::new()
            .name("atelier-pipe".into())
            .spawn(move || {
                let mut line = Vec::new();
                loop {
                    line.clear();
                    let mut reader = (&mut output).take((MAX_BODY + 1) as u64);
                    if reader.read_until(b'\n', &mut line).is_err()
                        || line.len() > MAX_BODY
                        || !line.ends_with(b"\n")
                    {
                        break;
                    }
                    let Ok(reply) = serde_json::from_slice(&line) else {
                        break;
                    };
                    if ready.send(reply).is_err() {
                        break;
                    }
                    let Ok(bytes) = queue.recv() else {
                        break;
                    };
                    if input.write_all(&bytes).and_then(|_| input.flush()).is_err() {
                        break;
                    }
                }
            })?;
        let worker = Self {
            _process: process,
            requests,
            replies,
        };
        if worker.replies.recv_timeout(TIMEOUT).ok()
            != Some(json!({"ok":true, "ready":true, "protocol":1}))
        {
            return Err(io::Error::other("atelier protocol mismatch"));
        }
        Ok(worker)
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
            s.worker = binary.and_then(|path| Worker::start(path).ok());
            if s.worker.is_none() {
                remove();
                return Response::error(503, "preview_unavailable");
            }
        }
        let Some(mut reply) = s.worker.as_ref().and_then(|w| w.exchange(bytes)) else {
            remove();
            s.worker = None;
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
