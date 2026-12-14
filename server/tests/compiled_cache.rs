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
fn prewarm_populates_run_cache_without_starting_world_or_hiding_write_failure() {
    let dir = setup();
    let game = dir.path();
    fs::write(game.join("code/body.dm"), r#"
/world/New()
    text2file("boot=[BONUS]", "started")
    spawn(0)
        text2file("spawn", "started")
"#).unwrap();
    let prewarm = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dmrun")).current_dir(game)
            .env_remove("DMRUN_CACHE_DIR").env_remove("DMRUN_CACHE")
            .args(["prewarm", "world.dme", "-D", "BONUS=9"])
            .args(extra).output().unwrap()
    };
    assert!(!prewarm(&["--no-cache"]).status.success());
    fs::create_dir(game.join("data")).unwrap();
    fs::write(game.join("data/dmrun-cache"), "not a directory").unwrap();
    assert!(!prewarm(&[]).status.success());
    fs::remove_file(game.join("data/dmrun-cache")).unwrap();
    for expected in ["[cache] stored", "[cache] hit"] {
        let output = prewarm(&[]);
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && log.contains(expected), "{log}");
        assert!(!game.join("started").exists());
    }
    let (_, log) = run(game, &["-D", "BONUS=9"], &[]);
    assert!(log.contains("[cache] hit"), "{log}");
    assert!(fs::read_to_string(game.join("started")).unwrap().contains("boot=9"));
    fs::write(game.join("code/body.dm"), "#error fixture rejects prewarm\n").unwrap();
    assert!(!prewarm(&[]).status.success());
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

fn set_mtime(path: &Path, modified: std::time::SystemTime) {
    fs::File::options().write(true).open(path).unwrap().set_modified(modified).unwrap();
    assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
}

#[test]
fn source_hashes_cover_dme_and_dm_despite_same_size_restored_mtime_and_replacement() {
    let dir = setup();
    let game = dir.path();
    let body = game.join("code/body.dm");
    let dme = game.join("world.dme");
    let source = fs::read_to_string(&body).unwrap();
    let original = body.metadata().unwrap().modified().unwrap();
    assert!(run(game, &[], &[]).1.contains("[cache] stored"));
    for (replacement, bonus, expected) in [(false, 8, "value=11"), (true, 9, "value=12")] {
        let tmp = game.join("new.dm");
        let path = if replacement { &tmp } else { &body };
        fs::write(path, source.replace("BONUS 7", &format!("BONUS {bonus}"))).unwrap();
        set_mtime(path, original);
        if replacement { fs::rename(path, &body).unwrap(); }
        let (out, log) = run(game, &[], &[]);
        assert!(log.contains("source content changed") && log.contains("[cache] stored"), "{log}");
        assert!(out.contains(expected), "{out}");
        assert!(run(game, &[], &[]).1.contains("[cache] hit"));
    }
    let stamp = dme.metadata().unwrap().modified().unwrap();
    fs::write(game.join("code/copy.dm"), source).unwrap();
    fs::write(&dme, fs::read_to_string(&dme).unwrap().replace("body.dm", "copy.dm")).unwrap();
    set_mtime(&dme, stamp);
    let (out, log) = run(game, &[], &[]);
    assert!(log.contains("source content changed") && log.contains("[cache] stored"), "{log}");
    assert!(out.contains("value=9"), "{out}");
}

#[test]
fn identical_direct_includes_can_reuse_images_after_checkout() {
    let dir = setup();
    let game = dir.path();
    fs::write(game.join("world.dme"), "#include \"code/body.dm\"\n#include \"map.dmm\"\n#include \"skin.dmf\"\n#include \"client.dms\"\n").unwrap();
    fs::write(game.join("client.dms"), "script A\n").unwrap();
    let (cold, _) = run(game, &[], &[]);
    for name in ["world.dme", "code/body.dm", "map.dmm", "skin.dmf", "client.dms"] {
        let path = game.join(name);
        let stamp = path.metadata().unwrap().modified().unwrap();
        let copy = game.join("copy.tmp");
        fs::copy(&path, &copy).unwrap();
        fs::rename(&copy, &path).unwrap();
        set_mtime(&path, stamp - std::time::Duration::from_secs(120));
        let (out, log) = run(game, &[], &[]);
        assert!(log.contains("[cache] hit"), "{name}: {log}");
        assert_eq!(out, cold);
    }
    for (name, from, to) in [("map.dmm", "a", "b"), ("skin.dmf", "main", "side"), ("client.dms", "A", "B")] {
        let path = game.join(name);
        let stamp = path.metadata().unwrap().modified().unwrap();
        // Change a map dictionary key and its row without changing /area.
        let text = fs::read_to_string(&path).unwrap();
        let next = if name == "map.dmm" {
            text.replace("\"a\"", "\"b\"").replace("\na\n", "\nb\n")
        } else { text.replace(from, to) };
        assert_ne!(text, next);
        assert_eq!(text.len(), next.len());
        fs::write(&path, next).unwrap();
        set_mtime(&path, stamp);
        let (_, log) = run(game, &[], &[]);
        assert!(log.contains("source content changed") && log.contains("[cache] stored"), "{name}: {log}");
        assert!(run(game, &[], &[]).1.contains("[cache] hit"));
    }
}

#[cfg(unix)]
#[test]
fn retargeting_file_and_directory_symlinks_is_not_a_metadata_only_change() {
    use std::os::unix::fs::symlink;
    let dir = setup();
    let game = dir.path();
    let code = game.join("code");
    let body = code.join("body.dm");
    fs::rename(&code, game.join("a")).unwrap();
    fs::create_dir(game.join("b")).unwrap();
    fs::copy(game.join("a/body.dm"), game.join("b/body.dm")).unwrap();
    symlink("a", &code).unwrap();
    assert!(run(game, &[], &[]).1.contains("[cache] stored"));
    fs::remove_file(&code).unwrap();
    symlink("b", &code).unwrap();
    let (_, log) = run(game, &[], &[]);
    assert!(log.contains("parent directory") && log.contains("[cache] stored"), "{log}");
    fs::rename(&body, code.join("first.dm")).unwrap();
    symlink("first.dm", &body).unwrap();
    assert!(run(game, &[], &[]).1.contains("[cache] stored"));
    fs::remove_file(&body).unwrap();
    symlink("../a/body.dm", &body).unwrap();
    let (_, log) = run(game, &[], &[]);
    assert!(log.contains("symlink target changed") && log.contains("[cache] stored"), "{log}");
}

#[test]
fn warm_parallel_read_requires_valid_sources_and_a_complete_image() {
    let dir = setup();
    let game = dir.path();
    let dme = game.join("world.dme");
    let mut includes = String::new();
    for n in 0..128 {
        let name = format!("code/include_{n}.dm");
        fs::write(game.join(&name), format!("/var/slot_{n} = {n}\n")).unwrap();
        includes.push_str(&format!("#include \"{name}\"\n"));
    }
    includes.push_str(&fs::read_to_string(&dme).unwrap());
    fs::write(&dme, includes).unwrap();
    let parallel = [("DMRUN_STARTUP_PROFILE", "1"), ("RAYON_NUM_THREADS", "3")];
    let (cold, log) = run(game, &[], &parallel);
    assert!(log.contains("[cache] stored"), "{log}");
    for (threads, expected) in [("1", "false"), ("3", "true")] {
        let (warm, log) = run(game, &[], &[("DMRUN_STARTUP_PROFILE", "1"), ("RAYON_NUM_THREADS", threads)]);
        assert!(log.contains("[cache] hit") && log.contains(&format!("overlap={expected}")), "{log}");
        assert_eq!(cold, warm);
    }

    // Same bytes in the image, different source with identical mtime and length.
    let src = game.join("code/body.dm");
    let stamp = src.metadata().unwrap().modified().unwrap();
    let edited = fs::read_to_string(&src).unwrap().replace("BONUS 7", "BONUS 8");
    fs::write(&src, edited).unwrap();
    set_mtime(&src, stamp);
    let (changed, log) = run(game, &[], &parallel);
    assert!(log.contains("source content changed") && log.contains("[cache] stored"), "{log}");
    assert_ne!(cold, changed);
    assert!(changed.contains("value=11"), "{changed}");
    // Same sources, damaged tree. Never publish the damaged cache.
    let file = fs::read_dir(game.join("data/dmrun-cache")).unwrap().next().unwrap().unwrap().path();
    let mut bytes = fs::read(&file).unwrap();
    let manifest_size = u64::from_le_bytes(bytes[40..48].try_into().unwrap()) as usize;
    bytes[40 + 40 + manifest_size + 40] ^= 1;
    fs::write(&file, bytes).unwrap();
    let (recovered, log) = run(game, &[], &parallel);
    assert!(log.contains("damaged image section") && log.contains("[cache] stored"), "{log}");
    assert_eq!(changed, recovered);
    assert!(run(game, &[], &parallel).1.contains("[cache] hit"));
}
