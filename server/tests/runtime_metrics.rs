// Run a fresh process per world so other parallel tests cannot change the counter.
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn read_metrics(world: &Path, dme: &Path) -> String {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_dmrun"))
            .current_dir(world)
            .arg("run")
            .arg(dme)
            .args(["--http", &port.to_string()])
            .env("DMRUN_METRICS_TOKEN", "metrics-test")
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let url = format!("http://127.0.0.1:{port}/metrics");
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(response) = ureq::get(&url)
            .set("Authorization", "Bearer metrics-test")
            .timeout(Duration::from_secs(1))
            .call()
        {
            return response.into_string().unwrap();
        }
        assert!(server.0.try_wait().unwrap().is_none() && Instant::now() < end);
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn runtime_counter_excludes_caught_errors_and_includes_world_error_dispatch() {
    for handler in ["", "/world/Error(exception/e)\n    return\n"] {
        let world = tempfile::tempdir().unwrap();
        let dme = world.path().join("errors.dme");
        let source = r#"
/proc/fail()
    var/datum/item = null
    return item.type
/world/New()
    try
        fail()
    catch
        world.log << "caught"
    fail()
    fail()
"#;
        std::fs::write(&dme, format!("{source}{handler}")).unwrap();
        let body = read_metrics(world.path(), &dme);
        assert_eq!(
            body.lines()
                .find(|line| line.starts_with("dmrun_runtime_errors_total ")),
            Some("dmrun_runtime_errors_total 2"),
            "handler={handler:?}",
        );
    }
}

#[test]
fn binary_save_warnings_are_counted_once_per_loaded_tree_without_paths() {
    let world = tempfile::tempdir().unwrap();
    let stock = include_bytes!("../../tests/savefile/stock-516.1689.sav");
    for name in ["legacy.sav", "another.sav", "untouched.sav"] {
        std::fs::write(world.path().join(name), stock).unwrap();
    }
    let dme = world.path().join("saves.dme");
    std::fs::write(
        &dme,
        r#"
/world/New()
    var/savefile/F = new("legacy.sav")
    var/savefile/G = new("legacy.sav")
    var/savefile/H = new("another.sav")
    var/savefile/I = new("untouched.sav")
    var/savefile/J = new("fresh.sav")
    var/value
    I["probe"] >> value
    F["alpha"] << 1
    F["beta"] << 2
    G["gamma"] << 3
    H["delta"] << 4
    J["epsilon"] << 5
    F.Flush()
"#,
    )
    .unwrap();
    let body = read_metrics(world.path(), &dme);
    assert_eq!(
        body.lines()
            .find(|line| line.starts_with("dmrun_binary_savefile_warnings_total ")),
        Some("dmrun_binary_savefile_warnings_total 2")
    );
    assert!(!body.contains(".sav"));
    for name in ["legacy.sav", "another.sav", "untouched.sav"] {
        assert_eq!(std::fs::read(world.path().join(name)).unwrap(), stock);
    }
}
