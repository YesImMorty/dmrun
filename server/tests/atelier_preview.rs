//! The preview accepts a finite scene vocabulary over pipes. Exercise actual
//! DM movement, dynamic edits and isolation at the process boundary.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdout, Command, Stdio};

struct Session {
    child: Child,
    reader: BufReader<ChildStdout>,
    dir: tempfile::TempDir,
}

impl Session {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // No project or inherited instance settings should reach the child VM.
        std::fs::write(
            dir.path().join("world.dme"),
            "/world/New()\n    world.log << \"DO_NOT_RUN\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("dmrun.toml"), "[broken config").unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_dmrun"))
            .current_dir(dir.path())
            .arg("atelier-preview")
            .env("DMRUN_CACHE_DIR", dir.path().join("cache"))
            .env("DMRUN_BIND", "invalid")
            .env("DMRUN_DEPLOY_HOLD", "test")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let mut session = Self { child, reader, dir };
        assert_eq!(session.read(), json!({"ok":true,"ready":true,"protocol":1}));
        session
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        assert!(line.ends_with('\n'), "lost process or unterminated reply");
        serde_json::from_str(&line).unwrap()
    }

    fn raw(&mut self, text: &[u8]) -> Value {
        let pipe = self.child.stdin.as_mut().unwrap();
        pipe.write_all(text).unwrap();
        pipe.write_all(b"\n").unwrap();
        pipe.flush().unwrap();
        self.read()
    }

    fn request(&mut self, req: Value) -> Value {
        self.raw(&serde_json::to_vec(&req).unwrap())
    }

    fn event(&mut self, req: Value, expected: &str) -> Value {
        let response = self.request(req);
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["event"], expected, "{response}");
        assert!(response["changes"].is_array());
        response
    }

    fn error(&mut self, req: Value, expected: &str) {
        assert_eq!(self.request(req), json!({"ok":false,"error":expected}));
    }

    fn finish(mut self) {
        drop(self.child.stdin.take());
        let mut extra = String::new();
        self.reader.read_to_string(&mut extra).unwrap();
        assert!(extra.is_empty());
        assert!(self.child.wait().unwrap().success());
        assert_eq!(std::fs::read_dir(self.dir.path()).unwrap().count(), 2);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn tile(ground: &str) -> Value {
    json!({"ground":ground,"props":[]})
}
fn prop(kind: &str) -> Value {
    json!({"ground":"floor","props":[{"kind":kind,"dir":4}]})
}
fn load(width: usize, cells: Vec<Value>) -> Value {
    json!({"op":"load","width":width,"height":cells.len()/width,"cells":cells})
}
fn use_at(x: usize, y: usize) -> Value {
    json!({"op":"use","x":x,"y":y})
}
fn patch(x: usize, y: usize, cell: Value) -> Value {
    json!({"op":"patch","edits":[{"x":x,"y":y,"cell":cell}]})
}
fn face(dir: u8) -> Value {
    json!({"op":"move","dir":dir})
}

#[test]
fn stationary_edits_move_through_real_doors_and_toggle_nearby_lights() {
    let mut s = Session::new();
    s.error(json!({"op":"look"}), "not_loaded");
    let map = load(
        7,
        vec![
            prop("spawn"),
            prop("door"),
            prop("lamp"),
            prop("console"),
            prop("lamp"),
            tile("plate"),
            tile("grate"),
        ],
    );
    let initial = s.event(map.clone(), "loaded");
    assert_eq!(initial["player"], json!({"x":1,"y":1,"dir":4}));
    s.event(face(4), "blocked");
    s.event(use_at(3, 1), "out_of_reach");
    let door = s.event(use_at(2, 1), "door_opened");
    assert_eq!(door["changes"][0]["cell"]["props"][0]["open"], true);
    assert_eq!(s.event(face(4), "moved")["player"]["x"], 2);
    s.event(use_at(2, 1), "occupied");
    let lamp = s.event(use_at(3, 1), "lamp_off");
    assert_eq!(lamp["changes"][0]["cell"]["props"][0]["lit"], false);
    s.event(face(4), "moved");
    s.event(use_at(2, 1), "door_closed");
    s.event(face(8), "blocked");
    let on = s.event(use_at(4, 1), "console_on");
    assert_eq!(on["changes"][1]["x"], 3);
    assert_eq!(on["changes"][1]["cell"]["props"][0]["lit"], true);
    let off = s.event(use_at(4, 1), "console_off");
    assert_eq!(off["changes"].as_array().unwrap().len(), 3);
    s.event(face(4), "blocked");
    s.event(patch(4, 1, tile("water")), "patched");
    s.event(face(4), "moved");
    let relocate = s.event(patch(4, 1, tile("wall")), "relocated");
    assert_eq!(relocate["player"], initial["player"]);
    s.event(map, "loaded");
    s.event(face(4), "blocked");
    s.finish();
}

#[test]
fn north_is_up_collision_and_spawn_precedence_survive_live_patches() {
    let mut s = Session::new();
    let initial = load(
        3,
        vec![
            tile("space"),
            tile("plate"),
            tile("wall"),
            prop("chair"),
            prop("spawn"),
            prop("plant"),
        ],
    );
    assert_eq!(
        s.event(initial.clone(), "loaded")["player"],
        json!({"x":2,"y":2,"dir":4})
    );
    s.event(face(1), "blocked");
    assert_eq!(s.event(face(2), "moved")["player"]["y"], 1);
    s.event(face(8), "blocked");
    s.event(face(4), "blocked");
    s.event(face(1), "moved");
    s.event(face(8), "moved");
    s.event(face(4), "moved");
    for obstacle in [
        prop("table"),
        prop("console"),
        prop("crate"),
        tile("window"),
        prop("door"),
    ] {
        s.event(patch(3, 2, obstacle), "patched");
        s.event(face(4), "blocked");
        s.event(json!({"op":"place","x":3,"y":2}), "blocked");
    }
    let mut door = prop("door");
    door["props"][0]["open"] = json!(true);
    s.event(patch(3, 2, door), "patched");
    s.event(face(4), "moved");
    let mut explicit = initial;
    explicit["player"] = json!({"x":2,"y":1,"dir":8});
    assert_eq!(
        s.event(explicit, "loaded")["player"],
        json!({"x":2,"y":1,"dir":8})
    );
    s.event(json!({"op":"place","x":3,"y":2}), "placed");
    s.finish();
}

#[test]
fn invalid_and_oversized_requests_preserve_the_original_world() {
    let mut s = Session::new();
    let floor = tile("floor");
    s.event(load(2, vec![floor.clone(), prop("unknown")]), "loaded");
    s.error(load(1, vec![tile("wall")]), "no_walkable_cell");
    s.error(load(129, vec![floor.clone(); 129]), "invalid_size");
    s.error(
        json!({"op":"load","width":1,"height":2,"cells":[]}),
        "invalid_size",
    );
    s.error(
        load(
            1,
            vec![json!({"ground":"floor","props":vec![json!({"kind":"chair","dir":2});17]})],
        ),
        "too_many_props",
    );
    s.error(json!({"op":"patch","edits":[{"x":1,"y":1,"cell":tile("wall")},{"x":2,"y":1,"cell":tile("wall")}]}),"no_walkable_cell");
    s.error(json!({"op":"patch","edits":[{"x":1,"y":1,"cell":tile("wall")},{"x":1,"y":1,"cell":floor}]}),"duplicate_cell");
    s.error(patch(0, 1, floor.clone()), "out_of_bounds");
    s.error(face(3), "invalid_direction");
    s.error(json!({"op":"look","source":"world.dme"}), "invalid_request");
    s.error(json!({"op":"run","path":"../other.dme"}), "invalid_request");
    s.error(load(1, vec![prop("/obj/highly_custom")]), "invalid_request");
    s.error(
        patch(
            2,
            1,
            json!({"ground":"floor","props":[{"kind":"door","dir":3}]}),
        ),
        "invalid_direction",
    );
    assert_eq!(s.raw(b"{")["error"], "invalid_request");
    assert_eq!(s.raw(&[0xff])["error"], "invalid_request");
    assert_eq!(
        s.raw(&vec![b'x'; 8 * 1024 * 1024 + 2])["error"],
        "line_too_long"
    );
    assert_eq!(s.event(face(4), "moved")["player"]["x"], 2);
    s.finish();
}

#[test]
fn independent_processes_no_project_arguments_or_cross_session_state() {
    let dir = tempfile::tempdir().unwrap();
    let bad = Command::new(env!("CARGO_BIN_EXE_dmrun"))
        .current_dir(dir.path())
        .args(["atelier-preview", "world.dme"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(bad.stdout.is_empty());
    let mut one = Session::new();
    let mut two = Session::new();
    one.event(load(2, vec![tile("floor"), prop("door")]), "loaded");
    one.event(use_at(2, 1), "door_opened");
    two.error(json!({"op":"look"}), "not_loaded");
    two.event(load(2, vec![tile("floor"), prop("door")]), "loaded");
    two.event(face(4), "blocked");
    one.event(face(4), "moved");
    one.finish();
    two.finish();
}
