use std::fs;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> (String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_dmrun")).current_dir(dir)
        .env_remove("DMRUN_CACHE_DIR").env_remove("DMRUN_CACHE")
        .args(["run", "world.dme", "--headless", "--fast", "--ticks", "3"])
        .args(args).envs(env.iter().copied()).output().unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    (String::from_utf8(output.stdout).unwrap(), stderr)
}

fn setup() -> tempfile::TempDir {
    let game = tempfile::tempdir().unwrap();
    fs::create_dir(game.path().join("code")).unwrap();
    fs::write(game.path().join("world.dme"), "#include \"code/body.dm\"\n#include \"map.dmm\"\n#include \"skin.dmf\"\n").unwrap();
    fs::write(game.path().join("code/body.dm"), r#"
#ifndef BONUS
#define BONUS 7
#endif
/world/New()
    var/list/L = list(2, 3)
    for(var/i in L)
        world.log << "value=[i + BONUS]"
    del(world)
"#).unwrap();
    fs::write(game.path().join("map.dmm"), "\"a\" = (/turf,/area)\n(1,1,1) = {\"\na\n\"}\n").unwrap();
    fs::write(game.path().join("skin.dmf"), "window \"main\"\n").unwrap();
    game
}

#[test]
fn restart_tracks_includes_defines_and_recovers_damaged_images() {
    let dir = setup();
    let game = dir.path();
    let (cold, log) = run(game, &[], &[]);
    assert!(log.contains("[cache] stored"), "{log}");
    assert!(cold.contains("[world.log] value=9\n[world.log] value=10"));
    let (warm, log) = run(game, &[], &[]);
    assert!(log.contains("[cache] hit"), "{log}");
    assert_eq!(cold, warm);
    let image = fs::read_dir(game.join("data/dmrun-cache")).unwrap().next().unwrap().unwrap().path();
    for truncate in [true, false] {
        let mut bytes = fs::read(&image).unwrap();
        if truncate { bytes.truncate(11); } else { *bytes.last_mut().unwrap() ^= 128; }
        fs::write(&image, bytes).unwrap();
        let (out, log) = run(game, &[], &[]);
        assert!(log.contains("[cache] stored"), "{log}");
        assert_eq!(out, cold);
        assert!(run(game, &[], &[]).1.contains("[cache] hit"));
    }
    for file in ["map.dmm", "skin.dmf", "world.dme"] {
        let path = game.join(file);
        fs::write(&path, [fs::read(&path).unwrap(), vec![b'\n']].concat()).unwrap();
        assert!(run(game, &[], &[]).1.contains("[cache] stored"), "{file}");
    }
    let path = game.join("code/body.dm");
    let source = fs::read_to_string(&path).unwrap();
    fs::write(&path, source.replace("BONUS 7", "BONUS 8")).unwrap();
    let (edited, log) = run(game, &[], &[]);
    assert!(log.contains("[cache] stored"));
    assert!(edited.contains("value=11"));
    let (defined, log) = run(game, &["-DBONUS=12", "-DOTHER"], &[]);
    assert!(log.contains("[cache] stored"));
    assert!(defined.contains("value=14"));
    assert!(run(game, &["-DOTHER", "-DBONUS=12"], &[]).1.contains("[cache] hit"));
    assert!(run(game, &["--lenient"], &[]).1.contains("[cache] stored"));
    assert!(run(game, &["--allow-parse-errors"], &[]).1.contains("[cache] stored"));
}

#[test]
fn bypass_and_unwritable_directory_preserve_execution() {
    let dir = setup();
    let game = dir.path();
    let (uncached, log) = run(game, &["--no-cache"], &[]);
    assert!(!log.contains("[cache]"));
    assert!(!game.join("data").exists());
    assert_eq!(run(game, &[], &[("DMRUN_CACHE", "0")]).0, uncached);
    assert!(!game.join("data").exists());
    // ENOTDIR is a deterministic unwritable destination even under root.
    fs::write(game.join("data"), "").unwrap();
    let (out, log) = run(game, &[], &[]);
    assert_eq!(out, uncached);
    assert!(log.contains("[cache] skipped"), "{log}");
    let external = tempfile::tempdir().unwrap();
    let env = [("DMRUN_CACHE_DIR", external.path().to_str().unwrap())];
    assert!(run(game, &[], &env).1.contains("[cache] stored"));
    assert!(run(game, &[], &env).1.contains("[cache] hit"));
    assert!(!run(game, &["--no-cache"], &env).1.contains("[cache]"));
    assert!(!run(game, &[], &[env[0], ("DMRUN_CACHE", "0")]).1.contains("[cache]"));
}

#[test]
fn negative_filesystem_probes_invalidate() {
    let dir = setup();
    let game = dir.path();
    let body = game.join("code/body.dm");
    fs::write(&body, "#if fexists(\"flag.txt\")\n#define N 1\n#else\n#define N 0\n#endif\n/world/New()\n    world.log << N\n    del(world)\n").unwrap();
    assert!(run(game, &[], &[]).0.contains("[world.log] 0"));
    fs::write(game.join("code/flag.txt"), "").unwrap();
    let (out, log) = run(game, &[], &[]);
    assert!(log.contains("[cache] stored"));
    assert!(out.contains("[world.log] 1"), "{out}");
}

#[cfg(unix)]
#[test]
fn read_only_game_runs_without_a_cache() {
    use std::os::unix::fs::PermissionsExt;
    let dir = setup();
    let game = dir.path();
    let original = game.metadata().unwrap().permissions();
    fs::set_permissions(game, fs::Permissions::from_mode(0o555)).unwrap();
    let (out, log) = run(game, &[], &[]);
    fs::set_permissions(game, original).unwrap();
    assert!(out.contains("[world.log] value=10"));
    // Privileged test runners may still write to the directory.
    if !game.join("data").exists() { assert!(log.contains("[cache] skipped")); }
}

#[test]
fn concurrent_first_boot_publishes_one_complete_image() {
    let dir = setup();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(|| run(dir.path(), &[], &[]))).collect();
        for worker in workers {
            assert!(worker.join().unwrap().0.contains("[world.log] value=10"));
        }
    });
    assert_eq!(dir.path().join("data/dmrun-cache").read_dir().unwrap().count(), 1);
    assert!(run(dir.path(), &[], &[]).1.contains("[cache] hit"));
}
