use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use dmrun_lsp::rpc::{read_message, write_message};
use serde_json::{json, Value};

struct DapClient {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_seq: u64,
    events: Vec<Value>,
}

impl DapClient {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dmrun-dap"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn dmrun-dap");
        let stdin = BufWriter::new(child.stdin.take().unwrap());
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next_seq: 1,
            events: Vec::new(),
        }
    }

    fn request(&mut self, command: &str, arguments: Option<Value>) -> Value {
        let seq = self.next_seq;
        self.next_seq += 1;
        let mut req = json!({
            "seq": seq,
            "type": "request",
            "command": command
        });
        if let Some(args) = arguments {
            req["arguments"] = args;
        }
        write_message(&mut self.stdin, &req).expect("write DAP request");
        loop {
            let msg = read_message(&mut self.stdout)
                .expect("read DAP message")
                .expect("unexpected EOF waiting for DAP response");
            if msg.get("type").and_then(Value::as_str) == Some("response")
                && msg.get("request_seq").and_then(Value::as_u64) == Some(seq)
            {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn wait_for_event(&mut self, event_name: &str) -> Value {
        if let Some(pos) = self
            .events
            .iter()
            .position(|e| e.get("event").and_then(Value::as_str) == Some(event_name))
        {
            return self.events.remove(pos);
        }
        loop {
            let msg = read_message(&mut self.stdout)
                .expect("read DAP event")
                .expect("unexpected EOF waiting for DAP event");
            if msg.get("type").and_then(Value::as_str) == Some("event")
                && msg.get("event").and_then(Value::as_str) == Some(event_name)
            {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn drain_until_event_matching<F>(&mut self, predicate: F) -> Value
    where
        F: Fn(&Value) -> bool,
    {
        if let Some(pos) = self.events.iter().position(&predicate) {
            return self.events.remove(pos);
        }
        loop {
            let msg = read_message(&mut self.stdout)
                .expect("read DAP event")
                .expect("unexpected EOF waiting for matching DAP event");
            if predicate(&msg) {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn disconnect_and_wait(mut self) {
        let resp = self.request("disconnect", Some(json!({ "terminateDebuggee": true })));
        assert_eq!(resp["success"], json!(true), "disconnect failed: {resp}");
        let status = self.child.wait().expect("wait dmrun-dap");
        assert!(status.success(), "dmrun-dap exited with {status}");
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn find_dmrun_bin() -> PathBuf {
    if let Some(path) = std::env::var_os("DMRUN_BIN") {
        let path = PathBuf::from(path);
        assert!(path.is_file(), "invalid DMRUN_BIN: {}", path.display());
        return path.canonicalize().unwrap();
    }
    // Cargo puts the workspace binaries next to each other, including with a
    // custom profile, target triple, or CARGO_TARGET_DIR.
    let name = format!("dmrun{}", std::env::consts::EXE_SUFFIX);
    let dap = Path::new(env!("CARGO_BIN_EXE_dmrun-dap"));
    let root = repo_root();
    for path in [
        dap.with_file_name(&name),
        root.join("server/target/fast-release").join(&name),
        root.join("server/target/release").join(&name),
    ] {
        if path.is_file() {
            return path;
        }
    }
    panic!("build dmrun in the current workspace profile or set DMRUN_BIN")
}

#[test]
fn dap_launch_breakpoints_stack_variables_and_disconnect() {
    let root = repo_root();
    let dme = root.join("examples/hello/hello.dme");
    let world_dm = root.join("examples/hello/code/world.dm");
    let dmrun_bin = find_dmrun_bin();

    let mut client = DapClient::spawn();

    // 1. initialize -> response + initialized event
    let init = client.request(
        "initialize",
        Some(json!({
            "adapterID": "dmrun",
            "linesStartAt1": true,
            "columnsStartAt1": true
        })),
    );
    assert_eq!(init["success"], json!(true));
    assert_eq!(
        init.pointer("/body/supportsConfigurationDoneRequest"),
        Some(&json!(true))
    );
    client.wait_for_event("initialized");

    // 2. launch hello.dme in headless fast mode
    let launch = client.request(
        "launch",
        Some(json!({
            "program": dme.display().to_string(),
            "dmrunBin": dmrun_bin.display().to_string(),
            "headless": true,
            "fast": true,
            "ticks": 25
        })),
    );
    assert_eq!(launch["success"], json!(true), "launch failed: {launch}");

    // 3. setBreakpoints: line 8 (inside /world/New) verified; line 2 (var assign) unverified
    let bps = client.request(
        "setBreakpoints",
        Some(json!({
            "source": { "path": world_dm.display().to_string() },
            "breakpoints": [
                { "line": 8 },
                { "line": 2 }
            ]
        })),
    );
    assert_eq!(bps["success"], json!(true));
    let bp_list = bps.pointer("/body/breakpoints").and_then(Value::as_array).unwrap();
    assert_eq!(bp_list.len(), 2);
    assert_eq!(bp_list[0]["verified"], json!(true), "expected line 8 verified: {bp_list:?}");
    assert!(
        bp_list[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("/world/proc/New")),
        "unexpected bp message: {bp_list:?}"
    );
    assert_eq!(bp_list[1]["verified"], json!(false), "expected line 2 unverified: {bp_list:?}");

    // 4. configurationDone -> launches dmrun and hits /world/New breakpoint!
    let cfg_done = client.request("configurationDone", None);
    assert_eq!(cfg_done["success"], json!(true));

    let stopped = client.drain_until_event_matching(|e| {
        e.get("event").and_then(Value::as_str) == Some("stopped")
            && e.pointer("/body/reason").and_then(Value::as_str) == Some("breakpoint")
    });
    assert_eq!(stopped.pointer("/body/threadId"), Some(&json!(1)));

    // 5. threads -> stackTrace -> scopes -> variables
    let threads = client.request("threads", None);
    assert_eq!(threads["success"], json!(true));
    assert_eq!(
        threads.pointer("/body/threads/0/id"),
        Some(&json!(1))
    );

    let stack = client.request("stackTrace", Some(json!({ "threadId": 1 })));
    assert_eq!(stack["success"], json!(true));
    let top_frame = &stack["body"]["stackFrames"][0];
    assert_eq!(top_frame["name"], json!("/world/New"));
    assert_eq!(top_frame["line"], json!(6));
    let frame_id = top_frame["id"].as_u64().unwrap();

    let scopes = client.request("scopes", Some(json!({ "frameId": frame_id })));
    assert_eq!(scopes["success"], json!(true));
    let scope_arr = scopes["body"]["scopes"].as_array().unwrap();
    assert_eq!(scope_arr.len(), 3);

    let locals_ref = scope_arr[0]["variablesReference"].as_u64().unwrap();
    let locals = client.request("variables", Some(json!({ "variablesReference": locals_ref })));
    assert_eq!(locals["success"], json!(true));
    let local_vars = locals["body"]["variables"].as_array().unwrap();
    assert!(
        local_vars
            .iter()
            .any(|v| v["name"] == json!("src") && v["value"] == json!("/world")),
        "expected src=/world in locals: {local_vars:?}"
    );

    let globals_ref = scope_arr[1]["variablesReference"].as_u64().unwrap();
    let globals = client.request("variables", Some(json!({ "variablesReference": globals_ref })));
    let global_vars = globals["body"]["variables"].as_array().unwrap();
    assert!(
        global_vars
            .iter()
            .any(|v| v["name"] == json!("world.name") && v["value"] == json!("\"Hello Station\"")),
        "expected world.name in globals: {global_vars:?}"
    );

    // 6. evaluate frame local `src` and world constant `world.name`
    let eval_src = client.request("evaluate", Some(json!({ "expression": "src" })));
    assert_eq!(eval_src["success"], json!(true));
    assert_eq!(eval_src.pointer("/body/result"), Some(&json!("/world")));

    // 7. continue -> pause -> disconnect
    let cont = client.request("continue", Some(json!({ "threadId": 1 })));
    assert_eq!(cont["success"], json!(true));
    client.wait_for_event("continued");

    let pause = client.request("pause", Some(json!({ "threadId": 1 })));
    assert_eq!(pause["success"], json!(true));
    let pause_ev = client.drain_until_event_matching(|e| {
        e.get("event").and_then(Value::as_str) == Some("stopped")
            && e.pointer("/body/reason").and_then(Value::as_str) == Some("pause")
    });
    assert_eq!(pause_ev.pointer("/body/threadId"), Some(&json!(1)));

    // Confirm real world.log output was streamed via DAP output events.
    let saw_world_log = client.events.iter().any(|e| {
        e.get("event").and_then(Value::as_str) == Some("output")
            && e.pointer("/body/output")
                .and_then(Value::as_str)
                .is_some_and(|s| s.contains("Hello Station up:"))
    }) || {
        // Might still be arriving; wait for terminated if needed.
        let _ = client.wait_for_event("terminated");
        client.events.iter().any(|e| {
            e.get("event").and_then(Value::as_str) == Some("output")
                && e.pointer("/body/output")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.contains("Hello Station up:"))
        })
    };
    assert!(saw_world_log, "expected Hello Station world.log in DAP output events");

    client.disconnect_and_wait();
}

#[test]
fn dap_live_runtime_evaluate_over_eval_file() {
    let root = repo_root();
    let dme = root.join("examples/hello/hello.dme");
    let dmrun_bin = find_dmrun_bin();

    let mut client = DapClient::spawn();
    let init = client.request("initialize", Some(json!({ "adapterID": "dmrun" })));
    assert_eq!(init["success"], json!(true));
    client.wait_for_event("initialized");

    // Launch live ticking server on an ephemeral HTTP port so DMRUN_EVAL_FILE is serviced.
    let launch = client.request(
        "launch",
        Some(json!({
            "program": dme.display().to_string(),
            "dmrunBin": dmrun_bin.display().to_string(),
            "headless": false
        })),
    );
    assert_eq!(launch["success"], json!(true));
    assert_eq!(client.request("configurationDone", None)["success"], json!(true));

    // Wait for the server to boot and print its world.log ready line.
    client.drain_until_event_matching(|e| {
        e.get("event").and_then(Value::as_str) == Some("output")
            && e.pointer("/body/output")
                .and_then(Value::as_str)
                .is_some_and(|s| s.contains("Hello Station up:"))
    });

    // Live runtime evaluation of `world.name` (rewritten to `#1.name`) and a DM proc call!
    let eval_world = client.request("evaluate", Some(json!({ "expression": "world.name" })));
    assert_eq!(eval_world["success"], json!(true), "live eval failed: {eval_world}");
    assert_eq!(
        eval_world.pointer("/body/result"),
        Some(&json!("\"Hello Station\""))
    );
    assert_eq!(
        eval_world.pointer("/body/type"),
        Some(&json!("dm-runtime"))
    );

    let eval_call = client.request(
        "evaluate",
        Some(json!({ "expression": "call english_list(null)" })),
    );
    assert_eq!(eval_call["success"], json!(true), "live call eval failed: {eval_call}");
    assert_eq!(
        eval_call.pointer("/body/result"),
        Some(&json!("\"nothing\""))
    );
    assert_eq!(eval_call.pointer("/body/type"), Some(&json!("dm-runtime")));

    client.disconnect_and_wait();
}
