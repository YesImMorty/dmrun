//! Prewarming a candidate must catch incomplete assets without executing DM.
use std::fs;
use std::path::Path;
use std::process::Command;

const SOURCE: &str = "/world/New()\n    text2file(\"unexpected\", \"booted\")\n";

fn check(dir: &Path, failure: Option<&str>) {
    for marker in ["[cache] stored", "[cache] hit"] {
        let output = Command::new(env!("CARGO_BIN_EXE_dmrun"))
            .current_dir(dir)
            .env_remove("DMRUN_CACHE_DIR")
            .env_remove("DMRUN_CACHE")
            .env_remove("DMRUN_READY_WHEN")
            .args(["prewarm", "world.dme", "--allow-parse-errors"])
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(marker), "{stderr}");
        assert_eq!(output.status.success(), failure.is_none(), "{stderr}");
        if let Some(expected) = failure {
            assert!(stderr.contains(expected), "{stderr}");
        }
        assert!(!dir.join("booted").exists());
    }
}

#[test]
fn broken_active_includes_fail_even_on_cache_hits() {
    for file in ["level.dmm", "skin.dmf", "controls.dms", "station.dm"] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("world.dme"),
            format!("#include \"active.dm\"\n{SOURCE}"),
        )
        .unwrap();
        fs::write(
            dir.path().join("active.dm"),
            format!("#include \"{file}\"\n"),
        )
        .unwrap();
        check(dir.path(), Some("missing active #include"));
    }
}

#[test]
fn inactive_and_commented_includes_do_not_become_maps() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("world.dme"),
        format!(
            "#if 0\n#include \"unused.dmm\"\n#endif\n/*\n#include \"absent.dmm\"\n*/\n{SOURCE}"
        ),
    )
    .unwrap();
    fs::write(dir.path().join("unused.dmm"), "never active").unwrap();
    check(dir.path(), None);
}

#[test]
fn nested_map_and_interface_are_checked_before_and_after_repair() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("world.dme"),
        format!("#include \"files.dm\"\n{SOURCE}"),
    )
    .unwrap();
    fs::write(
        root.join("files.dm"),
        "#include \"level.dmm\"\n#include \"skin.dmf\"\n",
    )
    .unwrap();
    fs::write(root.join("skin.dmf"), "window \"main\"\n").unwrap();
    let map = root.join("level.dmm");
    fs::write(&map, "\"a\"=(/turf,/area)\n(1,1,1)={\"ab\"}\n").unwrap();
    check(root, Some("undefined DMM key"));
    fs::write(&map, "\"a\"=(/turf,/area)\n(1,1,1)={\"aa\"}\n").unwrap();
    check(root, None);
    fs::write(root.join("skin.dmf"), "window \"open\n").unwrap();
    check(root, Some("invalid startup interface"));
    fs::write(root.join("skin.dmf"), "window \"open\"\n").unwrap();
    check(root, None);
}

#[test]
fn combined_z_overflow_cannot_reach_world_new() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("world.dme"),
        format!("#include \"one.dmm\"\n#include \"two.dmm\"\n{SOURCE}"),
    )
    .unwrap();
    for file in ["one.dmm", "two.dmm"] {
        fs::write(
            root.join(file),
            "\"a\"=(/turf,/area)\n(1,1,2147483647)={\"a\"}\n",
        )
        .unwrap();
    }
    check(root, Some("combined DMM z overflow"));
}
