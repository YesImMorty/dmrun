use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn help_prints_usage_and_starts_nothing() {
    for command in ["init", "atelier-index", "prewarm", "run", "batch-diff", "bridge", "sync", "studio", "hub", "coverage"] {
        for flag in ["--help", "-h"] {
            assert_eq!(first_usage_word(&[command, flag]), command);
        }
    }
    assert_eq!(first_usage_word(&["--help"]), "init");
    assert_eq!(first_usage_word(&["run", "world.dme", "--help"]), "run");
}

#[test]
fn run_help_lists_ops_guards_and_dreamdaemon_cli_flags() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dmrun"))
        .args(["run", "--help"])
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    for flag in [
        "--ultrasafe",
        "--safe",
        "--trusted",
        "--no-export-net",
        "--worldlog-rate",
        "--log",
        "--memlimit",
        "--once",
        "--invisible",
        "--params",
    ] {
        assert!(stdout.contains(flag), "run --help missing {flag}:\n{stdout}");
    }
}

fn first_usage_word(args: &[&str]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_dmrun"))
        .args(args)
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("dmrun {args:?} did not exit");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "dmrun {args:?}: {}", output.status);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "dmrun {args:?} left files behind");
    let stdout = String::from_utf8(output.stdout).unwrap();
    stdout.strip_prefix("usage: dmrun ").unwrap().split_whitespace().next().unwrap().to_owned()
}
