//! Check legacy map values and dynamic placement in both interpreters.
use std::{fs, process::Command};

#[test]
fn named_literal_list_keys_match_dm_and_are_fresh_per_map_instance() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("station.dme"),
        r#"
/area/station
/turf/deck
/obj/fixture
    var/list/labels
    var/list/initial
    New()
        ..()
        initial = list(NO = "GOOD", o2labels = list(inside = 42), Inf = "east", NaN = "west", null = "none")
        var/list/child = labels["o2labels"]
        var/list/check = initial["o2labels"]
        var/key = labels[1]
        var/first = labels[key]
        var/expected = initial[key]
        var/value = child["inside"]
        var/other = check["inside"]
        var/report = "map [x] [key] [first] [expected] [value] [other]"
        for (var/index in 3 to 5)
            var/label = initial[index]
            var/result = labels[label]
            var/direct = initial[label]
            if (result != direct || label != labels[index])
                report += " mismatch"
            report += " [result]"
        world.log << report
        child["inside"] = 7
        labels[key] = "updated"
#include "station.dmm"
"#,
    )
    .unwrap();
    fs::write(root.path().join("station.dmm"),r#""a" = (/obj/fixture{labels = null; labels = list(NO="GOOD", o2labels=list(inside=42), Inf="east", NaN="west", null="none")},/turf/deck,/area/station)
(1,1,1) = {"
aa
"}
"#).unwrap();
    check_world(
        &root,
        &[
            "map 1 NO GOOD GOOD 42 42 east west none",
            "map 2 NO GOOD GOOD 42 42 east west none",
        ],
    );
}

// Deleting a mover from Enter can terminate a stock DM world. Assert
// DMRun's own safety invariants independently of the differential corpus.
#[test]
fn area_probe_stops_after_deletion_and_preserves_outer_blocker_across_sleep() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("station.dme"),
        r#"
/world
    maxx = 4
    maxy = 1
    maxz = 1

var/area/target
var/removed = 0
var/extra = 0
var/probe = 0

/obj/fragile
    New()
        if(loc && loc.loc == target)
            extra++

/obj/solid
    density = 1

/obj/walker
    density = 1
    Bump(atom/a)
        world.log << "bumped [a.type]"

/turf/Enter(atom/movable/m, atom/old)
    if(x == 2 && istype(m, /obj/walker))
        . = ..()
        var/obj/inner = new
        inner.loc = target
        world.log << "inside [inner.x]"
        return .
    if(x >= 3)
        if(istype(m, /obj/fragile))
            removed++
            del(m)
            return 1
        probe++
        sleep(1)
        var/obj/discard = new
        discard = null
    return ..()

/atom/Entered(atom/movable/m, atom/from)
    if(!m || istype(m, /obj/fragile))
        extra++
    return ..()

/world/New()
    target = new
    target.contents += locate(3,1,1)
    target.contents += locate(4,1,1)
    var/turf/start = locate(1,1,1)
    var/obj/fragile/o = new(start)
    o.loc = target
    world.log << "loc [isnull(o)]"
    o = new(start)
    var/moved = o.Move(target)
    world.log << "move [isnull(o)] [moved]"
    o = new(start)
    target.contents += o
    world.log << "contents [isnull(o)]"
    o = new(target)
    world.log << "created [isnull(o)]"
    world.log << "removed [removed] extra [extra]"
    new /obj/solid(locate(2,1,1))
    var/obj/walker/w = new(start)
    var/ok = w.Move(locate(2,1,1))
    world.log << "walk [ok] x [w.x] probes [probe]"
"#,
    )
    .unwrap();
    check_world(
        &root,
        &[
            "loc 1",
            "move 1 0",
            "contents 1",
            "created 1",
            "removed 4 extra 0",
            "inside 3",
            "bumped /obj/solid",
            "walk 0 x 1 probes 1",
        ],
    );
}

#[test]
fn dmm_map_literals_resolve_proc_verb_and_override_proc_paths() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("station.dme"),
        r#"
/area/station
/turf/deck
/datum/a/proc/f()
    return "a"
/datum/a/b/f()
    return "b"
/mob/verb/mv()
    return "mv"
/proc/g()
    return "g1"
/g()
    return "g2"
/obj/map_holder
    var/p1
    var/p2
    var/p3
    var/p4
    var/p5
    New()
        ..()
        var/datum/a/b/B = new
        var/mob/M = new
        world.log << "dmm: [p1]([p1 == /datum/a/proc/f],[call(B, p1)()]) [p2]([p2 == /datum/a/b/f],[call(B, p2)()]) [p3]([p3 == /mob/verb/mv],[call(M, p3)()]) [p4]([p4 == /proc/g],[call(p4)()]) [p5]([p5 == /g],[call(p5)()])"
#include "station.dmm"
"#,
    )
    .unwrap();
    fs::write(
        root.path().join("station.dmm"),
        r#""a" = (/obj/map_holder{p1 = /datum/a/proc/f; p2 = /datum/a/b/f; p3 = /mob/verb/mv; p4 = /proc/g; p5 = /g},/turf/deck,/area/station)
(1,1,1) = {"
a
"}
"#,
    )
    .unwrap();
    check_world(
        &root,
        &["dmm: /datum/a/proc/f(1,a) /datum/a/b/f(1,b) /mob/verb/mv(1,mv) /proc/g(1,g1) /g(1,g2)"],
    );
}

fn check_world(root: &tempfile::TempDir, expected: &[&str]) {
    for mode in ["off", "on"] {
        let mut run = Command::new(env!("CARGO_BIN_EXE_dmrun"));
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("DMRUN_") {
                run.env_remove(key);
            }
        }
        let output = run
            .current_dir(root.path())
            .args([
                "run",
                "station.dme",
                "--no-cache",
                "--fast",
                "--headless",
                "--ticks",
                "5",
            ])
            .env("DMRUN_VM", mode)
            .env("DMRUN_VERIFY_GC", "1")
            .env("DMRUN_VERIFY_GC_FATAL", "1")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&output.stdout);
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success()
                && !err.contains("unsupported literal")
                && !err.contains("runtime error"),
            "{mode} {out} {err}"
        );
        let data = out
            .lines()
            .filter_map(|line| line.strip_prefix("[world.log] "))
            .collect::<Vec<_>>();
        assert_eq!(data, expected, "{mode} {out} {err}");
    }
}
