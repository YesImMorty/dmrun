//! An explicitly requested world restore must not run a fresh world on failure.
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const VALID: &str = "/world/New()\n    text2file(\"init\", \"booted\")\n";
const CHANGED: &str = "var/global/changed = 1\n/world/New()\n    text2file(\"cold\", \"booted\")\n";

fn run(root: &Path, args: &[&str]) -> Output {
    run_ticks(root, "0", args)
}

fn run_ticks(root: &Path, ticks: &str, args: &[&str]) -> Output {
    run_with_env(root, ticks, args, &[])
}

fn run_with_env(root: &Path, ticks: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dmrun"));
    cmd.current_dir(root);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("DMRUN_") {
            cmd.env_remove(key);
        }
    }
    cmd.envs(env.iter().copied())
        .args([
            "run",
            "world.dme",
            "--headless",
            "--no-cache",
            "--ticks",
            ticks,
        ])
        .args(args)
        .output()
        .unwrap()
}

fn fixture() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("world.dme"), VALID).unwrap();
    let created = run(root, &["--save-snapshot", "world.dmsnap"]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    assert!(fs::read(root.join("world.dmsnap"))
        .unwrap()
        .starts_with(b"DMRSNAP1"));
    fs::remove_file(root.join("booted")).unwrap();
    temp
}

fn assert_refused(root: &Path, args: &[&str], expected: &str) {
    let result = run(root, args);
    let log = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success(),
        "unexpected success for {args:?}: {log}"
    );
    assert!(log.contains(expected), "{args:?}: {log}");
    assert!(!root.join("booted").exists(), "fresh boot from {args:?}");
}

#[test]
fn stale_world_cannot_overwrite_itself_or_publish_a_new_output() {
    let temp = fixture();
    let root = temp.path();
    let original = fs::read(root.join("world.dmsnap")).unwrap();
    fs::write(root.join("world.dme"), CHANGED).unwrap();
    for destination in ["world.dmsnap", "./world.dmsnap", "other.dmsnap"] {
        let result = run(
            root,
            &[
                "--load-snapshot",
                "world.dmsnap",
                "--save-snapshot",
                destination,
            ],
        );
        assert!(
            fs::read(root.join("world.dmsnap")).unwrap() == original,
            "overwrote the only copy"
        );
        assert!(!root.join("other.dmsnap").exists());
        assert!(!root.join("booted").exists());
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("stale snapshot"));
    }
}

#[test]
fn invalid_or_missing_world_fails_before_world_new() {
    let temp = fixture();
    let root = temp.path();
    let mut damaged = fs::read(root.join("world.dmsnap")).unwrap();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(root.join("bad.dmsnap"), &damaged).unwrap();
    for file in ["missing.dmsnap", "bad.dmsnap"] {
        assert_refused(root, &["--load-snapshot", file], "snapshot restore failed");
        assert_refused(
            root,
            &[&format!("--load-snapshot={file}")],
            "snapshot restore failed",
        );
    }
    assert_eq!(fs::read(root.join("bad.dmsnap")).unwrap(), damaged);
}

#[test]
fn explicit_fallback_can_start_a_fresh_standalone_world_but_cannot_write_a_snapshot() {
    let temp = fixture();
    let root = temp.path();
    fs::write(root.join("world.dme"), CHANGED).unwrap();
    let original = fs::read(root.join("world.dmsnap")).unwrap();
    assert_refused(
        root,
        &["--allow-snapshot-fallback"],
        "requires --load-snapshot",
    );
    assert_refused(
        root,
        &[
            "--allow-snapshot-fallback",
            "--load-snapshot",
            "world.dmsnap",
            "--save-snapshot",
            "world.dmsnap",
        ],
        "cannot be used with --save-snapshot",
    );
    let result = run(
        root,
        &[
            "--load-snapshot",
            "world.dmsnap",
            "--allow-snapshot-fallback",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("falling back"));
    assert_eq!(
        fs::read_to_string(root.join("booted")).unwrap().trim(),
        "cold"
    );
    assert!(fs::read(root.join("world.dmsnap")).unwrap() == original);
}

#[test]
fn a_good_snapshot_skips_world_new_and_can_be_saved_to_a_fresh_path() {
    let temp = fixture();
    let root = temp.path();
    let original = fs::read(root.join("world.dmsnap")).unwrap();
    for flags in [
        vec![
            "--load-snapshot=world.dmsnap",
            "--save-snapshot=second.dmsnap",
        ],
        vec!["--load-snapshot", "second.dmsnap"],
        vec![
            "--load-snapshot",
            "world.dmsnap",
            "--save-snapshot",
            "world.dmsnap",
        ],
    ] {
        let result = run(root, &flags);
        let log = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success() && log.contains("[snapshot] restored"),
            "{log}"
        );
        assert!(!root.join("booted").exists());
        assert!(root.join("second.dmsnap").is_file());
        assert!(fs::read(root.join("world.dmsnap")).unwrap() == original);
    }
}

#[test]
fn contradictory_or_missing_paths_cannot_be_silently_ignored() {
    let temp = fixture();
    let root = temp.path();
    for flag in ["--load-snapshot", "--save-snapshot"] {
        assert_refused(root, &[flag, "--no-cache"], "requires");
        assert_refused(root, &[flag, ""], "requires");
        assert_refused(
            root,
            &[flag, "world.dmsnap", "--replay", "missing.dmreplay"],
            "cannot be used with --replay",
        );
        assert_refused(
            root,
            &[flag, "world.dmsnap", flag, "other.dmsnap"],
            "specified more than once",
        );
    }
    assert!(!root.join("other.dmsnap").exists());
}

fn record() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("world.dme"), VALID).unwrap();
    let saved = run_ticks(root, "2", &["--fast", "--record-replay", "world.dmreplay"]);
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    fs::remove_file(root.join("booted")).unwrap();
    temp
}

#[test]
fn only_compared_checkpoints_are_reported_as_verified() {
    let temp = record();
    let root = temp.path();
    let compare = run_ticks(root, "2", &["--replay=world.dmreplay", "--replay-verify"]);
    let checked = String::from_utf8_lossy(&compare.stderr);
    assert!(
        compare.status.success() && checked.contains("2 checkpoints verified"),
        "{checked}"
    );
    let unchecked = run_ticks(root, "2", &["--replay", "world.dmreplay"]);
    let log = String::from_utf8_lossy(&unchecked.stderr);
    assert!(
        unchecked.status.success() && log.contains("verification disabled"),
        "{log}"
    );
    assert!(!log.contains("checkpoints verified"), "{log}");
}

#[test]
fn strict_replay_rejects_a_different_world_before_running_the_game() {
    let temp = record();
    let root = temp.path();
    fs::write(root.join("world.dme"), CHANGED).unwrap();
    assert_refused(root, &["--replay-verify"], "requires --replay");
    assert_refused(
        root,
        &["--replay", "world.dmreplay", "--replay-verify"],
        "world fingerprint differs",
    );
    let unchecked = run_ticks(root, "2", &["--replay", "world.dmreplay"]);
    let log = String::from_utf8_lossy(&unchecked.stderr);
    assert!(
        unchecked.status.success() && log.contains("warning: world fingerprint differs"),
        "{log}"
    );
    assert!(log.contains("verification disabled"));
}

#[test]
fn strict_replay_rejects_an_incomplete_recording_and_time_mismatch() {
    use dmrun::replay::{ReplayEvent, ReplayFile};
    let temp = record();
    let root = temp.path();
    let path = root.join("world.dmreplay");
    let original = ReplayFile::load(&path).unwrap();
    let mut recording = original.clone();
    let flags = &["--replay", "world.dmreplay", "--replay-verify"];
    recording.events.pop();
    recording.save(&path).unwrap();
    let log = run_ticks(root, "2", flags);
    assert!(!log.status.success());
    assert!(String::from_utf8_lossy(&log.stderr).contains("final checkpoint"));
    assert!(!root.join("booted").exists());

    let mut recording = original;
    if let ReplayEvent::Checkpoint { world_time, .. } =
        &mut recording.events.last_mut().unwrap().event
    {
        *world_time += 10.0;
    } else {
        panic!("missing checkpoint");
    }
    recording.save(&path).unwrap();
    let log = run_ticks(root, "2", flags);
    assert!(
        !log.status.success(),
        "unexpected success after modifying the checkpoint time"
    );
    assert!(String::from_utf8_lossy(&log.stderr).contains("divergence"));
}

#[test]
fn strict_replay_checks_the_requested_range_and_checkpoint_order() {
    use dmrun::replay::ReplayFile;
    let temp = record();
    let root = temp.path();
    let flags = &["--replay", "world.dmreplay", "--replay-verify"];
    let shorter = run_ticks(root, "1", flags);
    let log = String::from_utf8_lossy(&shorter.stderr);
    assert!(
        shorter.status.success() && log.contains("1 checkpoints verified"),
        "{log}"
    );
    fs::remove_file(root.join("booted")).unwrap();
    for (ticks, message) in [("3", "last recorded tick"), ("bad", "--ticks requires")] {
        let result = run_ticks(root, ticks, flags);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(message));
        assert!(!root.join("booted").exists());
    }
    let path = root.join("world.dmreplay");
    let mut rec = ReplayFile::load(&path).unwrap();
    rec.events.reverse();
    rec.save(&path).unwrap();
    assert_refused(root, flags, "out of order");
    rec.events.reverse();
    rec.events[0].tick = 1;
    rec.save(&path).unwrap();
    assert_refused(root, flags, "inconsistent replay checkpoint tick");
}

#[test]
fn restore_paths_do_not_turn_into_a_recording_on_error() {
    let temp = fixture();
    let root = temp.path();
    let saved = fs::read(root.join("world.dmsnap")).unwrap();
    for flag in ["--save-snapshot", "--load-snapshot"] {
        assert_refused(
            root,
            &[flag, "world.dmsnap", "--record-replay", "./world.dmsnap"],
            "must be distinct",
        );
    }
    assert_refused(
        root,
        &[
            "--allow-snapshot-fallback",
            "--load-snapshot",
            "missing.dmsnap",
            "--record-replay",
            "world.dmsnap",
        ],
        "cannot be used",
    );
    assert!(fs::read(root.join("world.dmsnap")).unwrap() == saved);
}

fn success(out: Output) -> Output {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[test]
fn snapshot_and_recording_aliases_are_rejected_before_boot() {
    let temp = fixture();
    let root = temp.path();
    let original = fs::read(root.join("world.dmsnap")).unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    let aliases = [
        "sub/../world.dmsnap",
        #[cfg(unix)]
        "alias/world.dmsnap",
        #[cfg(unix)]
        "linked.dmsnap",
        #[cfg(windows)]
        "WORLD.DMSNAP",
        #[cfg(windows)]
        "world.dmsnap.",
    ];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(".", root.join("alias")).unwrap();
        std::os::unix::fs::symlink("world.dmsnap", root.join("linked.dmsnap")).unwrap();
    }
    for alias in aliases {
        for flag in ["--save-snapshot", "--load-snapshot"] {
            assert_refused(
                root,
                &[flag, "world.dmsnap", "--record-replay", alias],
                "must be distinct",
            );
            assert_eq!(fs::read(root.join("world.dmsnap")).unwrap(), original);
        }
    }
    assert_refused(
        root,
        &[
            "--save-snapshot",
            "new/sub/future",
            "--record-replay",
            "sub/../new/sub/future",
        ],
        "must be distinct",
    );
    assert!(!root.join("new").exists());
    // An immediate same-file save should also recognize aliases.
    let repeat = success(run(
        root,
        &[
            "--load-snapshot",
            "world.dmsnap",
            "--save-snapshot",
            "sub/../world.dmsnap",
        ],
    ));
    assert!(!String::from_utf8_lossy(&repeat.stderr).contains("[snapshot] saved"));
    assert_eq!(fs::read(root.join("world.dmsnap")).unwrap(), original);
}

#[test]
fn a_replay_must_start_from_a_fresh_world() {
    let temp = fixture();
    let root = temp.path();
    assert_refused(
        root,
        &[
            "--load-snapshot",
            "world.dmsnap",
            "--record-replay",
            "new.dmreplay",
        ],
        "cannot start from --load-snapshot",
    );
    assert!(!root.join("new.dmreplay").exists());
}

#[test]
fn a_fresh_recording_and_snapshot_both_work_when_the_world_writes_logs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(
        root.join("world.dme"),
        "/world/New()\n    world.log << \"start\"\n",
    )
    .unwrap();
    for ticks in ["0", "2"] {
        let args = [
            "--fast",
            "--save-snapshot",
            "out/two.dmsnap",
            "--record-replay",
            "out/two.dmreplay",
        ];
        success(run_ticks(root, ticks, &args));
        let out = success(run(root, &["--load-snapshot", "out/two.dmsnap"]));
        assert!(String::from_utf8_lossy(&out.stderr).contains("[snapshot] restored"));
        let checked = success(run_ticks(
            root,
            ticks,
            &["--replay", "out/two.dmreplay", "--replay-verify"],
        ));
        assert!(String::from_utf8_lossy(&checked.stderr).contains("checkpoints verified"));
    }
}

const RANDOM_WORLD: &str = r#"/world
    tick_lag = 1
/world/New()
    world.log << "new [world.time] [rand(1,1000000)]"
    spawn(1)
        world.log << "early [world.time] [rand(1,1000000)]"
    spawn(2)
        world.log << "late [world.time] [rand(1,1000000)]"
        sleep(1)
        world.log << "woke [world.time] [rand(1,1000000)]"
"#;

fn draws(out: Output) -> Vec<String> {
    let out = success(out);
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|s| s.strip_prefix("[world.log] ").map(str::to_owned))
        .collect()
}

#[test]
fn pending_draws_continue_from_the_saved_rng_cursor() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("world.dme"), RANDOM_WORLD).unwrap();
    for mode in ["off", "on"] {
        let seed = [("DMRUN_VM", mode), ("DMRUN_RANDOM_SEED", "17")];
        let other = [("DMRUN_VM", mode), ("DMRUN_RANDOM_SEED", "999")];
        let continuous = draws(run_with_env(root, "4", &["--fast"], &seed));
        assert_eq!(continuous.len(), 4, "{continuous:?}");
        let save = ["--fast", "--save-snapshot", "two.dmsnap"];
        let load = ["--fast", "--load-snapshot", "two.dmsnap"];
        let mut combined = draws(run_with_env(root, "2", &save, &seed));
        assert_eq!(combined.len(), 2);
        combined.extend(draws(run_with_env(root, "2", &load, &other)));
        assert_eq!(combined, continuous, "VM {mode}");
        // A previously unseeded world must also win over a fresh process seed.
        success(run_with_env(root, "2", &save, &[("DMRUN_VM", mode)]));
        let first = draws(run_with_env(root, "2", &load, &seed));
        let second = draws(run_with_env(root, "2", &load, &other));
        assert_eq!(first.len(), 2);
        assert_eq!(first, second);
    }
}

fn seal_snapshot(mut body: Vec<u8>) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    body.extend_from_slice(&Sha256::digest(&body));
    body
}

#[test]
fn legacy_snapshots_restore_and_malformed_rng_trailers_are_rejected() {
    let temp = fixture();
    let root = temp.path();
    let raw = fs::read(root.join("world.dmsnap")).unwrap();
    let mut body = raw[..raw.len() - 32].to_vec();
    let n = body.len();
    assert_eq!(body[13], 1);
    assert_eq!(&body[n - 12..n - 8], b"RNG1");
    let path = root.join("edited.dmsnap");
    for (index, expected) in [
        (13, "unexpected bytes after compressed"),
        (14, "unsupported snapshot extension"),
        (20, "inconsistent snapshot header"),
        (n - 12, "missing snapshot RNG"),
        (n - 8, "zero snapshot RNG"),
    ] {
        let mut invalid = body.clone();
        if index == n - 8 {
            invalid[index..].fill(0);
        } else {
            invalid[index] ^= 1;
        }
        fs::write(&path, seal_snapshot(invalid)).unwrap();
        assert_refused(root, &["--load-snapshot", "edited.dmsnap"], expected);
    }

    // Original v1 layout with no extension and length covering just the zlib stream.
    let len_offset = 20 + u32::from_le_bytes(body[16..20].try_into().unwrap()) as usize;
    body[13] = 0;
    body.truncate(n - 12);
    let size = (body.len() - len_offset - 8) as u64;
    body[len_offset..len_offset + 8].copy_from_slice(&size.to_le_bytes());
    let legacy = seal_snapshot(body);
    fs::write(&path, &legacy).unwrap();
    let out = success(run_with_env(
        root,
        "0",
        &["--load-snapshot", "edited.dmsnap"],
        &[("DMRUN_RANDOM_SEED", "17")],
    ));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no RNG cursor"));
    assert_eq!(fs::read(&path).unwrap(), legacy);
    assert!(!root.join("booted").exists());
}

#[test]
fn a_failed_restore_does_not_change_the_seed_of_an_explicit_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("world.dme"), RANDOM_WORLD).unwrap();
    let seed = [("DMRUN_RANDOM_SEED", "17")];
    let expected = draws(run_with_env(root, "4", &["--fast"], &seed));
    success(run_with_env(
        root,
        "2",
        &["--fast", "--save-snapshot", "other.dmsnap"],
        &[("DMRUN_RANDOM_SEED", "999")],
    ));
    let path = root.join("other.dmsnap");
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(bytes.len() - 32);
    // In the v1 header the heap hash occupies the last 32 bytes. Simulate
    // a valid archive containing a heap that fails the post-restore check.
    let header_end = 20 + u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
    bytes[header_end - 1] ^= 1;
    let invalid = seal_snapshot(bytes);
    fs::write(&path, &invalid).unwrap();
    let fallback = run_with_env(
        root,
        "4",
        &[
            "--fast",
            "--load-snapshot",
            "other.dmsnap",
            "--allow-snapshot-fallback",
        ],
        &seed,
    );
    assert!(String::from_utf8_lossy(&fallback.stderr).contains("restored heap state hash mismatch"));
    assert_eq!(draws(fallback), expected);
    assert_eq!(fs::read(path).unwrap(), invalid);
}
