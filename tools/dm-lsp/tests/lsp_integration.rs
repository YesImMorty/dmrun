use std::fs;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use dmrun_lsp::rpc::{read_message, write_message};
use dmrun_lsp::workspace::{path_to_uri, uri_to_path};
use serde_json::{json, Value};

struct LspClient {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    notifications: Vec<Value>,
}

impl LspClient {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dmrun-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn dmrun-lsp");
        let stdin = BufWriter::new(child.stdin.take().unwrap());
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
            notifications: Vec::new(),
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        write_message(
            &mut self.stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params
            }),
        )
        .expect("write LSP request");
        loop {
            let msg = read_message(&mut self.stdout)
                .expect("read LSP message")
                .expect("unexpected EOF waiting for LSP response");
            if msg.get("id").and_then(Value::as_i64) == Some(id) {
                assert!(
                    msg.get("error").is_none(),
                    "LSP request {method} returned error: {msg}"
                );
                return msg.get("result").cloned().unwrap_or(Value::Null);
            }
            self.notifications.push(msg);
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        write_message(
            &mut self.stdin,
            &json!({
                "jsonrpc": "2.0",
                "method": method,
                "params": params
            }),
        )
        .expect("write LSP notification");
    }

    fn wait_for_diagnostics_for(&mut self, target_path: &Path) -> Vec<Value> {
        let target = target_path.canonicalize().unwrap_or_else(|_| target_path.to_path_buf());
        if let Some(pos) = self.notifications.iter().position(|n| {
            n.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
                && n.pointer("/params/uri")
                    .and_then(Value::as_str)
                    .and_then(uri_to_path)
                    .is_some_and(|p| p == target)
        }) {
            let msg = self.notifications.remove(pos);
            return msg
                .pointer("/params/diagnostics")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
        }
        loop {
            let msg = read_message(&mut self.stdout)
                .expect("read LSP notification")
                .expect("unexpected EOF waiting for publishDiagnostics");
            if msg.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
                && msg
                    .pointer("/params/uri")
                    .and_then(Value::as_str)
                    .and_then(uri_to_path)
                    .is_some_and(|p| p == target)
            {
                return msg
                    .pointer("/params/diagnostics")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
            }
            self.notifications.push(msg);
        }
    }

    fn shutdown_and_exit(mut self) {
        let res = self.request("shutdown", Value::Null);
        assert_eq!(res, Value::Null);
        self.notify("exit", Value::Null);
        let status = self.child.wait().expect("wait dmrun-lsp");
        assert!(status.success(), "dmrun-lsp exited with {status}");
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn hello_world_lsp_end_to_end() {
    let hello_dir = repo_root().join("examples/hello");
    let world_dm = hello_dir.join("code/world.dm");
    let mobs_dm = hello_dir.join("code/mobs.dm");
    let objs_dm = hello_dir.join("code/objs.dm");
    let helpers_dm = hello_dir.join("code/helpers.dm");
    let hello_dme = hello_dir.join("hello.dme");

    let mut client = LspClient::spawn();

    // 1. initialize + initialized
    let init = client.request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_uri(&hello_dir).unwrap(),
            "capabilities": {}
        }),
    );
    assert_eq!(init.pointer("/capabilities/definitionProvider"), Some(&json!(true)));
    assert_eq!(init.pointer("/capabilities/hoverProvider"), Some(&json!(true)));
    assert_eq!(init.pointer("/capabilities/documentSymbolProvider"), Some(&json!(true)));
    assert_eq!(init.pointer("/capabilities/workspaceSymbolProvider"), Some(&json!(true)));
    client.notify("initialized", json!({}));

    // 2. didOpen -> publishDiagnostics with zero errors
    let world_text = fs::read_to_string(&world_dm).unwrap();
    let world_uri = path_to_uri(&world_dm).unwrap();
    client.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": world_uri,
                "languageId": "dm",
                "version": 1,
                "text": world_text
            }
        }),
    );
    let diags = client.wait_for_diagnostics_for(&world_dm);
    assert!(diags.is_empty(), "expected clean diagnostics for hello/world.dm, got {diags:?}");

    // 3. Goto-definition: `/mob/player` in world.dm line 3 (0-based line 2: `\tmob = /mob/player`)
    let def_player = client.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": world_uri },
            "position": { "line": 2, "character": 14 }
        }),
    );
    let def_player_path = uri_to_path(def_player["uri"].as_str().unwrap()).unwrap();
    assert_eq!(def_player_path, mobs_dm.canonicalize().unwrap());
    assert_eq!(def_player.pointer("/range/start/line"), Some(&json!(4)));

    // 4. Goto-definition: `/obj/toy` in world.dm line 8 (0-based line 7)
    let world_line7 = world_text.lines().nth(7).unwrap();
    let toy_col = world_line7.find("/obj/toy").unwrap() + 5;
    let def_toy = client.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": world_uri },
            "position": { "line": 7, "character": toy_col }
        }),
    );
    assert_eq!(
        uri_to_path(def_toy["uri"].as_str().unwrap()).unwrap(),
        objs_dm.canonicalize().unwrap()
    );
    assert_eq!(def_toy.pointer("/range/start/line"), Some(&json!(0)));

    // 5. Goto-definition: `english_list` call in mobs.dm -> helpers.dm
    let mobs_text = fs::read_to_string(&mobs_dm).unwrap();
    let mobs_uri = path_to_uri(&mobs_dm).unwrap();
    let call_line_idx = mobs_text
        .lines()
        .position(|l| l.contains("english_list(seen)"))
        .unwrap();
    let call_col = mobs_text
        .lines()
        .nth(call_line_idx)
        .unwrap()
        .find("english_list")
        .unwrap()
        + 3;
    let def_helper = client.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": mobs_uri },
            "position": { "line": call_line_idx, "character": call_col }
        }),
    );
    assert_eq!(
        uri_to_path(def_helper["uri"].as_str().unwrap()).unwrap(),
        helpers_dm.canonicalize().unwrap()
    );
    assert_eq!(def_helper.pointer("/range/start/line"), Some(&json!(2)));

    // 6. Goto-definition on `#include "code/mobs.dm"` in hello.dme
    let dme_uri = path_to_uri(&hello_dme).unwrap();
    let def_inc = client.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": dme_uri },
            "position": { "line": 3, "character": 15 }
        }),
    );
    assert_eq!(
        uri_to_path(def_inc["uri"].as_str().unwrap()).unwrap(),
        mobs_dm.canonicalize().unwrap()
    );

    // 7. Hover on `/obj/toy` -> type path & parent hierarchy
    let hover_toy = client.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": world_uri },
            "position": { "line": 7, "character": toy_col }
        }),
    );
    let hover_toy_md = hover_toy.pointer("/contents/value").and_then(Value::as_str).unwrap();
    assert!(hover_toy_md.contains("/obj/toy"), "hover missing /obj/toy: {hover_toy_md}");
    assert!(hover_toy_md.contains("/atom/movable"), "hover missing hierarchy: {hover_toy_md}");

    // 8. Hover on `english_list` -> signature with params
    let hover_helper = client.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": mobs_uri },
            "position": { "line": call_line_idx, "character": call_col }
        }),
    );
    let hover_helper_md = hover_helper
        .pointer("/contents/value")
        .and_then(Value::as_str)
        .unwrap();
    assert!(
        hover_helper_md.contains("english_list") && hover_helper_md.contains("nothing_text"),
        "unexpected hover for english_list: {hover_helper_md}"
    );

    // 9. Hover on `world.name` inside mobs.dm
    let world_name_line = mobs_text
        .lines()
        .position(|l| l.contains("world.name"))
        .unwrap();
    let world_name_col = mobs_text
        .lines()
        .nth(world_name_line)
        .unwrap()
        .find("world.name")
        .unwrap()
        + 7;
    let hover_world_name = client.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": mobs_uri },
            "position": { "line": world_name_line, "character": world_name_col }
        }),
    );
    let hover_wn_md = hover_world_name
        .pointer("/contents/value")
        .and_then(Value::as_str)
        .unwrap();
    assert!(
        hover_wn_md.contains("Hello Station"),
        "expected constant value Hello Station in hover: {hover_wn_md}"
    );

    // 10. Completion: path children after `/obj/toy/` and member completion after `world.`
    let edited_world = format!("{world_text}\n/proc/_lsp_probe()\n\tvar/t = /obj/toy/\n\tvar/n = world.\n");
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": world_uri, "version": 2 },
            "contentChanges": [{ "text": edited_world }]
        }),
    );
    let probe_lines: Vec<&str> = edited_world.lines().collect();
    let path_comp_line = probe_lines.iter().position(|l| l.contains("/obj/toy/")).unwrap();
    let path_comp_col = probe_lines[path_comp_line].len();
    let path_items = client
        .request(
            "textDocument/completion",
            json!({
                "textDocument": { "uri": world_uri },
                "position": { "line": path_comp_line, "character": path_comp_col }
            }),
        )
        .as_array()
        .cloned()
        .unwrap();
    let path_labels: Vec<&str> = path_items
        .iter()
        .filter_map(|i| i["label"].as_str())
        .collect();
    assert!(
        path_labels.contains(&"mech") && path_labels.contains(&"nuke") && path_labels.contains(&"ai"),
        "expected toy subtypes in completion: {path_labels:?}"
    );

    let member_comp_line = probe_lines.iter().rposition(|l| l.contains("world.")).unwrap();
    let member_comp_col = probe_lines[member_comp_line].len();
    let member_items = client
        .request(
            "textDocument/completion",
            json!({
                "textDocument": { "uri": world_uri },
                "position": { "line": member_comp_line, "character": member_comp_col }
            }),
        )
        .as_array()
        .cloned()
        .unwrap();
    let member_labels: Vec<&str> = member_items
        .iter()
        .filter_map(|i| i["label"].as_str())
        .collect();
    assert!(
        member_labels.contains(&"name")
            && member_labels.contains(&"maxx")
            && member_labels.contains(&"New")
            && !member_labels.contains(&"ANIMATION_CONTINUE"),
        "expected pure world members in completion: {member_labels:?}"
    );

    // General identifier completion inside a proc with prefix `eng` -> `english_list`
    let edited_ident = format!("{world_text}\n/proc/_lsp_probe2()\n\teng\n");
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": world_uri, "version": 3 },
            "contentChanges": [{ "text": edited_ident }]
        }),
    );
    let ident_lines: Vec<&str> = edited_ident.lines().collect();
    let ident_line = ident_lines.len() - 1;
    let ident_items = client
        .request(
            "textDocument/completion",
            json!({
                "textDocument": { "uri": world_uri },
                "position": { "line": ident_line, "character": ident_lines[ident_line].len() }
            }),
        )
        .as_array()
        .cloned()
        .unwrap();
    let ident_labels: Vec<&str> = ident_items.iter().filter_map(|i| i["label"].as_str()).collect();
    assert!(
        ident_labels.contains(&"english_list"),
        "expected global proc english_list in completion: {ident_labels:?}"
    );

    // 11. documentSymbol on objs.dm
    let objs_uri = path_to_uri(&objs_dm).unwrap();
    let doc_syms = client
        .request(
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": objs_uri } }),
        )
        .as_array()
        .cloned()
        .unwrap();
    let doc_sym_names: Vec<&str> = doc_syms.iter().filter_map(|s| s["name"].as_str()).collect();
    assert!(
        doc_sym_names.contains(&"/obj/toy")
            && doc_sym_names.contains(&"/obj/toy/mech")
            && doc_sym_names.contains(&"Click"),
        "unexpected document symbols: {doc_sym_names:?}"
    );

    // 12. workspace/symbol search
    let ws_syms = client
        .request("workspace/symbol", json!({ "query": "runtime" }))
        .as_array()
        .cloned()
        .unwrap();
    assert!(
        ws_syms
            .iter()
            .any(|s| s["name"].as_str() == Some("/mob/cat/runtime")),
        "expected /mob/cat/runtime in workspace symbols: {ws_syms:?}"
    );

    client.shutdown_and_exit();
}

#[test]
fn multi_file_fixture_macros_vars_and_live_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let dme = root.join("station.dme");
    let macros_dm = root.join("macros.dm");
    let items_dm = root.join("items.dm");
    let main_dm = root.join("main.dm");

    fs::write(
        &dme,
        "#include \"macros.dm\"\n#include \"items.dm\"\n#include \"main.dm\"\n",
    )
    .unwrap();
    fs::write(
        &macros_dm,
        "// Maximum battery capacity\n#define MAX_CHARGE 100\n#define SCALE_POWER(x) ((x) * 2)\n",
    )
    .unwrap();
    fs::write(
        &items_dm,
        "\
/obj/device
\tvar/const/POWER_LIMIT = 200
\tvar/charge = MAX_CHARGE
\t/// Drain energy from the device.
\tproc/drain(amount = 10)
\t\tcharge -= amount
\t\treturn charge

/obj/device/battery
\tname = \"power cell\"
\tdrain(amount = 10)
\t\treturn ..(SCALE_POWER(amount))
",
    )
    .unwrap();
    let main_initial = "\
/world/New()
\tvar/obj/device/battery/cell = new()
\tvar/rem = cell.drain(5)
\tvar/cap = MAX_CHARGE
\tvar/lim = cell.POWER_LIMIT
\tworld.log << \"[rem]/[cap]/[lim]\"
";
    fs::write(&main_dm, main_initial).unwrap();

    let mut client = LspClient::spawn();
    client.request(
        "initialize",
        json!({
            "rootUri": path_to_uri(root).unwrap(),
            "capabilities": {}
        }),
    );
    client.notify("initialized", json!({}));

    let main_uri = path_to_uri(&main_dm).unwrap();
    client.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": main_uri,
                "languageId": "dm",
                "version": 1,
                "text": main_initial
            }
        }),
    );
    let clean = client.wait_for_diagnostics_for(&main_dm);
    assert!(clean.is_empty(), "expected clean fixture, got {clean:?}");

    // Macro goto-definition (`MAX_CHARGE` on line 3)
    let def_macro = client.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": 3, "character": 15 }
        }),
    );
    assert_eq!(
        uri_to_path(def_macro["uri"].as_str().unwrap()).unwrap(),
        macros_dm.canonicalize().unwrap()
    );
    assert_eq!(def_macro.pointer("/range/start/line"), Some(&json!(1)));

    // Macro hover (`MAX_CHARGE`)
    let hover_macro = client.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": 3, "character": 15 }
        }),
    );
    let macro_md = hover_macro.pointer("/contents/value").and_then(Value::as_str).unwrap();
    assert!(
        macro_md.contains("#define MAX_CHARGE") && macro_md.contains("100"),
        "unexpected macro hover: {macro_md}"
    );

    // Typed local variable member goto-def (`cell.drain` on line 2)
    let def_drain = client.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": 2, "character": 18 }
        }),
    );
    assert_eq!(
        uri_to_path(def_drain["uri"].as_str().unwrap()).unwrap(),
        items_dm.canonicalize().unwrap()
    );

    // Hover on `cell.drain` shows override chain (`/obj/device/proc/drain`)
    let hover_drain = client.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": 2, "character": 18 }
        }),
    );
    let drain_md = hover_drain.pointer("/contents/value").and_then(Value::as_str).unwrap();
    assert!(
        drain_md.contains("/obj/device/battery/proc/drain")
            && drain_md.contains("Overrides")
            && drain_md.contains("/obj/device/proc/drain"),
        "expected override chain in hover: {drain_md}"
    );

    // Hover on `cell.POWER_LIMIT` shows const value 200
    let hover_const = client.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": 4, "character": 20 }
        }),
    );
    let const_md = hover_const.pointer("/contents/value").and_then(Value::as_str).unwrap();
    assert!(
        const_md.contains("const") && const_md.contains("200"),
        "expected const var value in hover: {const_md}"
    );

    // Live unsaved diagnostic via `didChange`
    let broken = format!("{main_initial}\n#error broken_live_overlay\n");
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": main_uri, "version": 2 },
            "contentChanges": [{ "text": broken }]
        }),
    );
    let err_diags = client.wait_for_diagnostics_for(&main_dm);
    assert!(
        err_diags.iter().any(|d| {
            d["severity"] == json!(1)
                && d["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("broken_live_overlay"))
        }),
        "expected #error diagnostic from live didChange overlay, got {err_diags:?}"
    );

    // Fix via `didChange` -> diagnostics cleared back to empty!
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": main_uri, "version": 3 },
            "contentChanges": [{ "text": main_initial }]
        }),
    );
    let cleared = client.wait_for_diagnostics_for(&main_dm);
    assert!(
        cleared.is_empty(),
        "expected diagnostics to clear after fixing overlay, got {cleared:?}"
    );

    // didSave
    client.notify(
        "textDocument/didSave",
        json!({
            "textDocument": { "uri": main_uri },
            "text": main_initial
        }),
    );
    let saved = client.wait_for_diagnostics_for(&main_dm);
    assert!(saved.is_empty());

    client.shutdown_and_exit();
}
