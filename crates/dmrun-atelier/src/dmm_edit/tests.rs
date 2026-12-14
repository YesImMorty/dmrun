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
        if status == 200 && endpoint == "export" {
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
