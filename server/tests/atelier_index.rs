//! End-to-end static index, including the CLI's effect on a throwaway DM project.
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn run(dir: &Path, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dmrun"))
        .current_dir(dir)
        .env("DMRUN_CACHE_DIR", dir.join("cache"))
        .args(["atelier-index", "world.dme"])
        .args(flags)
        .output()
        .unwrap()
}

fn success(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn read_only_macros_inheritance_and_order() {
    let game = tempfile::tempdir().unwrap();
    let dir = game.path();
    fs::create_dir(dir.join("art")).unwrap();
    // The index must never need an actual image decoder.
    fs::write(dir.join("art/base.DMI"), b"not an image").unwrap();
    fs::write(dir.join("dmrun.json"), r#"{"defines":["FROM_JSON"]}"#).unwrap();
    fs::write(
        dir.join("dmrun.toml"),
        "[server]\ndefines = ['FROM_TOML']\n",
    )
    .unwrap();
    fs::write(
        dir.join("world.dme"),
        r#"
#define FILE_DIR "art"
#if defined(FROM_JSON) && defined(FROM_TOML) && defined(FROM_CLI)
#include "types.dm"
#endif
/var/global/boot = boot_marker()
/proc/boot_marker()
    text2file("init", "started")
/world/New()
    text2file("New", "started")
    del(world)
"#,
    )
    .unwrap();
    fs::write(
        dir.join("types.dm"),
        r#"
/turf/deck
    icon = 'floor.dmi'
/obj/base
    icon = 'base.DMI'
    icon_state = "机柜"
    dir = NORTHWEST
/obj/base/child
    icon_state = "open"
/obj/alias
    parent_type = /obj/base/child
    dir = HEADING
/obj/alias/child
    icon = 'art/new.dmi'
    icon_state = ""
/obj/diag
    parent_type = /obj/base
    dir = (NORTH | EAST)
/obj/excluded
    parent_type = /datum
    var/icon = 'ignored.dmi'
/mob/npc
    icon = 'mob.dmi'
"#,
    )
    .unwrap();
    let args = ["--lenient", "-D", "FROM_CLI", "-DHEADING=6"];
    let first = run(dir, &args);
    assert_eq!(
        success(&first),
        json!({
            "format": "dmrun-atelier-icons-v1",
            "types": [
                ["/obj/alias", "art/base.DMI", "open", 6],
                ["/obj/alias/child", "art/new.dmi", "", 6],
                ["/obj/base", "art/base.DMI", "机柜", 9],
                ["/obj/base/child", "art/base.DMI", "open", 9],
                ["/obj/diag", "art/base.DMI", "机柜", 5],
                ["/turf/deck", "floor.dmi", "", 2]
            ]
        })
    );
    assert_eq!(first.stdout, run(dir, &args).stdout);
    assert_eq!(
        fs::read_dir(dir).unwrap().count(),
        5,
        "no world boot, save or cache directory"
    );
}

#[test]
fn unknown_overrides_do_not_fall_back_or_disclose_paths() {
    let game = tempfile::tempdir().unwrap();
    let dir = game.path();
    let mut code = String::from(
        r#"
/obj/item
    icon = 'good.dmi'
    icon_state = "ok"
/obj/item/runtime
    icon = icon('new.dmi')
/obj/item/null_icon
    icon = null
/obj/item/choice
    icon_state = pick("a", "b")
/obj/item/choice/sub
    dir = 8
/obj/item/substitution
    icon_state = "id-[1]"
/obj/item/path
    icon_state = __FILE__
/obj/item/control
    icon_state = "bad\nname"
/obj/item/unknown_dir
    dir = pick(1, 4)
/obj/item/not_compass
    dir = 3
/obj/item/fraction
    dir = 2.5
"#,
    );
    for (n, file) in [
        "../out.dmi",
        "art/../out.dmi",
        "/absent/absolute.dmi",
        "Z:/icons/img.dmi",
        "https://host/img.dmi",
        "%2e%2e/img.dmi",
        "x#y.dmi",
        "a?.dmi",
        "space /img.dmi",
        "a//b.dmi",
        "./x.dmi",
        "other.png",
    ]
    .iter()
    .enumerate()
    {
        code.push_str(&format!("/obj/item/bad_{n}\n    icon = '{file}'\n"));
    }
    #[cfg(unix)]
    let outside = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        fs::write(outside.path().join("x.dmi"), b"x").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.join("external")).unwrap();
        code.push_str("/obj/item/link\n    icon = 'external/x.dmi'\n");
    }
    code.push_str(&format!(
        "/obj/item/long\n    icon_state = \"{}\"\n",
        "a".repeat(257)
    ));
    code.push_str(&format!(
        "/obj/item/long_file\n    icon = 'missing/{}.dmi'\n",
        "a".repeat(501)
    ));
    code.push_str(&format!("/obj/item/{}\n    dir = 2\n", "a".repeat(129)));
    fs::write(dir.join("world.dme"), code).unwrap();
    assert_eq!(
        success(&run(dir, &[]))["types"],
        json!([["/obj/item", "good.dmi", "ok", 2]])
    );
}

#[test]
fn no_partial_json_or_private_diagnostics_on_failure() {
    let game = tempfile::tempdir().unwrap();
    let dir = game.path();
    for code in [
        "/obj/good\n    icon = 'ok.dmi'\n#error private_details\n",
        "/obj/missing\n    parent_type = /obj/unknown\n    icon = 'x.dmi'\n",
        "/obj/no_icon\n    name = \"private_details\"\n",
    ] {
        fs::write(dir.join("world.dme"), code).unwrap();
        let result = run(dir, &["--lenient"]);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        let log = String::from_utf8_lossy(&result.stderr);
        assert!(!log.contains("private_details") && !log.contains(&*dir.to_string_lossy()));
    }
    fs::write(dir.join("world.dme"), "/obj/item\n    icon = 'a.dmi'\n").unwrap();
    for flags in [
        &["-D"][..],
        &["--load-snapshot", "private.dmsnap"],
        &["--http", "8380"],
    ] {
        let result = run(dir, flags);
        assert!(!result.status.success() && result.stdout.is_empty());
    }
}

#[test]
fn compass_values_and_explicit_config() {
    let game = tempfile::tempdir().unwrap();
    let dir = game.path();
    fs::write(dir.join("dmrun.toml"), "[server]\ndefines = ['WRONG']\n").unwrap();
    fs::write(
        dir.join("selected.toml"),
        "[server]\ndefines = ['CUSTOM']\n",
    )
    .unwrap();
    let mut code = String::from("#if defined(CUSTOM) && !defined(WRONG)\n");
    let mut expected = Vec::new();
    for (name, dir) in [
        ("EAST", 4),
        ("NORTH", 1),
        ("NORTHEAST", 5),
        ("NORTHWEST", 9),
        ("SOUTH", 2),
        ("SOUTHEAST", 6),
        ("SOUTHWEST", 10),
        ("WEST", 8),
    ] {
        let path = format!("/obj/{name}_marker");
        code.push_str(&format!(
            "{path}\n    icon = 'marker.dmi'\n    dir = {name}\n"
        ));
        expected.push(json!([path, "marker.dmi", "", dir]));
    }
    code.push_str("#endif\n");
    fs::write(dir.join("world.dme"), code).unwrap();
    let data = success(&run(dir, &["--config", "selected.toml"]));
    expected.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
    assert_eq!(data["types"], json!(expected));
}
