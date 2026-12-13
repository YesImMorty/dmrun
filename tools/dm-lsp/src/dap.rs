//! Debug Adapter Protocol (DAP) server (`dmrun-dap`) over `Content-Length` stdio framing.
//!
//! Orchestrates `dmrun run <world.dme>` using `dmrun-lang` source-to-proc mapping,
//! `DMRUN_TRACE` / `DMRUN_TRACE_FILE` breakpoint tracing, and `DMRUN_EVAL_FILE`
//! live expression evaluation.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{json, Value};

use crate::rpc::{read_message, write_message};
use crate::workspace::{format_constant, normalize_path, parse_define_arg, WorkspaceIndex};

static SESSION_COUNTER: AtomicU64 = AtomicU64::new(1);

struct DapWriter<W: Write + Send + 'static> {
    writer: W,
    seq: u64,
}

impl<W: Write + Send + 'static> DapWriter<W> {
    fn new(writer: W) -> Self {
        Self { writer, seq: 0 }
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn send_response(
        &mut self,
        request_seq: u64,
        command: &str,
        success: bool,
        message: Option<&str>,
        body: Option<Value>,
    ) -> Result<()> {
        let seq = self.next_seq();
        let mut payload = json!({
            "seq": seq,
            "type": "response",
            "request_seq": request_seq,
            "success": success,
            "command": command,
        });
        if let Some(msg) = message {
            payload["message"] = Value::String(msg.to_owned());
        }
        if let Some(b) = body {
            payload["body"] = b;
        }
        write_message(&mut self.writer, &payload)?;
        Ok(())
    }

    fn send_event(&mut self, event: &str, body: Option<Value>) -> Result<()> {
        let seq = self.next_seq();
        let mut payload = json!({
            "seq": seq,
            "type": "event",
            "event": event,
        });
        if let Some(b) = body {
            payload["body"] = b;
        }
        write_message(&mut self.writer, &payload)?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct BoundBreakpoint {
    id: u64,
    source_path: PathBuf,
    line: u32,
    trace_pattern: String,
    qualified_name: String,
    hits: u64,
}

#[derive(Debug, Clone)]
struct TraceFrame {
    name: String,
    source_path: Option<PathBuf>,
    line: u32,
    column: u32,
    src_val: String,
    usr_val: String,
    args: Vec<(String, String)>,
    depth: u32,
    last_return: Option<String>,
}

#[derive(Debug, Clone)]
struct LaunchConfig {
    dme_path: PathBuf,
    dmrun_bin: PathBuf,
    defines: Vec<String>,
    lenient: bool,
    headless: bool,
    fast: bool,
    ticks: Option<u64>,
    http_port: Option<u16>,
    stop_on_entry: bool,
    extra_trace: Vec<String>,
}

struct SharedDebugState {
    breakpoints: Vec<BoundBreakpoint>,
    function_breakpoints: Vec<String>,
    live_stack: Vec<TraceFrame>,
    stopped_frames: Option<Vec<TraceFrame>>,
    last_runtime_error: Option<String>,
    eval_results: VecDeque<(String, String)>,
    child_exited: Option<i32>,
    session_dir: Option<PathBuf>,
    trace_file: Option<PathBuf>,
    eval_file: Option<PathBuf>,
    index: Option<Arc<WorkspaceIndex>>,
}

impl SharedDebugState {
    fn new() -> Self {
        Self {
            breakpoints: Vec::new(),
            function_breakpoints: Vec::new(),
            live_stack: Vec::new(),
            stopped_frames: None,
            last_runtime_error: None,
            eval_results: VecDeque::new(),
            child_exited: None,
            session_dir: None,
            trace_file: None,
            eval_file: None,
            index: None,
        }
    }

    fn active_trace_patterns(&self, extra: &[String]) -> Vec<String> {
        let mut set = BTreeSet::new();
        for bp in &self.breakpoints {
            set.insert(bp.trace_pattern.clone());
        }
        for fp in &self.function_breakpoints {
            set.insert(fp.clone());
        }
        for pat in extra {
            if !pat.trim().is_empty() {
                set.insert(pat.trim().to_owned());
            }
        }
        set.into_iter().collect()
    }

    fn sync_trace_file(&self, extra: &[String]) {
        if let Some(path) = &self.trace_file {
            let patterns = self.active_trace_patterns(extra);
            let _ = fs::write(path, patterns.join("\n"));
        }
    }
}

pub struct DapServer<W: Write + Send + 'static> {
    out: Arc<Mutex<DapWriter<W>>>,
    state: Arc<Mutex<SharedDebugState>>,
    eval_cv: Arc<Condvar>,
    next_bp_id: u64,
    launch_config: Option<LaunchConfig>,
    child: Option<Child>,
    started: bool,
}

impl<W: Write + Send + 'static> DapServer<W> {
    pub fn new(writer: W) -> Self {
        Self {
            out: Arc::new(Mutex::new(DapWriter::new(writer))),
            state: Arc::new(Mutex::new(SharedDebugState::new())),
            eval_cv: Arc::new(Condvar::new()),
            next_bp_id: 1,
            launch_config: None,
            child: None,
            started: false,
        }
    }

    pub fn run<R: BufRead>(&mut self, reader: &mut R) -> Result<()> {
        while let Some(msg) = read_message(reader)? {
            if msg.get("type").and_then(Value::as_str) != Some("request") {
                continue;
            }
            let req_seq = msg.get("seq").and_then(Value::as_u64).unwrap_or(0);
            let command = msg
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let args = msg.get("arguments").cloned().unwrap_or(Value::Null);

            match command.as_str() {
                "initialize" => self.handle_initialize(req_seq)?,
                "launch" => self.handle_launch(req_seq, &args)?,
                "setBreakpoints" => self.handle_set_breakpoints(req_seq, &args)?,
                "setFunctionBreakpoints" => self.handle_set_function_breakpoints(req_seq, &args)?,
                "configurationDone" => self.handle_configuration_done(req_seq)?,
                "threads" => self.handle_threads(req_seq)?,
                "stackTrace" => self.handle_stack_trace(req_seq, &args)?,
                "scopes" => self.handle_scopes(req_seq, &args)?,
                "variables" => self.handle_variables(req_seq, &args)?,
                "evaluate" => self.handle_evaluate(req_seq, &args)?,
                "continue" => self.handle_continue(req_seq)?,
                "pause" => self.handle_pause(req_seq)?,
                "next" | "stepIn" | "stepOut" => {
                    self.send_response(req_seq, &command, true, None, None)?;
                    self.handle_continue_event()?;
                }
                "terminate" => {
                    self.stop_child();
                    self.send_response(req_seq, "terminate", true, None, None)?;
                }
                "disconnect" => {
                    self.stop_child();
                    self.send_response(req_seq, "disconnect", true, None, None)?;
                    break;
                }
                other => {
                    self.send_response(
                        req_seq,
                        other,
                        false,
                        Some(&format!("unsupported DAP command: {other}")),
                        None,
                    )?;
                }
            }
        }
        self.stop_child();
        Ok(())
    }

    fn send_response(
        &self,
        request_seq: u64,
        command: &str,
        success: bool,
        message: Option<&str>,
        body: Option<Value>,
    ) -> Result<()> {
        self.out
            .lock()
            .unwrap()
            .send_response(request_seq, command, success, message, body)
    }

    fn send_event(&self, event: &str, body: Option<Value>) -> Result<()> {
        self.out.lock().unwrap().send_event(event, body)
    }

    fn handle_initialize(&mut self, req_seq: u64) -> Result<()> {
        self.send_response(
            req_seq,
            "initialize",
            true,
            None,
            Some(json!({
                "supportsConfigurationDoneRequest": true,
                "supportsFunctionBreakpoints": true,
                "supportsEvaluateForHovers": true,
                "supportsTerminateRequest": true,
                "supportsConditionalBreakpoints": false,
                "supportsHitConditionalBreakpoints": false,
                "supportsSetVariable": false,
            })),
        )?;
        self.send_event("initialized", None)?;
        Ok(())
    }

    fn handle_launch(&mut self, req_seq: u64, args: &Value) -> Result<()> {
        let Some(raw_program) = args
            .get("program")
            .or_else(|| args.get("dme"))
            .and_then(Value::as_str)
        else {
            return self.send_response(
                req_seq,
                "launch",
                false,
                Some("missing required `program` (path to .dme) in launch arguments"),
                None,
            );
        };
        let dme_path = normalize_path(Path::new(raw_program));
        if !dme_path.is_file() {
            return self.send_response(
                req_seq,
                "launch",
                false,
                Some(&format!("DME file not found: {}", dme_path.display())),
                None,
            );
        }

        let defines: Vec<String> = args
            .get("defines")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let parsed_defines: Vec<(String, String)> =
            defines.iter().map(|s| parse_define_arg(s)).collect();

        let index = match WorkspaceIndex::build(&dme_path, &parsed_defines, &HashMap::new()) {
            Ok(idx) => Arc::new(idx),
            Err(err) => {
                return self.send_response(
                    req_seq,
                    "launch",
                    false,
                    Some(&format!("failed to index {}: {err}", dme_path.display())),
                    None,
                );
            }
        };

        let explicit_bin = args
            .get("dmrunBin")
            .or_else(|| args.get("runtimeExecutable"))
            .and_then(Value::as_str)
            .map(PathBuf::from);
        let dmrun_bin = discover_dmrun_binary(explicit_bin.as_deref(), &dme_path);

        let headless = args
            .get("headless")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let fast = args.get("fast").and_then(Value::as_bool).unwrap_or(headless);
        let ticks = args.get("ticks").and_then(Value::as_u64);
        let http_port = args
            .get("httpPort")
            .and_then(Value::as_u64)
            .map(|p| p as u16);
        let lenient = args.get("lenient").and_then(Value::as_bool).unwrap_or(false);
        let stop_on_entry = args
            .get("stopOnEntry")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let extra_trace: Vec<String> = args
            .get("trace")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();

        {
            let mut st = self.state.lock().unwrap();
            st.index = Some(index);
            st.child_exited = None;
            st.live_stack.clear();
            st.stopped_frames = None;
            st.eval_results.clear();
        }

        self.launch_config = Some(LaunchConfig {
            dme_path,
            dmrun_bin,
            defines,
            lenient,
            headless,
            fast,
            ticks,
            http_port,
            stop_on_entry,
            extra_trace,
        });
        self.started = false;

        self.send_response(req_seq, "launch", true, None, None)?;
        Ok(())
    }

    fn handle_set_breakpoints(&mut self, req_seq: u64, args: &Value) -> Result<()> {
        let source_path = args
            .pointer("/source/path")
            .and_then(Value::as_str)
            .map(|p| normalize_path(Path::new(p)));
        let requested_lines: Vec<u32> = args
            .get("breakpoints")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|bp| bp.get("line").and_then(Value::as_u64).map(|l| l as u32))
                    .collect()
            })
            .or_else(|| {
                args.get("lines").and_then(Value::as_array).map(|arr| {
                    arr.iter()
                        .filter_map(|l| l.as_u64().map(|n| n as u32))
                        .collect()
                })
            })
            .unwrap_or_default();

        let mut response_bps = Vec::new();
        let extra = self
            .launch_config
            .as_ref()
            .map(|c| c.extra_trace.clone())
            .unwrap_or_default();

        let mut st = self.state.lock().unwrap();
        if let Some(ref sp) = source_path {
            st.breakpoints.retain(|bp| bp.source_path != *sp);
        }

        let index = st.index.clone();
        for line in requested_lines {
            let bp_id = self.next_bp_id;
            self.next_bp_id += 1;
            if let (Some(sp), Some(idx)) = (&source_path, &index) {
                if let Some(proc_range) = idx.proc_at(sp, line) {
                    let trace_pattern = proc_range.trace_pattern();
                    let qualified_name = proc_range.qualified_name();
                    st.breakpoints.push(BoundBreakpoint {
                        id: bp_id,
                        source_path: sp.clone(),
                        line,
                        trace_pattern,
                        qualified_name: qualified_name.clone(),
                        hits: 0,
                    });
                    response_bps.push(json!({
                        "id": bp_id,
                        "verified": true,
                        "line": line,
                        "source": {
                            "name": sp.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                            "path": sp.display().to_string()
                        },
                        "message": format!("Bound to {qualified_name}")
                    }));
                    continue;
                }
            }
            response_bps.push(json!({
                "id": bp_id,
                "verified": false,
                "line": line,
                "message": "Line is not inside a DM proc body"
            }));
        }
        st.sync_trace_file(&extra);
        drop(st);

        self.send_response(
            req_seq,
            "setBreakpoints",
            true,
            None,
            Some(json!({ "breakpoints": response_bps })),
        )
    }

    fn handle_set_function_breakpoints(&mut self, req_seq: u64, args: &Value) -> Result<()> {
        let names: Vec<String> = args
            .get("breakpoints")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|bp| bp.get("name").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let extra = self
            .launch_config
            .as_ref()
            .map(|c| c.extra_trace.clone())
            .unwrap_or_default();

        let mut response_bps = Vec::new();
        {
            let mut st = self.state.lock().unwrap();
            st.function_breakpoints = names.clone();
            for name in &names {
                let id = self.next_bp_id;
                self.next_bp_id += 1;
                response_bps.push(json!({
                    "id": id,
                    "verified": true,
                    "message": format!("Tracing proc pattern `{name}`")
                }));
            }
            st.sync_trace_file(&extra);
        }
        self.send_response(
            req_seq,
            "setFunctionBreakpoints",
            true,
            None,
            Some(json!({ "breakpoints": response_bps })),
        )
    }

    fn handle_configuration_done(&mut self, req_seq: u64) -> Result<()> {
        self.send_response(req_seq, "configurationDone", true, None, None)?;
        self.ensure_started()?;
        Ok(())
    }

    fn ensure_started(&mut self) -> Result<()> {
        if self.started {
            return Ok(());
        }
        let Some(cfg) = self.launch_config.clone() else {
            return Ok(());
        };
        self.started = true;

        let sid = SESSION_COUNTER.fetch_add(1, Ordering::Relaxed);
        let session_dir =
            std::env::temp_dir().join(format!("dmrun-dap-{}-{sid}", std::process::id()));
        fs::create_dir_all(&session_dir)?;
        let trace_file = session_dir.join("trace.txt");
        let eval_file = session_dir.join("eval.txt");
        fs::write(&eval_file, "")?;

        let initial_patterns = {
            let mut st = self.state.lock().unwrap();
            st.session_dir = Some(session_dir.clone());
            st.trace_file = Some(trace_file.clone());
            st.eval_file = Some(eval_file.clone());
            let pats = st.active_trace_patterns(&cfg.extra_trace);
            fs::write(&trace_file, pats.join("\n"))?;
            pats
        };

        if cfg.stop_on_entry {
            let entry_frame = self.entry_frame();
            self.state.lock().unwrap().stopped_frames = Some(vec![entry_frame]);
            self.send_event(
                "stopped",
                Some(json!({
                    "reason": "entry",
                    "threadId": 1,
                    "allThreadsStopped": true
                })),
            )?;
        }

        let mut cmd = Command::new(&cfg.dmrun_bin);
        cmd.arg("run").arg(&cfg.dme_path);
        if cfg.lenient {
            cmd.arg("--lenient");
        }
        for def in &cfg.defines {
            cmd.arg("-D").arg(def);
        }
        if cfg.headless {
            cmd.arg("--headless");
            if cfg.fast {
                cmd.arg("--fast");
            }
            if let Some(ticks) = cfg.ticks {
                cmd.arg("--ticks").arg(ticks.to_string());
            }
        } else {
            let port = cfg.http_port.unwrap_or_else(pick_free_port);
            cmd.arg("--http").arg(port.to_string());
            self.send_event(
                "output",
                Some(json!({
                    "category": "console",
                    "output": format!("[dmrun-dap] Launching {} on http://127.0.0.1:{port}/\n", cfg.dme_path.display())
                })),
            )?;
        }

        if !initial_patterns.is_empty() {
            cmd.env("DMRUN_TRACE", initial_patterns.join(","));
        }
        cmd.env("DMRUN_TRACE_FILE", &trace_file);
        cmd.env("DMRUN_EVAL_FILE", &eval_file);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                self.send_event(
                    "output",
                    Some(json!({
                        "category": "stderr",
                        "output": format!("[dmrun-dap] Failed to launch `{}`: {err}\n", cfg.dmrun_bin.display())
                    })),
                )?;
                self.state.lock().unwrap().child_exited = Some(-1);
                self.send_event("terminated", None)?;
                return Ok(());
            }
        };

        let pid = child.id();
        self.send_event(
            "process",
            Some(json!({
                "name": cfg.dme_path.display().to_string(),
                "systemProcessId": pid,
                "isLocalProcess": true,
                "startMethod": "launch"
            })),
        )?;

        if let Some(stdout) = child.stdout.take() {
            let out = Arc::clone(&self.out);
            std::thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let _ = out.lock().unwrap().send_event(
                        "output",
                        Some(json!({
                            "category": "stdout",
                            "output": format!("{line}\n")
                        })),
                    );
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let out = Arc::clone(&self.out);
            let state = Arc::clone(&self.state);
            let eval_cv = Arc::clone(&self.eval_cv);
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    let _ = out.lock().unwrap().send_event(
                        "output",
                        Some(json!({
                            "category": "stderr",
                            "output": format!("{line}\n")
                        })),
                    );
                    process_dmrun_stderr_line(&line, &state, &eval_cv, &out);
                }
                // Signal completion when stderr closes (child process finished).
                let mut st = state.lock().unwrap();
                if st.child_exited.is_none() {
                    st.child_exited = Some(0);
                }
                eval_cv.notify_all();
                drop(st);
                let _ = out
                    .lock()
                    .unwrap()
                    .send_event("exited", Some(json!({ "exitCode": 0 })));
                let _ = out.lock().unwrap().send_event("terminated", None);
            });
        }

        self.child = Some(child);
        Ok(())
    }

    fn entry_frame(&self) -> TraceFrame {
        let st = self.state.lock().unwrap();
        if let Some(idx) = &st.index {
            if let Some((path, pr)) = idx.find_proc_location("/world/New") {
                return TraceFrame {
                    name: pr.qualified_name(),
                    source_path: Some(path),
                    line: pr.start_line,
                    column: pr.start_col as u32,
                    src_val: "/world".to_owned(),
                    usr_val: "null".to_owned(),
                    args: Vec::new(),
                    depth: 0,
                    last_return: None,
                };
            }
        }
        TraceFrame {
            name: "/world/New".to_owned(),
            source_path: self.launch_config.as_ref().map(|c| c.dme_path.clone()),
            line: 1,
            column: 1,
            src_val: "/world".to_owned(),
            usr_val: "null".to_owned(),
            args: Vec::new(),
            depth: 0,
            last_return: None,
        }
    }

    fn handle_threads(&mut self, req_seq: u64) -> Result<()> {
        self.send_response(
            req_seq,
            "threads",
            true,
            None,
            Some(json!({
                "threads": [
                    { "id": 1, "name": "DM World Main Loop" }
                ]
            })),
        )
    }

    fn handle_stack_trace(&mut self, req_seq: u64, _args: &Value) -> Result<()> {
        let frames: Vec<TraceFrame> = {
            let st = self.state.lock().unwrap();
            if let Some(stopped) = &st.stopped_frames {
                stopped.clone()
            } else if !st.live_stack.is_empty() {
                st.live_stack.clone()
            } else {
                vec![self.entry_frame_unlocked(&st)]
            }
        };

        let dap_frames: Vec<Value> = frames
            .iter()
            .rev()
            .enumerate()
            .map(|(idx, frame)| {
                let mut obj = json!({
                    "id": idx + 1,
                    "name": frame.name,
                    "line": frame.line,
                    "column": frame.column.max(1),
                });
                if let Some(sp) = &frame.source_path {
                    obj["source"] = json!({
                        "name": sp.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                        "path": sp.display().to_string()
                    });
                }
                obj
            })
            .collect();

        self.send_response(
            req_seq,
            "stackTrace",
            true,
            None,
            Some(json!({
                "totalFrames": dap_frames.len(),
                "stackFrames": dap_frames
            })),
        )
    }

    fn entry_frame_unlocked(&self, st: &SharedDebugState) -> TraceFrame {
        if let Some(idx) = &st.index {
            if let Some((path, pr)) = idx.find_proc_location("/world/New") {
                return TraceFrame {
                    name: pr.qualified_name(),
                    source_path: Some(path),
                    line: pr.start_line,
                    column: pr.start_col as u32,
                    src_val: "/world".to_owned(),
                    usr_val: "null".to_owned(),
                    args: Vec::new(),
                    depth: 0,
                    last_return: None,
                };
            }
        }
        TraceFrame {
            name: "/world/New".to_owned(),
            source_path: self.launch_config.as_ref().map(|c| c.dme_path.clone()),
            line: 1,
            column: 1,
            src_val: "/world".to_owned(),
            usr_val: "null".to_owned(),
            args: Vec::new(),
            depth: 0,
            last_return: None,
        }
    }

    fn handle_scopes(&mut self, req_seq: u64, args: &Value) -> Result<()> {
        let frame_id = args.get("frameId").and_then(Value::as_u64).unwrap_or(1);
        self.send_response(
            req_seq,
            "scopes",
            true,
            None,
            Some(json!({
                "scopes": [
                    {
                        "name": "Locals & Arguments",
                        "variablesReference": frame_id * 10 + 1,
                        "expensive": false
                    },
                    {
                        "name": "World Globals",
                        "variablesReference": frame_id * 10 + 2,
                        "expensive": false
                    },
                    {
                        "name": "Breakpoints & Trace",
                        "variablesReference": frame_id * 10 + 3,
                        "expensive": false
                    }
                ]
            })),
        )
    }

    fn handle_variables(&mut self, req_seq: u64, args: &Value) -> Result<()> {
        let var_ref = args
            .get("variablesReference")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let scope_kind = var_ref % 10;
        let frame_idx = (var_ref / 10).saturating_sub(1) as usize;

        let st = self.state.lock().unwrap();
        let mut vars = Vec::new();
        match scope_kind {
            1 => {
                // Locals & Arguments for the selected frame.
                let frames = st
                    .stopped_frames
                    .as_ref()
                    .unwrap_or(&st.live_stack);
                let frame = frames
                    .iter()
                    .rev()
                    .nth(frame_idx)
                    .cloned()
                    .unwrap_or_else(|| self.entry_frame_unlocked(&st));
                vars.push(json!({
                    "name": "src",
                    "value": frame.src_val,
                    "type": "datum",
                    "variablesReference": 0
                }));
                vars.push(json!({
                    "name": "usr",
                    "value": if frame.usr_val.is_empty() { "null" } else { &frame.usr_val },
                    "type": "mob",
                    "variablesReference": 0
                }));
                vars.push(json!({
                    "name": "depth",
                    "value": frame.depth.to_string(),
                    "type": "num",
                    "variablesReference": 0
                }));
                for (pname, pval) in &frame.args {
                    vars.push(json!({
                        "name": pname,
                        "value": pval,
                        "type": "arg",
                        "variablesReference": 0
                    }));
                }
                if let Some(ret) = &frame.last_return {
                    vars.push(json!({
                        "name": ". (return)",
                        "value": ret,
                        "type": "value",
                        "variablesReference": 0
                    }));
                }
            }
            2 => {
                // World & global constants from the indexed ObjectTree.
                if let Some(idx) = &st.index {
                    if let Some(world_ty) = idx.tree.find("/world") {
                        for key in ["name", "mob", "view", "fps", "icon_size"] {
                            if let Some(val) = world_ty.get_value(key).and_then(|v| v.constant.as_ref()) {
                                vars.push(json!({
                                    "name": format!("world.{key}"),
                                    "value": format_constant(val),
                                    "type": "world",
                                    "variablesReference": 0
                                }));
                            }
                        }
                    }
                    for (name, tv) in idx.tree.root().vars.iter() {
                        if tv.value.location.is_builtins() {
                            continue;
                        }
                        let rendered = tv
                            .value
                            .constant
                            .as_ref()
                            .map(format_constant)
                            .unwrap_or_else(|| "null".to_owned());
                        vars.push(json!({
                            "name": name,
                            "value": rendered,
                            "type": "global",
                            "variablesReference": 0
                        }));
                    }
                }
            }
            3 => {
                for bp in &st.breakpoints {
                    vars.push(json!({
                        "name": bp.qualified_name,
                        "value": format!("hits={} (line {})", bp.hits, bp.line),
                        "type": "breakpoint",
                        "variablesReference": 0
                    }));
                }
                if let Some(err) = &st.last_runtime_error {
                    vars.push(json!({
                        "name": "lastRuntimeError",
                        "value": err,
                        "type": "error",
                        "variablesReference": 0
                    }));
                }
            }
            _ => {}
        }
        drop(st);

        self.send_response(
            req_seq,
            "variables",
            true,
            None,
            Some(json!({ "variables": vars })),
        )
    }

    fn handle_evaluate(&mut self, req_seq: u64, args: &Value) -> Result<()> {
        let expr = args
            .get("expression")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if expr.is_empty() {
            return self.send_response(
                req_seq,
                "evaluate",
                false,
                Some("empty evaluate expression"),
                None,
            );
        }

        // 1. Check active frame locals (`src`, `usr`, captured parameters).
        {
            let st = self.state.lock().unwrap();
            let top = st
                .stopped_frames
                .as_ref()
                .and_then(|v| v.last())
                .or_else(|| st.live_stack.last());
            if let Some(frame) = top {
                if expr == "src" {
                    return self.send_response(
                        req_seq,
                        "evaluate",
                        true,
                        None,
                        Some(json!({ "result": frame.src_val, "variablesReference": 0 })),
                    );
                }
                if expr == "usr" {
                    let v = if frame.usr_val.is_empty() {
                        "null".to_owned()
                    } else {
                        frame.usr_val.clone()
                    };
                    return self.send_response(
                        req_seq,
                        "evaluate",
                        true,
                        None,
                        Some(json!({ "result": v, "variablesReference": 0 })),
                    );
                }
                if let Some((_, val)) = frame.args.iter().find(|(k, _)| k == expr) {
                    return self.send_response(
                        req_seq,
                        "evaluate",
                        true,
                        None,
                        Some(json!({ "result": val, "variablesReference": 0 })),
                    );
                }
            }
        }

        // 2. Live evaluation via DMRUN_EVAL_FILE while child `dmrun` is running.
        let live_result = self.try_live_eval(expr);
        if let Some(res) = live_result {
            return self.send_response(
                req_seq,
                "evaluate",
                true,
                None,
                Some(json!({
                    "result": res,
                    "type": "dm-runtime",
                    "variablesReference": 0
                })),
            );
        }

        // 3. Static fallback against indexed ObjectTree constants & macros.
        if let Some(static_val) = self.try_static_eval(expr) {
            return self.send_response(
                req_seq,
                "evaluate",
                true,
                None,
                Some(json!({
                    "result": static_val,
                    "type": "dm-const",
                    "variablesReference": 0
                })),
            );
        }

        self.send_response(
            req_seq,
            "evaluate",
            false,
            Some(&format!("unable to evaluate `{expr}` (runtime not active or symbol not found)")),
            None,
        )
    }

    fn try_live_eval(&self, expr: &str) -> Option<String> {
        let eval_file = {
            let st = self.state.lock().unwrap();
            if st.child_exited.is_some() {
                return None;
            }
            st.eval_file.clone()?
        };

        // Rewrite `world.foo` -> `#1.foo` and `world` -> `#1` to match dmrun's eval_var_path.
        let wire_expr = rewrite_world_eval(expr);
        {
            let mut st = self.state.lock().unwrap();
            st.eval_results.retain(|(e, _)| e != &wire_expr);
        }
        fs::write(&eval_file, format!("{wire_expr}\n")).ok()?;

        let deadline = Instant::now() + Duration::from_millis(3500);
        let mut st = self.state.lock().unwrap();
        loop {
            if let Some(pos) = st.eval_results.iter().position(|(e, _)| e == &wire_expr) {
                let (_, value) = st.eval_results.remove(pos).unwrap();
                return Some(value);
            }
            if st.child_exited.is_some() {
                return None;
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let (guard, timeout) = self.eval_cv.wait_timeout(st, deadline - now).unwrap();
            st = guard;
            if timeout.timed_out() {
                return None;
            }
        }
    }

    fn try_static_eval(&self, expr: &str) -> Option<String> {
        let st = self.state.lock().unwrap();
        let idx = st.index.as_ref()?;
        if let Some(rest) = expr.strip_prefix("world.") {
            let world_ty = idx.tree.find("/world")?;
            let c = world_ty.get_value(rest)?.constant.as_ref()?;
            return Some(format_constant(c));
        }
        if let Some((path, field)) = expr.rsplit_once('.') {
            if path.starts_with('/') {
                let ty = idx.tree.find(path)?;
                let c = ty.get_value(field)?.constant.as_ref()?;
                return Some(format_constant(c));
            }
        }
        if let Some(c) = idx.tree.root().get_value(expr).and_then(|v| v.constant.as_ref()) {
            return Some(format_constant(c));
        }
        if let Some(m) = idx.macros.get(expr) {
            return Some(m.signature.clone());
        }
        None
    }

    fn handle_continue(&mut self, req_seq: u64) -> Result<()> {
        self.state.lock().unwrap().stopped_frames = None;
        self.send_response(
            req_seq,
            "continue",
            true,
            None,
            Some(json!({ "allThreadsContinued": true })),
        )?;
        self.handle_continue_event()
    }

    fn handle_continue_event(&self) -> Result<()> {
        self.send_event(
            "continued",
            Some(json!({
                "threadId": 1,
                "allThreadsContinued": true
            })),
        )
    }

    fn handle_pause(&mut self, req_seq: u64) -> Result<()> {
        {
            let mut st = self.state.lock().unwrap();
            let snapshot = if st.live_stack.is_empty() {
                vec![self.entry_frame_unlocked(&st)]
            } else {
                st.live_stack.clone()
            };
            st.stopped_frames = Some(snapshot);
        }
        self.send_response(req_seq, "pause", true, None, None)?;
        self.send_event(
            "stopped",
            Some(json!({
                "reason": "pause",
                "threadId": 1,
                "allThreadsStopped": true
            })),
        )
    }

    fn stop_child(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let session_dir = {
            let mut st = self.state.lock().unwrap();
            st.child_exited = Some(0);
            self.eval_cv.notify_all();
            st.session_dir.take()
        };
        if let Some(dir) = session_dir {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

impl<W: Write + Send + 'static> Drop for DapServer<W> {
    fn drop(&mut self) {
        self.stop_child();
    }
}

fn process_dmrun_stderr_line<W: Write + Send + 'static>(
    line: &str,
    state: &Arc<Mutex<SharedDebugState>>,
    eval_cv: &Arc<Condvar>,
    out: &Arc<Mutex<DapWriter<W>>>,
) {
    if let Some(rest) = line.strip_prefix("[eval] ") {
        if let Some((expr, val)) = rest.split_once(" = ") {
            let mut st = state.lock().unwrap();
            st.eval_results
                .push_back((expr.trim().to_owned(), val.trim().to_owned()));
            eval_cv.notify_all();
        }
        return;
    }

    if let Some(rest) = line.strip_prefix("[trace] <- ") {
        // Format: `[trace] <- /world/New = Null depth=0` or `error: ... depth=0`
        let mut st = state.lock().unwrap();
        if let Some(top) = st.live_stack.last_mut() {
            top.last_return = Some(rest.to_owned());
        }
        st.live_stack.pop();
        return;
    }

    if let Some(rest) = line.strip_prefix("[trace] ") {
        if rest.starts_with("patterns now ") {
            return;
        }
        if let Some(parsed) = parse_trace_enter_line(rest) {
            let mut hit_event: Option<Value> = None;
            {
                let mut st = state.lock().unwrap();
                let (source_path, line_num, col_num, param_names) = st
                    .index
                    .as_ref()
                    .and_then(|idx| idx.find_proc_location(&parsed.full_proc))
                    .map(|(p, pr)| (Some(p), pr.start_line, pr.start_col as u32, pr.params.clone()))
                    .unwrap_or((None, 1, 1, Vec::new()));

                let named_args: Vec<(String, String)> = parsed
                    .raw_args
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let name = param_names
                            .get(i)
                            .cloned()
                            .unwrap_or_else(|| format!("arg{}", i + 1));
                        (name, v)
                    })
                    .collect();

                let frame = TraceFrame {
                    name: parsed.full_proc.clone(),
                    source_path,
                    line: line_num,
                    column: col_num,
                    src_val: parsed.src_val,
                    usr_val: parsed.usr_val,
                    args: named_args,
                    depth: parsed.depth,
                    last_return: None,
                };
                st.live_stack.push(frame);

                // Match against active breakpoints.
                let mut matched_ids = Vec::new();
                for bp in &mut st.breakpoints {
                    if parsed.full_proc == bp.trace_pattern
                        || parsed.full_proc.contains(&bp.trace_pattern)
                    {
                        bp.hits += 1;
                        matched_ids.push(bp.id);
                    }
                }
                let matched_fn = st
                    .function_breakpoints
                    .iter()
                    .any(|p| parsed.full_proc.contains(p.as_str()));

                if (!matched_ids.is_empty() || matched_fn) && st.stopped_frames.is_none() {
                    st.stopped_frames = Some(st.live_stack.clone());
                    hit_event = Some(json!({
                        "reason": "breakpoint",
                        "threadId": 1,
                        "allThreadsStopped": true,
                        "hitBreakpointIds": matched_ids
                    }));
                }
            }
            if let Some(body) = hit_event {
                let _ = out.lock().unwrap().send_event("stopped", Some(body));
            }
        }
        return;
    }

    if line.starts_with("Runtime in ") {
        let mut st = state.lock().unwrap();
        st.last_runtime_error = Some(line.to_owned());
    }
}

struct ParsedTraceEnter {
    full_proc: String,
    src_val: String,
    usr_val: String,
    raw_args: Vec<String>,
    depth: u32,
}

fn parse_trace_enter_line(rest: &str) -> Option<ParsedTraceEnter> {
    // Format from server/src/interp/call.rs:
    // `{full} src={src} usr={usr} args=[{args}] depth={depth}`
    let (full_proc, after_proc) = rest.split_once(" src=")?;
    let (src_val, after_src) = after_proc.split_once(" usr=")?;
    let (usr_val, after_usr) = after_src.split_once(" args=[")?;
    let (args_str, after_args) = after_usr.rsplit_once("] depth=")?;
    let depth = after_args.trim().parse::<u32>().unwrap_or(0);
    let raw_args = if args_str.trim().is_empty() {
        Vec::new()
    } else {
        args_str.split(", ").map(str::to_owned).collect()
    };
    Some(ParsedTraceEnter {
        full_proc: full_proc.trim().to_owned(),
        src_val: src_val.trim().to_owned(),
        usr_val: usr_val.trim().to_owned(),
        raw_args,
        depth,
    })
}

fn rewrite_world_eval(expr: &str) -> String {
    if expr == "world" {
        "#1".to_owned()
    } else if let Some(rest) = expr.strip_prefix("world.") {
        format!("#1.{rest}")
    } else {
        expr.to_owned()
    }
}

fn pick_free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(18390)
}

fn discover_dmrun_binary(explicit: Option<&Path>, dme_path: &Path) -> PathBuf {
    let bin_name = if cfg!(windows) { "dmrun.exe" } else { "dmrun" };
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    for var in ["DMRUN_BIN", "DMRUN"] {
        if let Ok(env_bin) = std::env::var(var) {
            let p = PathBuf::from(env_bin.trim());
            if p.is_file() {
                return p;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [dir.join(bin_name), dir.join("bin").join(bin_name)] {
                if cand.is_file() {
                    return normalize_path(&cand);
                }
            }
        }
    }
    if let Ok(client_home) = std::env::var("DMRUN_CLIENT_HOME") {
        let base = PathBuf::from(client_home.trim());
        for cand in [base.join(bin_name), base.join("bin").join(bin_name)] {
            if cand.is_file() {
                return normalize_path(&cand);
            }
        }
    }
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Some(parent) = dme_path.parent() {
        roots.push(parent.to_path_buf());
        if let Some(gp) = parent.parent() {
            roots.push(gp.to_path_buf());
            if let Some(ggp) = gp.parent() {
                roots.push(ggp.to_path_buf());
            }
        }
    }
    for root in roots {
        for rel in [
            "target/release",
            "target/fast-release",
            "server/target/fast-release",
            "server/target/release",
            "../../target/release",
            "../../target/fast-release",
            "../../server/target/fast-release",
            "../../server/target/release",
        ] {
            let cand = root.join(rel).join(bin_name);
            if cand.is_file() {
                return normalize_path(&cand);
            }
        }
    }
    PathBuf::from(bin_name)
}
