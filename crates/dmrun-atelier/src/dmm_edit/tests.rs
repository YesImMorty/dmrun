use super::*;
use crate::dmm_inspector::inspect_parsed_tile;
use crate::{dispatch_http, parse_dmm_str};
use serde_json::{Value, json};
use std::fs;

const MAP: &str = r#"//MAP CONVERTED BY dmm2tgm.py, 中文地图
"aa" = (
/mob/test,
/obj/door{
    name = "东门; \"A\" }";
    labels = list("a" = list(1,2), /obj/item = null);
    dir = 4
    },
/obj/item{tag = "tool"},
/datum/special,
/turf/test{density = 0},
/area/test{name = "Bridge"})
"bb" = (
/turf/space,
/area/space)

(1,1,1) = {"
bb
aa
"}
(3,1,1) = {"
aa
bb
"}
(1,1,2) = {"
aabb
"}
"#;

fn request(root: &Path, endpoint: &str, body: Value, status: u16) -> Vec<u8> {
    let response = dispatch_http(
        "POST",
        &format!("/api/v1/atelier/dmm/{endpoint}"),
        "",
        &serde_json::to_vec(&body).unwrap(),
        root,
    )
    .unwrap();
    assert_eq!(
        response.status,
        status,
        "{body} → {}",
        String::from_utf8_lossy(&response.body)
    );
    assert_eq!(
        response.content_type,
        if status == 200 && matches!(endpoint, "export" | "export-full") {
            "application/octet-stream"
        } else {
            "application/json; charset=utf-8"
        }
    );
    response.body
}

#[test]
fn sparse_region_rotations_unknown_layers_and_copy_between_levels() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = "地图.dmm";
    let src = MAP.replace('\n', "\r\n");
    fs::write(root.join(path), &src).unwrap();
    let results: Value = serde_json::from_slice(&request(
        root,
        "region",
        json!({
            "path":path, "x":1,"y":1,"z":1,"width":3,"height":2
        }),
        200,
    ))
    .unwrap();
    assert_eq!(results["keys"], json!(["aa", null, "bb", "bb", null, "aa"]));
    assert_eq!(
        results["dictionary"]["aa"][1]["vars"][0]["value"],
        r#""东门; \"A\" }""#
    );
    let sha = results["sha256"].as_str().unwrap();
    assert_eq!(sha, format!("{:x}", Sha256::digest(src.as_bytes())));
    let no_change = request(
        root,
        "export",
        json!({"path":path,"sha256":sha,"edits":[]}),
        200,
    );
    assert_eq!(no_change, src.as_bytes());

    let body = json!({"path":path,"sha256":sha,"edits":[
        {"x":1,"y":1,"z":1,"objects":[{"source_index":1,"dir":8},{"source_index":2},{"path":"/obj/new_obj","dir":2}]},
        {"x":3,"y":1,"z":1,"key":"aa","turf":"/turf/new_floor","area":"/area/test","objects":[]},
        {"x":2,"y":1,"z":2,"key":"aa"},
        {"x":1,"y":1,"z":2,"key":"bb"}
    ]});
    let bytes = request(root, "export", body.clone(), 200);
    assert_eq!(bytes, request(root, "export", body.clone(), 200));
    let output = String::from_utf8(bytes).unwrap();
    assert!(output.starts_with(src.split("(1,1,1)").next().unwrap()));
    assert!(!output.replace("\r\n", "").contains('\n'));
    let old = parse_dmm_str(&src).unwrap();
    let map = parse_dmm_str(&output).unwrap();
    let tile = |x, y, z| inspect_parsed_tile(&map, path, x, y, z).unwrap();
    let first = tile(1, 1, 1);
    assert_eq!(&first.prefabs[1].vars[..2], &old.dict["aa"][1].vars[..2]);
    assert_eq!(first.prefabs[1].vars[2].value, "8");
    assert_eq!(first.prefabs[2], old.dict["aa"][2]);
    assert_eq!(first.prefabs[3].path, "/obj/new_obj");
    assert_eq!(&first.prefabs[4..], &old.dict["aa"][3..]);
    let second = tile(3, 1, 1);
    assert_eq!(
        second
            .prefabs
            .iter()
            .map(|p| p.path.as_str())
            .collect::<Vec<_>>(),
        [
            "/mob/test",
            "/datum/special",
            "/turf/new_floor",
            "/area/test"
        ]
    );
    assert_eq!(second.prefabs[3], old.dict["aa"][5]);
    assert_eq!(tile(2, 1, 1).key, None);
    assert_eq!(tile(1, 1, 2).key.as_deref(), Some("bb"));
    assert_eq!(tile(2, 1, 2).key.as_deref(), Some("aa"));
    assert_eq!(tile(3, 2, 1).prefabs, old.dict["aa"]);
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), src);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);

    fs::write(root.join(path), "changed concurrently").unwrap();
    request(root, "export", body, 409);
    assert_eq!(fs::read(root.join(path)).unwrap(), b"changed concurrently");
}

#[test]
fn removing_an_object_preserves_other_layers_relative_order() {
    let src = "\"a\" = (/obj/first,/mob/player,/obj/second{dir=4},/turf,/area)\n(1,1,1) = {\"a\"}";
    let edit =
        serde_json::from_value(json!({"x":1,"y":1,"z":1,"objects":[{"source_index":2}]})).unwrap();
    let output = edit_source(src, &[edit]).unwrap();
    let parsed = parse_dmm_str(&output).unwrap();
    let tile = inspect_parsed_tile(&parsed, "", 1, 1, 1).unwrap();
    assert_eq!(tile.prefabs, &parsed.dict["a"][1..]);
}

#[test]
fn blank_map_reuses_identical_definitions_and_widens_all_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut edits: Vec<_> = (1..=53)
        .map(|x| json!({"x":x,"y":2,"z":1,"turf":format!("/turf/f{x}")}))
        .collect();
    edits.push(json!({"x":1,"y":1,"z":1,"turf":"/turf/f53"}));
    let output = request(
        dir.path(),
        "export",
        json!({"width":54,"height":2,"edits":edits}),
        200,
    );
    let parsed = parse_dmm_str(std::str::from_utf8(&output).unwrap()).unwrap();
    assert_eq!(parsed.keylen, 2);
    assert_eq!(parsed.dict.len(), 54);
    let tile = |x, y| inspect_parsed_tile(&parsed, "", x, y, 1).unwrap();
    for x in 1..=53 {
        assert_eq!(tile(x, 2).prefabs[0].path, format!("/turf/f{x}"));
    }
    assert_eq!(tile(1, 1).key, tile(53, 2).key);
    assert_eq!(tile(54, 1).prefabs[0].path, "/turf");
    assert_eq!(tile(54, 2).prefabs[1].path, "/area");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn malformed_maps_are_rejected_before_editing() {
    for src in [
        MAP.replace("\"aa\" =", "\"bb\" ="),
        MAP.replace("\"aa\" =", "\"x\" ="),
        MAP.replace("aabb", "aa?b"),
        MAP.replace("aabb", "aacc"),
        MAP.replace("aabb", "aaé"),
        MAP.replace("aabb", "aaa"),
        MAP.replace("aabb", "aa\nbbcc"),
        MAP.replace("aabb", "aa\n\nbb"),
        MAP.replace("(1,1,2)", "(1,1,1)"),
        MAP.replace("(1,1,2)", "(4096,1,2)"),
        MAP.replace("(1,1,2)", "(0,1,1)"),
        MAP.replace("(1,1,2)", "(1,1,4294967295)"),
        MAP.replace("/datum/special", "/turf/double"),
        MAP.replace("/datum/special", "/area/double"),
        MAP.replace("/datum/special", "/obj/危险"),
        MAP.replace("dir = 4", "dir = 4; dir = 6"),
        MAP.replace("dir = 4", "dir = 4;;"),
        MAP.replace("dir = 4", "dir = spawn()"),
        MAP.replace("dir = 4", "dir = 1e900"),
        MAP.replace("dir = 4", "dir = 1; = 0"),
        MAP.replace("dir = 4", "dir = 1; #include \"world.dm\""),
        MAP.replace("dir = 4", "dir = 'a/../b'"),
        MAP.replace("dir = 4", "dir = \"[call()]\""),
        MAP.replace("dir = 4", "dir = list("),
        MAP.replace("dir = 4", "dir = \"unterminated"),
        MAP.replace("dir = 4", "dir =\0"),
        MAP.trim_end_matches(['\n', '}']).to_owned(),
        MAP.to_owned() + "/* unterminated",
    ] {
        assert!(Map::parse(&src).is_err(), "unexpected valid map: {src}");
    }
}

#[test]
fn malformed_edit_aborts_the_entire_batch() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let file = root.join("source.dmm");
    fs::write(&file, MAP).unwrap();
    let sha = format!("{:x}", Sha256::digest(MAP.as_bytes()));
    for invalid in [
        json!({"key":"xy"}),
        json!({"key":"é"}),
        json!({}),
        json!({"x":2,"turf":"/turf"}),
        json!({"y":0,"key":"bb"}),
        json!({"z":3,"key":"aa"}),
        json!({"x":4294967295u32,"key":"aa"}),
        json!({"x":3,"y":2,"key":"bb"}),
        json!({"turf":"/obj/x"}),
        json!({"area":"/area//a"}),
        json!({"area":"/area/测试"}),
        json!({"turf":"/turf;world.Del()"}),
        json!({"turf":"/turf/x{density = 1}"}),
        json!({"objects":[{"path":"/mob"}]}),
        json!({"objects":[{"path":"/obj","dir":3}]}),
        json!({"objects":[{"source_index":0}]}),
        json!({"objects":[{"source_index":9}]}),
        json!({"objects":[{"source_index":1,"path":"/obj"}]}),
        json!({"objects":[{"source_index":1},{"source_index":1}]}),
        json!({"objects":[{"path":"/obj","vars":[]}]}),
        json!({"objects":null,"key":"aa"}),
        json!({"key":"aa","bad":true}),
    ] {
        let mut edit = json!({"x":1,"y":1,"z":1});
        edit.as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        request(
            root,
            "export",
            json!({"path":"source.dmm","sha256":sha,"edits":[
                {"x":3,"y":2,"z":1,"area":"/area/new_area"},edit
            ]}),
            400,
        );
    }
    assert_eq!(fs::read_to_string(file).unwrap(), MAP);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn route_methods_sandbox_and_request_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for name in ["region", "export"] {
        let route = format!("/api/v1/atelier/dmm/{name}");
        assert_eq!(
            dispatch_http("GET", &route, "", b"", root).unwrap().status,
            405
        );
        assert_eq!(
            dispatch_http("POST", &route, "", &vec![b' '; 4194305], root)
                .unwrap()
                .status,
            413
        );
    }
    let region = |path: &str, w: u32, status| {
        request(
            root,
            "region",
            json!({"path":path,"x":1,"y":1,"z":1,"width":w,"height":1}),
            status,
        )
    };
    region("../outside.dmm", 1, 403);
    region("/absolute.dmm", 1, 403);
    region("missing.dmm", 1, 404);
    region("other.txt", 1, 400);
    region("map.dmm", 129, 400);
    region("map.dmm", 0, 400);
    #[cfg(unix)]
    {
        let other = tempfile::tempdir().unwrap();
        let map = other.path().join("other.dmm");
        fs::write(&map, MAP).unwrap();
        std::os::unix::fs::symlink(&map, root.join("unsafe.dmm")).unwrap();
        region("unsafe.dmm", 1, 403);
    }
    for bad in [
        json!({"path":"m.dmm","edits":[]}),
        json!({"width":0,"height":1,"edits":[]}),
        json!({"width":1,"height":129,"edits":[]}),
        json!({"width":1,"height":1,"sha256":"x","edits":[]}),
        json!({"width":1,"height":1,"edits":vec![json!({"x":1,"y":1,"z":1,"key":"a"});16385]}),
    ] {
        request(root, "export", bad, 400);
    }
}

#[test]
fn block_comments_cannot_hide_keys_or_rows_from_the_runtime() {
    let map = "\"a\" = (/turf/old,/area)\n(1,1,1) = {\"a\"}\n";
    for prefix in [
        "/* source // generated */ ",
        "/* x *//* y */ ",
        "/*\n // note */",
    ] {
        assert!(Map::parse(&format!("{prefix}{map}")).is_err());
        let grid_hidden = map.replace("(1,1,1)", &format!("{prefix}(1,1,1)"));
        assert!(Map::parse(&grid_hidden).is_err());
    }
    for prefix in [
        "/* source // generated */\r\n",
        "/* x */ ",
        "/* // note\n */ ",
    ] {
        let src = format!("{prefix}{map}");
        assert_eq!(edit_source(&src, &[]).unwrap(), src);
    }
}

#[test]
fn hashes_pin_exact_source_bytes_across_widening_and_repeated_exports() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = "楼层.DMM";
    let file = root.join(path);
    let mut src = String::from("\u{feff}// 图纸\r\n");
    for &byte in ALPHABET {
        let key = byte as char;
        src.push_str(&format!(
            "\"{key}\" = (/obj/door{{name = \"东门 {key}\"; dir = 4}},/mob/crew,/turf/floor,/area/lab)\r\n"
        ));
    }
    src.push_str("(1,1,1) = {\"\r\naZ\r\n\"}\r\n(1,1,2) = {\"Za\"}\r\n");
    fs::write(&file, &src).unwrap();
    let region = || {
        let raw = request(
            root,
            "region",
            json!({
                "path":path,"x":1,"y":1,"z":1,"width":2,"height":1
            }),
            200,
        );
        serde_json::from_slice::<Value>(&raw).unwrap()
    };
    let original = region();
    let body = json!({"path":path, "sha256":original["sha256"], "edits":[
        {"x":1,"y":1,"z":1,"key":"Z","objects":[{"source_index":0,"dir":8}],"repeat":[[2,1,2]]}
    ]});
    let changed = src.replace("东门 Z", "西门 Z");
    assert_eq!(src.len(), changed.len());
    for variant in [
        &changed,
        &src.replace("\r\n", "\n"),
        &src.replace('\u{feff}', ""),
    ] {
        fs::write(&file, variant).unwrap();
        request(root, "export", body.clone(), 409);
        assert_eq!(fs::read_to_string(&file).unwrap(), *variant);
    }
    fs::write(&file, &src).unwrap();
    let bytes = request(root, "export", body.clone(), 200);
    assert_eq!(fs::read(&file).unwrap(), src.as_bytes());
    let output = std::str::from_utf8(&bytes).unwrap();
    assert!(output.starts_with("\u{feff}// 图纸\r\n"));
    let parsed = parse_dmm_str(output).unwrap();
    assert_eq!((parsed.keylen, parsed.dict.len()), (2, 53));
    for (x, z, dir) in [(1, 1, "8"), (2, 1, "4"), (1, 2, "4"), (2, 2, "8")] {
        let tile = inspect_parsed_tile(&parsed, path, x, 1, z).unwrap();
        assert_eq!(tile.prefabs[0].vars[0].value, "\"东门 Z\"");
        assert_eq!(tile.prefabs[0].vars[1].value, dir);
        assert_eq!(tile.prefabs[1].path, "/mob/crew");
    }
    // Simulate a user choosing the download as a new source. Never
    // interpret edits with old one-byte keys against the widened map.
    fs::write(&file, &bytes).unwrap();
    request(root, "export", body, 409);
    let reopened = region();
    assert_ne!(original["sha256"], reopened["sha256"]);
    assert_eq!(
        request(
            root,
            "export",
            json!({
                "path":path, "sha256":reopened["sha256"], "edits":[]
            }),
            200
        ),
        bytes
    );
}

#[test]
fn repo_fixtures_keep_their_original_text_and_stacks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = vec![root.join("examples/hello/maps/hello.dmm")];
    paths.extend(
        fs::read_dir(root.join("tests/diff"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "dmm")),
    );
    for path in paths {
        let src = fs::read_to_string(&path).unwrap();
        let strict = Map::parse(&src).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(edit_source(&src, &[]).unwrap(), src);
        let legacy = parse_dmm_str(&src).unwrap();
        for (key, stack) in legacy.dict {
            assert_eq!(stack, strict.dict[key.as_str()].stack);
        }
    }
}

#[test]
fn repeat_keeps_dense_maps_small_and_validates_every_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let repeated: Vec<_> = (0..128 * 128)
        .skip(1)
        .map(|i| [i % 128 + 1, i / 128 + 1, 1])
        .collect();
    let objects: Vec<_> = (0..26)
        .map(|i| json!({"path":format!("/obj/light{i}"),"dir":4}))
        .collect();
    let batch = json!({"width":128,"height":128,"edits":[
        {"x":1,"y":1,"z":1,"turf":"/turf/test","objects":objects,"repeat":repeated}
    ]});
    assert!(serde_json::to_vec(&batch).unwrap().len() < 256 * 1024);
    let bytes = request(tmp.path(), "export", batch, 200);
    let map = parse_dmm_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let first = inspect_parsed_tile(&map, "", 1, 1, 1).unwrap();
    assert_eq!(first.prefabs.len(), 28);
    assert_ne!(first.key.as_deref(), Some("a"));
    assert_eq!(map.dict.len(), 2);
    for (x, y) in [(1, 128), (128, 128), (128, 1), (44, 77)] {
        assert_eq!(
            first.key,
            inspect_parsed_tile(&map, "", x, y, 1).unwrap().key
        );
    }
    for repeat in [
        json!([]),
        json!([[1, 1, 1]]),
        json!([[2, 1, 1], [2, 1, 1]]),
        json!([[3, 1, 1]]),
        json!([[2, 1, 2]]),
        json!([[2, 1]]),
        json!(null),
        json!(vec![[2, 1, 1]; 16384]),
    ] {
        request(
            tmp.path(),
            "export",
            json!({"width":2,"height":1,"edits":[
                {"x":1,"y":1,"z":1,"turf":"/turf/test","repeat":repeat}
            ]}),
            400,
        );
    }
    fs::write(tmp.path().join("test.dmm"), MAP).unwrap();
    let (_, hash) = source(tmp.path(), "test.dmm").unwrap();
    for edit in [
        json!({"x":1,"y":1,"z":1,"turf":"/turf","repeat":[[3,1,1]]}),
        json!({"x":1,"y":1,"z":1,"key":"aa","repeat":[[2,1,1]]}),
    ] {
        request(
            tmp.path(),
            "export",
            json!({"path":"test.dmm","sha256":hash,"edits":[edit]}),
            400,
        );
    }
    let copied = request(
        tmp.path(),
        "export",
        json!({"path":"test.dmm","sha256":hash,"edits":[
            {"x":1,"y":1,"z":1,"key":"aa","repeat":[[3,1,1]]}
        ]}),
        200,
    );
    let map = parse_dmm_str(std::str::from_utf8(&copied).unwrap()).unwrap();
    assert_eq!(
        inspect_parsed_tile(&map, "", 3, 1, 1)
            .unwrap()
            .key
            .as_deref(),
        Some("aa")
    );
    assert_eq!(
        fs::read_to_string(tmp.path().join("test.dmm")).unwrap(),
        MAP
    );
}

#[test]
fn legacy_paths_named_list_entries_and_ordered_list_resets_survive_new_definitions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src=MAP.replace("dir = 4",r#"icon = 'icons\fixtures\door.dmi'; names = null; names = list(NO="TEST", o2list=list(inside = 1), "normal"); dir = 4"#);
    fs::write(root.join("old.dmm"), &src).unwrap();
    let sha = format!("{:x}", Sha256::digest(src.as_bytes()));
    let result = request(
        root,
        "export",
        json!({
            "path":"old.dmm","sha256":sha,
            "edits":[{"x":1,"y":1,"z":1,"objects":[{"source_index":1,"dir":8}]}]
        }),
        200,
    );
    let next = String::from_utf8(result).unwrap();
    assert!(next.contains(r#"icon = 'icons\fixtures\door.dmi'"#));
    assert_eq!(next.matches("names = null").count(), 2);
    assert_eq!(
        next.matches(r#"names = list(NO="TEST", o2list=list(inside = 1), "normal")"#)
            .count(),
        2
    );
    assert!(next.contains("dir = 8"));
    assert_eq!(fs::read(root.join("old.dmm")).unwrap(), src.as_bytes());
    for invalid in [
        r#"icon = '..\bad.dmi'"#,
        r#"icon = 'icons\../bad.dmi'"#,
        r#"icon = '\\server\share.dmi'"#,
        r#"icon = 'C:\Windows\x.dmi'"#,
        r#"icon = 'assets\ .. \x.dmi'"#,
        "names = list(x)",
        "names = list(x = foo())",
        "names = list(a+b=1)",
        "names = list(x=1=2)",
        "names = list(x=)",
        "names = list(=1)",
        "names = null; names = list(); names = list()",
        "dir = null; dir = list(1)",
        "names = 1; names = list()",
        "names = null; names = 3",
    ] {
        assert!(
            Map::parse(&MAP.replace("dir = 4", invalid)).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn validate_var_value_accepts_dm_literals_and_rejects_injections() {
    for good in [
        "0",
        "4",
        "-42",
        "+3.5",
        "0.25",
        "1e4",
        "null",
        "(4)",
        r#""hello \"world\"""#,
        r#""东门""#,
        "'icons/turf/floors.dmi'",
        r"'icons\obj\doors.dmi'",
        "/obj/item/crowbar",
        "/mob/living/simple_animal/corgi",
        "list()",
        "list(1, 2, 3)",
        r#"list("a" = list(1, 2), /obj/item = null, key_name = "val")"#,
        "  42  ",
    ] {
        assert!(
            syntax::validate_var_value(good).is_ok(),
            "expected valid DM literal: {good:?}"
        );
    }

    for bad in [
        "",
        "   ",
        "spawn()",
        "world.Del()",
        "1; density = 0",
        r#""foo" }"#,
        r#""[call()]""#,
        "\"line1\nline2\"",
        "\"unterminated",
        "'../escape.dmi'",
        r"'icons\..\escape.dmi'",
        "/obj/item; world.Del()",
        "/obj/危险",
        "nullify",
        "1e900",
        "NaN",
        "inf",
        "list(1, 2",
        "list(x)",
        "list(a = spawn())",
        "1 + 2",
        "0\0",
    ] {
        assert!(
            syntax::validate_var_value(bad).is_err(),
            "expected invalid DM literal to be rejected: {bad:?}"
        );
    }
}

#[test]
fn full_map_loads_255x255_multi_z_and_windows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = "station255.dmm";

    // Build a real 255x255 multi-Z (Z=1 and Z=3) TGM map
    let mut src = String::from(
        "//MAP CONVERTED BY dmm2tgm.py\n\"aa\" = (\n/turf/open/space,\n/area/space)\n\"bb\" = (\n/turf/open/floor/plasteel,\n/area/station/hallway)\n\"cc\" = (\n/mob/living/simple_animal/corgi{\n\tname = \"Ian\"\n\t},\n/turf/open/floor/plasteel,\n/area/station/bridge)\n\n",
    );
    let space_row = "aa".repeat(255) + "\n";
    let mut z1_body = String::with_capacity(255 * (510 + 1));
    for r in 0..255 {
        if r == 0 {
            // Top row (y=255): put "cc" at x=255
            z1_body.push_str(&"aa".repeat(254));
            z1_body.push_str("cc\n");
        } else if r == 254 {
            // Bottom row (y=1): put "bb" at x=1
            z1_body.push_str("bb");
            z1_body.push_str(&"aa".repeat(254));
            z1_body.push('\n');
        } else {
            z1_body.push_str(&space_row);
        }
    }
    src.push_str(&format!("(1,1,1) = {{\"\n{z1_body}\"}}\n"));
    src.push_str("(1,1,3) = {\"\nbbcc\naabb\n\"}\n");
    fs::write(root.join(path), &src).unwrap();

    // Default Z=1 loads full 255x255 grid
    let raw = request(root, "map", json!({"path": path}), 200);
    let resp: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(resp["path"], path);
    assert_eq!(resp["tgm"], true);
    assert_eq!(resp["width"], 255);
    assert_eq!(resp["height"], 255);
    assert_eq!(resp["z"], 1);
    assert_eq!(resp["z_levels"], json!([1, 3]));
    assert_eq!(resp["x"], 1);
    assert_eq!(resp["y"], 1);
    let keys = resp["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 255 * 255);
    // (1,1,1) is index 0 -> "bb"
    assert_eq!(keys[0], "bb");
    // (255,255,1) is last index -> "cc"
    assert_eq!(keys[255 * 255 - 1], "cc");
    assert_eq!(resp["dictionary"]["cc"][0]["kind"], "mob");
    assert_eq!(resp["dictionary"]["cc"][0]["vars"][0]["value"], "\"Ian\"");

    // Request Z=3 returns its own 2x2 bounding box
    let raw_z3 = request(root, "map", json!({"path": path, "z": 3}), 200);
    let resp_z3: Value = serde_json::from_slice(&raw_z3).unwrap();
    assert_eq!(resp_z3["z"], 3);
    assert_eq!(resp_z3["width"], 2);
    assert_eq!(resp_z3["height"], 2);
    assert_eq!(resp_z3["keys"], json!(["aa", "bb", "bb", "cc"]));

    // Explicit sub-window works cleanly
    let raw_win = request(
        root,
        "map",
        json!({"path": path, "z": 1, "x": 254, "y": 254, "width": 2, "height": 2}),
        200,
    );
    let resp_win: Value = serde_json::from_slice(&raw_win).unwrap();
    assert_eq!(resp_win["keys"], json!(["aa", "aa", "aa", "cc"]));

    // Dimensions > 512 rejected with 400
    request(
        root,
        "map",
        json!({"path": path, "z": 1, "width": 513, "height": 1}),
        400,
    );
}

#[test]
fn stack_edits_support_mobs_arbitrary_vars_and_reject_invalid_stacks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = "stack.dmm";
    fs::write(root.join(path), MAP).unwrap();
    let sha = format!("{:x}", Sha256::digest(MAP.as_bytes()));

    let bytes = request(
        root,
        "export-full",
        json!({
            "path": path,
            "sha256": sha,
            "edits": [{
                "x": 1,
                "y": 1,
                "z": 1,
                "stack": [
                    {
                        "path": "/mob/living/simple_animal/corgi",
                        "kind": "mob",
                        "vars": [
                            {"key": "name", "value": "\"Ian\""},
                            {"key": "dir", "value": "8"},
                            {"key": "color", "value": "\"#ffaa00\""},
                            {"key": "icon", "value": "'icons/mob/pets.dmi'"},
                            {"key": "extra", "value": "list(\"tag\" = /obj/item/bone, count = 2)"}
                        ]
                    },
                    {
                        "path": "/obj/structure/bed/dogbed",
                        "vars": [{"key": "anchored", "value": "1"}]
                    },
                    {
                        "path": "/turf/open/floor/carpet",
                        "kind": "turf",
                        "vars": []
                    },
                    {
                        "path": "/area/station/command/heads_quarters/hop",
                        "kind": "area",
                        "vars": [{"key": "name", "value": "\"HoP Office\""}]
                    }
                ],
                "repeat": [[3, 1, 1]]
            }]
        }),
        200,
    );
    let out = String::from_utf8(bytes).unwrap();
    let parsed = parse_dmm_str(&out).unwrap();
    let t1 = inspect_parsed_tile(&parsed, path, 1, 1, 1).unwrap();
    let t2 = inspect_parsed_tile(&parsed, path, 3, 1, 1).unwrap();
    assert_eq!(t1.key, t2.key);
    assert_eq!(t1.prefabs.len(), 4);
    assert_eq!(t1.prefabs[0].kind, "mob");
    assert_eq!(t1.prefabs[0].path, "/mob/living/simple_animal/corgi");
    assert_eq!(t1.prefabs[0].vars.len(), 5);
    assert_eq!(t1.prefabs[0].vars[4].value, r#"list("tag" = /obj/item/bone, count = 2)"#);
    // Original file on disk must be untouched by export-full
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), MAP);

    // Invalid stacks must be rejected (400)
    for bad_edit in [
        // Missing turf
        json!({"x":1,"y":1,"z":1,"stack":[{"path":"/area/space"}]}),
        // Missing area
        json!({"x":1,"y":1,"z":1,"stack":[{"path":"/turf/space"}]}),
        // Multiple turfs
        json!({"x":1,"y":1,"z":1,"stack":[{"path":"/turf/a"},{"path":"/turf/b"},{"path":"/area/space"}]}),
        // Multiple areas
        json!({"x":1,"y":1,"z":1,"stack":[{"path":"/turf/a"},{"path":"/area/a"},{"path":"/area/b"}]}),
        // Empty stack
        json!({"x":1,"y":1,"z":1,"stack":[]}),
        // Injection in var value
        json!({"x":1,"y":1,"z":1,"stack":[
            {"path":"/obj/chair","vars":[{"key":"name","value":"\"ok\"; world.Del()"}]},
            {"path":"/turf/space"},
            {"path":"/area/space"}
        ]}),
        // Invalid var identifier
        json!({"x":1,"y":1,"z":1,"stack":[
            {"path":"/obj/chair","vars":[{"key":"1bad","value":"1"}]},
            {"path":"/turf/space"},
            {"path":"/area/space"}
        ]}),
        // Duplicate var
        json!({"x":1,"y":1,"z":1,"stack":[
            {"path":"/obj/chair","vars":[{"key":"dir","value":"2"},{"key":"dir","value":"4"}]},
            {"path":"/turf/space"},
            {"path":"/area/space"}
        ]}),
        // Combining stack with turf
        json!({"x":1,"y":1,"z":1,"turf":"/turf/space","stack":[{"path":"/turf/space"},{"path":"/area/space"}]}),
        // Conflicting kind
        json!({"x":1,"y":1,"z":1,"stack":[{"path":"/turf/space","kind":"obj"},{"path":"/area/space"}]}),
    ] {
        request(
            root,
            "export-full",
            json!({"path": path, "sha256": sha, "edits": [bad_edit]}),
            400,
        );
    }
}

#[test]
fn save_enforces_sha_lock_writes_atomically_creates_backup_and_prunes_unused_keys() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = "_maps/station/deck1.dmm";
    let full = root.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();

    // Key "cc" is completely unused; "aa" is used on Z=1 and Z=2; "bb" is only used on Z=1 (1,2,1).
    let src = "\u{feff}// Header comment\r\n\
\"aa\" = (\r\n/turf/open/floor/plasteel,\r\n/area/station/bridge)\r\n\
\"bb\" = (\r\n/turf/open/space,\r\n/area/space)\r\n\
// Comment before cc\r\n\
\"cc\" = (\r\n/turf/closed/wall,\r\n/area/station/bridge)\r\n\
\r\n\
(1,1,1) = {\"\r\n\
bb\r\n\
aa\r\n\
\"}\r\n\
(1,1,2) = {\"\r\n\
aa\r\n\
\"}\r\n";
    fs::write(&full, src).unwrap();
    let orig_sha = format!("{:x}", Sha256::digest(src.as_bytes()));

    // Wrong SHA -> 409 Conflict, disk untouched, no backup created
    let bad_sha = "0".repeat(64);
    request(
        root,
        "save",
        json!({
            "path": path,
            "sha256": bad_sha,
            "edits": [{"x": 1, "y": 2, "z": 1, "turf": "/turf/closed/wall/r_wall"}]
        }),
        409,
    );
    assert_eq!(fs::read_to_string(&full).unwrap(), src);
    assert!(!root.join(".dmrun-cache/map-backups").exists());

    // Valid save replacing "bb" on (1,2,1) and pruning unused keys ("bb" and "cc"), keeping "aa" (used on Z=1 & Z=2)
    let resp_raw = request(
        root,
        "save",
        json!({
            "path": path,
            "sha256": orig_sha,
            "prune_unused_keys": true,
            "edits": [{
                "x": 1,
                "y": 2,
                "z": 1,
                "stack": [
                    {"path": "/turf/closed/wall/r_wall"},
                    {"path": "/area/station/bridge"}
                ]
            }]
        }),
        200,
    );
    let saved: Value = serde_json::from_slice(&resp_raw).unwrap();
    assert_eq!(saved["ok"], true);
    assert_eq!(saved["path"], path);
    assert_eq!(saved["edited_tiles"], 1);
    assert_eq!(saved["new_keys"], 1);
    assert_eq!(saved["pruned_keys"], 2);

    let on_disk = fs::read_to_string(&full).unwrap();
    assert_eq!(
        saved["sha256"].as_str().unwrap(),
        format!("{:x}", Sha256::digest(on_disk.as_bytes()))
    );
    assert_eq!(saved["bytes"].as_u64().unwrap() as usize, on_disk.len());
    // BOM, header comment, inline comment, and CRLF preserved
    assert!(on_disk.starts_with("\u{feff}// Header comment\r\n"));
    assert!(on_disk.contains("// Comment before cc\r\n"));
    assert!(!on_disk.replace("\r\n", "").contains('\n'));
    // Pruned keys removed, surviving "aa" preserved
    let strict = Map::parse(&on_disk).unwrap();
    assert!(strict.dict.contains_key("aa"));
    assert!(!strict.dict.contains_key("bb"));
    assert!(!strict.dict.contains_key("cc"));
    assert_eq!(strict.dict.len(), 2);

    // Backup exists under .dmrun-cache/map-backups and matches original bytes exactly
    let backups: Vec<_> = fs::read_dir(root.join(".dmrun-cache/map-backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), src);

    // Old SHA now gets 409; new SHA succeeds with create_backup: false (no extra backup)
    request(
        root,
        "save",
        json!({"path": path, "sha256": orig_sha, "edits": []}),
        409,
    );
    let second_sha = saved["sha256"].as_str().unwrap();
    request(
        root,
        "save",
        json!({"path": path, "sha256": second_sha, "create_backup": false, "edits": []}),
        200,
    );
    let backups_after: Vec<_> = fs::read_dir(root.join(".dmrun-cache/map-backups"))
        .unwrap()
        .collect();
    assert_eq!(backups_after.len(), 1);
}

#[test]
fn sanitize_strips_default_vars_while_keeping_overrides_and_list_resets() {
    use crate::project_index::{ProjectIndexSnapshot, TypeVarSnapshot};

    let mut types = HashMap::new();
    types.insert(
        "/obj/door".to_owned(),
        TypeVarSnapshot {
            kind: "obj".to_owned(),
            parent: Some("/obj".to_owned()),
            defaults: HashMap::from([
                ("dir".to_owned(), "2".to_owned()),
                ("name".to_owned(), "\"door\"".to_owned()),
                ("access".to_owned(), "null".to_owned()),
            ]),
        },
    );
    let idx = ProjectIndexSnapshot {
        dme: "test.dme".to_owned(),
        types,
    };

    let src = "\"a\" = (/turf/floor,/area/test)\n\n(1,1,1) = {\"\na\n\"}\n";
    let edit: Edit = serde_json::from_value(json!({
        "x": 1,
        "y": 1,
        "z": 1,
        "stack": [
            {
                "path": "/obj/door",
                "vars": [
                    {"key": "dir", "value": "2"},
                    {"key": "name", "value": "\"Bridge Door\""},
                    {"key": "access", "value": "null"},
                    {"key": "access", "value": "list(1, 2)"}
                ]
            },
            {"path": "/turf/floor"},
            {"path": "/area/test"}
        ]
    }))
    .unwrap();

    let opts = PatchOptions {
        prune_unused_keys: true,
        sanitize_index: Some(&idx),
        max_cost: FULL_PATCH_COST_LIMIT,
    };
    let out = edit_source_with_options(src, &[edit], &opts).unwrap();
    assert_eq!(out.pruned_keys, 1);
    assert_eq!(out.new_keys, 1);
    let parsed = Map::parse(&out.text).unwrap();
    let tile_key = parsed.key(parsed.offset(1, 1, 1).unwrap());
    let door = &parsed.dict[tile_key].stack[0];
    // `dir = 2` was stripped because it matched the default; `name` and `access` reset+list survived!
    assert_eq!(door.vars.len(), 3);
    assert!(!door.vars.iter().any(|v| v.key == "dir"));
    assert_eq!(door.vars[0].key, "name");
    assert_eq!(door.vars[1], DmmVarDto { key: "access".into(), value: "null".into() });
    assert_eq!(door.vars[2], DmmVarDto { key: "access".into(), value: "list(1, 2)".into() });
}

#[test]
fn create_map_generates_tgm_and_standard_and_guards_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Create a multi-Z TGM map in a nested directory that doesn't exist yet
    let raw = request(
        root,
        "create",
        json!({
            "path": "_maps/custom/new_station.dmm",
            "width": 16,
            "height": 12,
            "z_levels": 3,
            "turf": "/turf/open/floor/plating",
            "area": "/area/station/construction"
        }),
        200,
    );
    let created: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(created["ok"], true);
    assert_eq!(created["width"], 16);
    assert_eq!(created["height"], 12);
    assert_eq!(created["z_levels"], 3);

    // Load back via dmm/map
    let map_raw = request(
        root,
        "map",
        json!({"path": "_maps/custom/new_station.dmm", "z": 2}),
        200,
    );
    let loaded: Value = serde_json::from_slice(&map_raw).unwrap();
    assert_eq!(loaded["tgm"], true);
    assert_eq!(loaded["z_levels"], json!([1, 2, 3]));
    assert_eq!(loaded["width"], 16);
    assert_eq!(loaded["height"], 12);
    assert_eq!(loaded["sha256"], created["sha256"]);

    // Existing file rejected with 409 unless overwrite == true
    request(
        root,
        "create",
        json!({"path": "_maps/custom/new_station.dmm", "width": 4, "height": 4}),
        409,
    );

    // Overwrite as standard (non-TGM) format succeeds
    let raw2 = request(
        root,
        "create",
        json!({
            "path": "_maps/custom/new_station.dmm",
            "width": 4,
            "height": 4,
            "tgm": false,
            "overwrite": true
        }),
        200,
    );
    let overwritten: Value = serde_json::from_slice(&raw2).unwrap();
    assert_eq!(overwritten["width"], 4);
    let loaded2: Value = serde_json::from_slice(&request(
        root,
        "map",
        json!({"path": "_maps/custom/new_station.dmm"}),
        200,
    ))
    .unwrap();
    assert_eq!(loaded2["tgm"], false);

    // Validation & sandbox rejections
    request(
        root,
        "create",
        json!({"path": "../outside.dmm", "width": 4, "height": 4}),
        403,
    );
    for bad in [
        json!({"path": "bad.txt", "width": 4, "height": 4}),
        json!({"path": "big.dmm", "width": 513, "height": 4}),
        json!({"path": "deep.dmm", "width": 4, "height": 4, "z_levels": 17}),
        json!({"path": "bad_turf.dmm", "width": 4, "height": 4, "turf": "/obj/chair"}),
        json!({"path": "bad_area.dmm", "width": 4, "height": 4, "area": "/turf/space"}),
    ] {
        request(root, "create", bad, 400);
    }
}

#[test]
fn route_body_limits_match_v2_contracts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // 1 MiB limit on map & create
    for route in ["dmm/map", "dmm/create"] {
        assert_eq!(
            dispatch_http(
                "POST",
                &format!("/api/v1/atelier/{route}"),
                "",
                &vec![b' '; (1 << 20) + 1],
                root,
            )
            .unwrap()
            .status,
            413
        );
    }
    // 4 MiB limit preserved on legacy export
    assert_eq!(
        dispatch_http(
            "POST",
            "/api/v1/atelier/dmm/export",
            "",
            &vec![b' '; (4 << 20) + 1],
            root,
        )
        .unwrap()
        .status,
        413
    );
    // 16 MiB limit on save & export-full (accepts >4 MiB, rejects >16 MiB)
    for route in ["dmm/save", "dmm/export-full"] {
        let over_4m = dispatch_http(
            "POST",
            &format!("/api/v1/atelier/{route}"),
            "",
            &vec![b' '; (4 << 20) + 1],
            root,
        )
        .unwrap();
        assert_eq!(over_4m.status, 400, "{route} must not 413 on 4 MiB + 1");

        let over_16m = dispatch_http(
            "POST",
            &format!("/api/v1/atelier/{route}"),
            "",
            &vec![b' '; (16 << 20) + 1],
            root,
        )
        .unwrap();
        assert_eq!(over_16m.status, 413, "{route} must 413 above 16 MiB");
    }
}

#[test]
fn save_with_live_dme_sanitize_strips_redundant_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::write(
        root.join("mini.dme"),
        r#"#include "world.dm"
"#,
    )
    .unwrap();
    fs::write(
        root.join("world.dm"),
        r#"/turf/floor
	name = "steel floor"
	dir = 2
/area/room
	name = "Room"
/obj/lamp
	name = "lamp"
	dir = 2
"#,
    )
    .unwrap();

    let map_src = "\"a\" = (\n/turf/floor,\n/area/room)\n\n(1,1,1) = {\"\na\n\"}\n";
    fs::write(root.join("room.dmm"), map_src).unwrap();
    let sha = format!("{:x}", Sha256::digest(map_src.as_bytes()));

    let raw = request(
        root,
        "save",
        json!({
            "path": "room.dmm",
            "sha256": sha,
            "sanitize": true,
            "dme": "mini.dme",
            "prune_unused_keys": true,
            "create_backup": false,
            "edits": [{
                "x": 1,
                "y": 1,
                "z": 1,
                "stack": [
                    {
                        "path": "/obj/lamp",
                        "vars": [
                            {"key": "dir", "value": "2"},
                            {"key": "name", "value": "\"Bridge Lamp\""}
                        ]
                    },
                    {"path": "/turf/floor", "vars": [{"key": "dir", "value": "2"}]},
                    {"path": "/area/room"}
                ]
            }]
        }),
        200,
    );
    let resp: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["pruned_keys"], 1);
    let saved_src = fs::read_to_string(root.join("room.dmm")).unwrap();
    assert!(!saved_src.contains("dir = 2"), "redundant dir=2 should be sanitized: {saved_src}");
    assert!(saved_src.contains(r#"name = "Bridge Lamp""#));
}

#[test]
fn merge_two_single_z_maps_of_different_dimensions_pads_and_saves() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // z1: 2x2 map
    let z1 = r#""a" = (/turf/open/floor/iron, /area/station/deck1)
"b" = (/turf/closed/wall, /area/station/deck1)

(1,1,1) = {"
ba
ab
"}
"#;
    // z2: 4x3 map with openspace over (1,1)
    let z2 = r#""x" = (/turf/open/openspace, /area/station/deck2)
"y" = (/obj/structure/table, /turf/open/floor/plating, /area/station/deck2)

(1,1,1) = {"
yyyy
yxyy
xxyy
"}
"#;
    fs::create_dir_all(root.join("_maps")).unwrap();
    fs::write(root.join("_maps/deck1.dmm"), z1).unwrap();
    fs::write(root.join("_maps/deck2.dmm"), z2).unwrap();

    // 1. In-memory merge (no save_as)
    let raw = request(
        root,
        "merge",
        json!({ "paths": ["_maps/deck1.dmm", "_maps/deck2.dmm"] }),
        200,
    );
    let resp: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(resp["width"], 4);
    assert_eq!(resp["height"], 3);
    assert_eq!(resp["z_levels"], json!([1, 2]));
    assert_eq!(resp["sources"].as_array().unwrap().len(), 2);
    assert_eq!(resp["sources"][0], json!({
        "z": 1, "path": "_maps/deck1.dmm", "source_z": 1, "width": 2, "height": 2
    }));
    assert_eq!(resp["sources"][1], json!({
        "z": 2, "path": "_maps/deck2.dmm", "source_z": 1, "width": 4, "height": 3
    }));

    // Verify first_layer is padded to 4x3 and matches FullMapResponse schema.
    let fl = &resp["first_layer"];
    assert_eq!(fl["width"], 4);
    assert_eq!(fl["height"], 3);
    assert_eq!(fl["z"], 1);
    assert_eq!(fl["z_levels"], json!([1, 2]));
    assert_eq!(fl["x"], 1);
    assert_eq!(fl["y"], 1);
    let keys = fl["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 12);
    let dict = fl["dictionary"].as_object().unwrap();

    // Tile (1, 1) -> idx 0 (bottom-left of deck1: 'a' = iron floor)
    let k_1_1 = keys[0].as_str().unwrap();
    assert_eq!(dict[k_1_1][0]["path"], "/turf/open/floor/iron");
    // Tile (2, 1) -> idx 1 ('b' = wall)
    let k_2_1 = keys[1].as_str().unwrap();
    assert_eq!(dict[k_2_1][0]["path"], "/turf/closed/wall");
    // Tile (3, 1) -> idx 2 (outside deck1 2x2 -> padded with /turf/open/space + /area/space)
    let k_3_1 = keys[2].as_str().unwrap();
    assert_eq!(dict[k_3_1][0]["path"], "/turf/open/space");
    assert_eq!(dict[k_3_1][1]["path"], "/area/space");
    // Tile (1, 3) -> idx 8 (row y=3, outside deck1 2x2 -> padded)
    let k_1_3 = keys[8].as_str().unwrap();
    assert_eq!(dict[k_1_3][0]["path"], "/turf/open/space");

    // 2. Merge with save_as writes valid multi-Z TGM file
    let saved_raw = request(
        root,
        "merge",
        json!({
            "paths": ["_maps/deck1.dmm", "_maps/deck2.dmm"],
            "save_as": "_maps/merged_out.dmm"
        }),
        200,
    );
    let saved_resp: Value = serde_json::from_slice(&saved_raw).unwrap();
    assert_eq!(saved_resp["saved_path"], "_maps/merged_out.dmm");
    assert!(saved_resp["sha256"].as_str().unwrap().len() == 64);

    let merged_text = fs::read_to_string(root.join("_maps/merged_out.dmm")).unwrap();
    let parsed = parse_dmm_str(&merged_text).unwrap();
    assert_eq!(
        inspect_parsed_tile(&parsed, "_maps/merged_out.dmm", 1, 1, 1).unwrap().prefabs[0].path,
        "/turf/open/floor/iron"
    );
    assert_eq!(
        inspect_parsed_tile(&parsed, "_maps/merged_out.dmm", 4, 3, 1).unwrap().prefabs[0].path,
        "/turf/open/space"
    );
    assert_eq!(
        inspect_parsed_tile(&parsed, "_maps/merged_out.dmm", 1, 1, 2).unwrap().prefabs[0].path,
        "/turf/open/openspace"
    );
    assert_eq!(
        inspect_parsed_tile(&parsed, "_maps/merged_out.dmm", 4, 3, 2).unwrap().prefabs[0].path,
        "/obj/structure/table"
    );

    // 3. Re-saving without overwrite returns 409
    request(
        root,
        "merge",
        json!({
            "paths": ["_maps/deck1.dmm", "_maps/deck2.dmm"],
            "save_as": "_maps/merged_out.dmm"
        }),
        409,
    );
}

#[test]
fn merge_two_z_file_with_one_z_file_produces_three_z_levels() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let two_z = r#""a" = (/turf/open/floor/iron, /area/station/z1)
"b" = (/turf/open/floor/plating, /area/station/z2)

(1,1,1) = {"
aa
aa
"}
(1,1,2) = {"
bb
bb
"}
"#;
    let one_z = r#""c" = (/turf/open/openspace, /area/station/z3)

(1,1,1) = {"
ccc
ccc
"}
"#;
    fs::write(root.join("base_2z.dmm"), two_z).unwrap();
    fs::write(root.join("top_1z.dmm"), one_z).unwrap();

    let raw = request(
        root,
        "merge",
        json!({
            "paths": ["base_2z.dmm", "top_1z.dmm"],
            "save_as": "combined_3z.dmm"
        }),
        200,
    );
    let resp: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(resp["width"], 3);
    assert_eq!(resp["height"], 2);
    assert_eq!(resp["z_levels"], json!([1, 2, 3]));
    assert_eq!(resp["sources"].as_array().unwrap().len(), 3);
    assert_eq!(resp["sources"][0]["source_z"], 1);
    assert_eq!(resp["sources"][1]["source_z"], 2);
    assert_eq!(resp["sources"][2]["path"], "top_1z.dmm");
    assert_eq!(resp["sources"][2]["source_z"], 1);
    assert_eq!(resp["sources"][2]["z"], 3);

    let parsed = parse_dmm_str(&fs::read_to_string(root.join("combined_3z.dmm")).unwrap()).unwrap();
    assert_eq!(inspect_parsed_tile(&parsed, "", 1, 1, 1).unwrap().prefabs[1].path, "/area/station/z1");
    assert_eq!(inspect_parsed_tile(&parsed, "", 3, 1, 1).unwrap().prefabs[0].path, "/turf/open/space");
    assert_eq!(inspect_parsed_tile(&parsed, "", 1, 1, 2).unwrap().prefabs[1].path, "/area/station/z2");
    assert_eq!(inspect_parsed_tile(&parsed, "", 3, 1, 2).unwrap().prefabs[0].path, "/turf/open/space");
    assert_eq!(inspect_parsed_tile(&parsed, "", 3, 2, 3).unwrap().prefabs[0].path, "/turf/open/openspace");
}

#[test]
fn save_merged_validates_writes_and_backs_up() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let valid_tgm = "//MAP CONVERTED BY dmm2tgm.py\n\"a\" = (\n/turf/open/space,\n/area/space)\n\n(1,1,1) = {\"\na\n\"}\n(1,1,2) = {\"\na\n\"}\n";
    let raw = request(
        root,
        "save-merged",
        json!({ "path": "_maps/out/station_merged.dmm", "content": valid_tgm }),
        200,
    );
    let resp: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["z_levels"], json!([1, 2]));
    assert_eq!(resp["sha256"].as_str().unwrap().len(), 64);

    // Conflict without overwrite
    request(
        root,
        "save-merged",
        json!({ "path": "_maps/out/station_merged.dmm", "content": valid_tgm }),
        409,
    );

    // Overwrite succeeds and creates backup
    let raw2 = request(
        root,
        "save-merged",
        json!({
            "path": "_maps/out/station_merged.dmm",
            "content": valid_tgm,
            "overwrite": true,
            "create_backup": true
        }),
        200,
    );
    let resp2: Value = serde_json::from_slice(&raw2).unwrap();
    assert_eq!(resp2["ok"], true);
    assert!(root.join(".dmrun-cache/map-backups").exists());

    // Malformed DMM content is rejected
    request(
        root,
        "save-merged",
        json!({ "path": "_maps/out/bad.dmm", "content": "not a valid dmm" }),
        400,
    );
}

#[test]
fn stations_discovery_handles_string_and_array_map_files_and_rejects_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let tiny_dmm = "\"a\" = (/turf/open/space, /area/space)\n\n(1,1,1) = {\"\na\n\"}\n";
    for rel in [
        "_maps/map_files/AlphaStation/AlphaStation.dmm",
        "_maps/map_files/MultiDeck/MultiDeck_z1.dmm",
        "_maps/map_files/MultiDeck/MultiDeck_z2.dmm",
        "maps/custom/Outpost.dmm",
    ] {
        let full = root.join(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(&full, tiny_dmm).unwrap();
    }

    // 1. Single-file station JSON
    fs::write(
        root.join("_maps/alpha.json"),
        json!({
            "map_name": "Alpha Station",
            "map_path": "map_files/AlphaStation",
            "map_file": "AlphaStation.dmm"
        })
        .to_string(),
    )
    .unwrap();

    // 2. Multi-Z array station JSON with traits
    fs::write(
        root.join("_maps/multideck.json"),
        json!({
            "map_name": "Multi Deck Station",
            "map_path": "map_files/MultiDeck",
            "map_file": ["MultiDeck_z1.dmm", "MultiDeck_z2.dmm"],
            "traits": [
                { "Name": "Lower Deck", "Up": true },
                { "Name": "Upper Deck", "Down": true }
            ]
        })
        .to_string(),
    )
    .unwrap();

    // 3. maps/*.json discovery
    fs::write(
        root.join("maps/outpost.json"),
        json!({
            "map_name": "Orbital Outpost",
            "map_path": "custom",
            "map_file": "Outpost.dmm"
        })
        .to_string(),
    )
    .unwrap();

    // 4. Malicious path traversal station JSON must be ignored
    fs::write(
        root.join("_maps/evil_traversal.json"),
        json!({
            "map_name": "Evil",
            "map_path": "../../etc",
            "map_file": "passwd"
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        root.join("_maps/evil_file.json"),
        json!({
            "map_name": "Evil File",
            "map_path": "map_files/AlphaStation",
            "map_file": "../../../../etc/passwd.dmm"
        })
        .to_string(),
    )
    .unwrap();
    // Non-station JSON (no map_file) must be ignored
    fs::write(root.join("_maps/unrelated.json"), r#"{"foo":"bar"}"#).unwrap();

    let resp = dispatch_http("GET", "/api/v1/atelier/dmm/stations", "", b"", root).unwrap();
    assert_eq!(resp.status, 200);
    let body: Value = serde_json::from_slice(&resp.body).unwrap();
    let stations = body["stations"].as_array().unwrap();
    assert_eq!(stations.len(), 3);

    assert_eq!(stations[0]["name"], "Alpha Station");
    assert_eq!(stations[0]["json_path"], "_maps/alpha.json");
    assert_eq!(stations[0]["files"], json!(["_maps/map_files/AlphaStation/AlphaStation.dmm"]));
    assert_eq!(stations[0]["z_levels_hint"], 1);

    assert_eq!(stations[1]["name"], "Multi Deck Station");
    assert_eq!(stations[1]["json_path"], "_maps/multideck.json");
    assert_eq!(
        stations[1]["files"],
        json!([
            "_maps/map_files/MultiDeck/MultiDeck_z1.dmm",
            "_maps/map_files/MultiDeck/MultiDeck_z2.dmm"
        ])
    );
    assert_eq!(stations[1]["z_levels_hint"], 2);
    assert_eq!(stations[1]["z_names"], json!(["Lower Deck", "Upper Deck"]));

    assert_eq!(stations[2]["name"], "Orbital Outpost");
    assert_eq!(stations[2]["json_path"], "maps/outpost.json");
    assert_eq!(stations[2]["files"], json!(["maps/custom/Outpost.dmm"]));
}

#[test]
fn merge_and_save_merged_reject_path_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ok_dmm = "\"a\" = (/turf/open/space, /area/space)\n\n(1,1,1) = {\"\na\n\"}\n";
    fs::write(root.join("ok.dmm"), ok_dmm).unwrap();

    // Path traversal in merge `paths`
    request(root, "merge", json!({ "paths": ["../etc/passwd"] }), 403);
    request(root, "merge", json!({ "paths": ["ok.dmm", "../../secret.dmm"] }), 403);
    // Path traversal in `save_as`
    request(
        root,
        "merge",
        json!({ "paths": ["ok.dmm"], "save_as": "../escape.dmm" }),
        403,
    );
    // Path traversal in `save-merged`
    request(
        root,
        "save-merged",
        json!({ "path": "../escape.dmm", "content": ok_dmm }),
        403,
    );
    // Empty or >32 paths rejected
    request(root, "merge", json!({ "paths": [] }), 400);
    let too_many: Vec<&str> = vec!["ok.dmm"; 33];
    request(root, "merge", json!({ "paths": too_many }), 400);
}
