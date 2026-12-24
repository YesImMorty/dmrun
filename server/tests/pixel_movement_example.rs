//! Integration gate for `examples/pixel-movement/` — ensures the MIT-licensed
//! community pixel-movement starter and reusable core library stay runnable
//! and pass all behavioral assertions on every CI run.
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("server crate lives directly under repo root")
        .to_path_buf()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral port")
        .local_addr()
        .unwrap()
        .port()
}

fn run_example_until_marker(extra_env: &[(&str, &str)], marker: &str) -> String {
    let root = repo_root();
    let dme = root.join("examples/pixel-movement/pixel_movement.dme");
    assert!(dme.is_file(), "missing {}", dme.display());

    let port = free_port();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dmrun"));
    cmd.current_dir(&root);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("DMRUN_") {
            cmd.env_remove(key);
        }
    }
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.args([
        "run",
        dme.to_str().unwrap(),
        "--http",
        &port.to_string(),
        "--no-cache",
        "-D",
        "DMRUN_PIXEL_SELFTEST",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = cmd.spawn().expect("spawn dmrun for pixel-movement example");
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    for reader in [
        Box::new(stdout) as Box<dyn std::io::Read + Send>,
        Box::new(stderr) as Box<dyn std::io::Read + Send>,
    ] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(reader).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
    }
    drop(tx);

    let mut log = String::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut found = false;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining.min(Duration::from_millis(200))) {
            Ok(line) => {
                log.push_str(&line);
                log.push('\n');
                if line.contains(marker) || line.contains("PIXEL_EXAMPLE_SELFTEST_FAIL") {
                    found = line.contains(marker);
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(Some(_)) = child.try_wait() {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    assert!(
        found,
        "did not observe '{marker}' in pixel-movement example output:\n{log}"
    );
    log
}

#[test]
fn pixel_movement_example_passes_selftest() {
    let log = run_example_until_marker(&[], "PIXEL_EXAMPLE_SELFTEST_PASS");
    assert!(
        !log.contains("PIXEL_EXAMPLE_SELFTEST_FAIL"),
        "unexpected selftest failure:\n{log}"
    );
}

#[test]
fn pixel_movement_example_respects_host_disable_env() {
    let log = run_example_until_marker(&[("DMRUN_PIXEL_MOVEMENT", "0")], "enabled=0)");
    assert!(
        log.contains("enabled=0)"),
        "expected DMRUN_PIXEL_MOVEMENT=0 to disable pixel movement:\n{log}"
    );
}
