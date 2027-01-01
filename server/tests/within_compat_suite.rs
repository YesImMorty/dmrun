//! Benchmark workload verification and BYOND 516 / naptime-inspired VM compatibility suite.

use std::path::{Path, PathBuf};
use std::process::Command;

use dmrun::{parse_headless_world, run_parsed_headless_case, HeadlessConfig};

fn bench_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("server/ has workspace parent")
        .join("examples")
        .join("bench")
}

fn isolated_dmrun(cwd: &Path, cache_dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dmrun"));
    cmd.current_dir(cwd);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("DMRUN_") {
            cmd.env_remove(key);
        }
    }
    cmd.env("DMRUN_CACHE_DIR", cache_dir);
    cmd
}

fn run_vm_and_ast(name: &str, src: &str, max_ticks: u64) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join(format!("{name}.dme"));
    std::fs::write(&dme, src).unwrap();

    let parsed = parse_headless_world(&dme, false, &[]).expect("fixture should parse cleanly");

    let vm_res = run_parsed_headless_case(
        &parsed,
        &HeadlessConfig {
            vm_enabled: true,
            gc_verify: true,
            max_ticks,
            trusted: true,
            lenient: false,
        },
    )
    .unwrap();
    assert!(
        vm_res.error.is_none() && vm_res.exit_code == 0,
        "unexpected VM error for {name}: exit={} err={:?} log={:?}",
        vm_res.exit_code,
        vm_res.error,
        vm_res.world_log
    );

    let ast_res = run_parsed_headless_case(
        &parsed,
        &HeadlessConfig {
            vm_enabled: false,
            gc_verify: true,
            max_ticks,
            trusted: true,
            lenient: false,
        },
    )
    .unwrap();
    assert!(
        ast_res.error.is_none() && ast_res.exit_code == 0,
        "unexpected AST error for {name}: exit={} err={:?} log={:?}",
        ast_res.exit_code,
        ast_res.error,
        ast_res.world_log
    );

    assert_eq!(
        vm_res.world_log, ast_res.world_log,
        "VM vs AST mismatch for {name}"
    );
    vm_res.world_log
}

#[test]
fn bench_workloads_parse_and_run_cleanly_in_jit_and_no_jit_modes() {
    let dir = bench_dir();
    let scratch = tempfile::tempdir().unwrap();
    let cache_dir = scratch.path().join("dmrun-cache");
    std::fs::create_dir_all(&cache_dir).unwrap();

    let cases: [(&str, &str); 6] = [
        ("bench.dme", "total=2999998 n=1000000 len=10000 s=1000"),
        ("arithmetic.dme", "RESULT=838"),
        ("calls.dme", "RESULT=58217 val=5620"),
        ("lists.dme", "RESULT=252"),
        ("assoc_lists.dme", "RESULT=90411 slen=0 rlen=0"),
        ("mass_del.dme", "RESULT=50136 deleted=4000 survivors=1000"),
    ];

    for (filename, expected) in cases {
        let dme = dir.join(filename);
        assert!(dme.is_file(), "missing benchmark file {}", dme.display());

        // Verify clean parse via in-process headless parser (zero parse errors).
        parse_headless_world(&dme, false, &[])
            .unwrap_or_else(|e| panic!("failed to parse {filename}: {e:#}"));

        // Execute headless CLI binary in both DMRUN_JIT=1 and DMRUN_JIT=0 modes.
        for (idx, jit) in ["1", "0"].iter().enumerate() {
            let output = isolated_dmrun(scratch.path(), &cache_dir)
                .args([
                    "run",
                    dme.to_str().unwrap(),
                    "--headless",
                    "--fast",
                    "--warm-next-round",
                    "off",
                ])
                .env("DMRUN_VM", "1")
                .env("DMRUN_JIT", jit)
                .output()
                .unwrap();

            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success(),
                "{filename} (DMRUN_JIT={jit}) failed: status={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                output.status
            );

            let combined = format!("{stdout}\n{stderr}");
            for forbidden in [
                "runtime error:",
                "runtime error at",
                "vm defect",
                "VM defect",
                "[dmrun] internal error",
                "panicked at",
            ] {
                assert!(
                    !combined.contains(forbidden),
                    "{filename} (DMRUN_JIT={jit}) emitted forbidden diagnostic `{forbidden}`:\n{combined}"
                );
            }

            let world_lines: Vec<&str> = stdout
                .lines()
                .filter_map(|line| line.strip_prefix("[world.log] "))
                .collect();
            assert!(
                world_lines.iter().any(|line| *line == expected),
                "{filename} (DMRUN_JIT={jit}) expected `{expected}`, got {world_lines:?}"
            );

            // Second run of the same file must hit the parse cache stored by the first run.
            if idx == 1 {
                assert!(
                    stderr.contains("[cache] hit"),
                    "{filename} (DMRUN_JIT={jit}) expected `[cache] hit` on second run:\n{stderr}"
                );
            }
        }
    }
}

#[test]
fn compat_list_mutation_during_iteration() {
    let log = run_vm_and_ast(
        "list_mut_iter",
        r#"
/world/New()
	// 1. Append during iteration (iterates snapshot, list retains appended elements).
	var/list/L1 = list(1, 2, 3)
	var/list/seen1 = list()
	for(var/x in L1)
		seen1 += x
		if(x == 2)
			L1 += 99
	world.log << "append_seen=[seen1.Join(",")] final=[L1.Join(",")]"

	// 2. Remove current and later elements during iteration.
	var/list/L2 = list("a", "b", "c", "d")
	var/list/seen2 = list()
	for(var/k in L2)
		seen2 += k
		if(k == "b")
			L2 -= "b"
			L2 -= "d"
	world.log << "remove_seen=[seen2.Join(",")] final=[L2.Join(",")]"

	// 3. Cut() entire list mid-iteration (snapshot finishes cleanly without OOB).
	var/list/L3 = list(10, 20, 30)
	var/sum3 = 0
	for(var/n in L3)
		sum3 += n
		if(n == 10)
			L3.Cut()
	world.log << "cut_sum=[sum3] final_len=[L3.len]"
	del(world)
"#,
        10,
    );

    assert_eq!(
        log,
        vec![
            "append_seen=1,2,3 final=1,2,3,99",
            "remove_seen=a,b,c,d final=a,c",
            "cut_sum=60 final_len=0",
        ]
    );
}

#[test]
fn compat_del_during_iteration_and_survivor_semantics() {
    let log = run_vm_and_ast(
        "del_during_iter",
        r#"
/datum/item
	var/id = 0
	var/datum/item/peer
	New(n)
		id = n

/world/New()
	var/datum/item/n1 = new(1)
	var/datum/item/n2 = new(2)
	var/datum/item/n3 = new(3)
	var/datum/item/n4 = new(4)
	n1.peer = n3
	n2.peer = n1
	n3.peer = n2
	n4.peer = n3

	var/list/L = list(n1, n2, n3, n4)
	var/list/assoc_vals = list("k1" = n1, "k2" = n2, "k3" = n3, "k4" = n4)

	// 1. Typed for-in over L deleting the current element on odd IDs:
	//    every element is visited, deleted items clear cross-refs, survivors stay valid.
	//    (Note: deleting a *future* element inside typed `for(var/T/x in L)` currently
	//    diverges between VM pre-filtered IterState::List and AST per-step istype.)
	var/list/visited_typed = list()
	for(var/datum/item/cur in L)
		visited_typed += "[cur.id]"
		if(cur.id == 1 || cur.id == 3)
			del(cur)
	world.log << "typed=[visited_typed.Join(",")]"

	// 2. Untyped for-in over L sees nulls in deleted slots and live survivors with cleared peers.
	var/list/slots = list()
	for(var/v in L)
		if(isnull(v))
			slots += "null"
		else
			var/datum/item/it = v
			slots += "[it.id]:peer_null=[isnull(it.peer)]"
	world.log << "slots=[slots.Join(",")]"

	// 3. Untyped for-in deleting a future element mid-loop yields null on that future slot.
	var/datum/item/a = new(10)
	var/datum/item/b = new(20)
	var/datum/item/c = new(30)
	var/list/U = list(a, b, c)
	var/list/u_seen = list()
	for(var/v in U)
		if(isnull(v))
			u_seen += "null"
		else
			var/datum/item/it = v
			u_seen += "[it.id]"
			if(it.id == 10)
				del(b)
	world.log << "untyped_future_del=[u_seen.Join(",")]"

	// 4. Implicit typed datum loop skips a future datum deleted mid-iteration.
	var/list/datum_seen = list()
	for(var/datum/item/d)
		datum_seen += "[d.id]"
		if(d.id == 2)
			del(c)
	world.log << "datum_loop_has_c=[("30" in datum_seen)] has_2=[("2" in datum_seen)] has_4=[("4" in datum_seen)]"

	// 5. Assoc values referencing deleted datums are nulled; survivor values remain intact.
	world.log << "assoc=[isnull(assoc_vals["k1"])],[assoc_vals["k2"]:id],[isnull(assoc_vals["k3"])],[assoc_vals["k4"]:id]"
	del(n2)
	del(n4)
	del(a)
	world.log << "after_cleanup=[isnull(L[2])],[isnull(L[4])]"
	del(world)
"#,
        10,
    );

    assert_eq!(
        log,
        vec![
            "typed=1,2,3,4",
            "slots=null,2:peer_null=1,null,4:peer_null=1",
            "untyped_future_del=10,null,30",
            "datum_loop_has_c=0 has_2=1 has_4=1",
            "assoc=1,2,1,4",
            "after_cleanup=1,1",
        ]
    );
}

#[test]
fn compat_assoc_list_zero_neg_zero_and_ref_keys() {
    let log = run_vm_and_ast(
        "assoc_zero_and_refs",
        r#"
/datum/key_obj
	var/label = ""
	New(s)
		label = s

/world/New()
	var/pz = 0.0
	var/nz = -0.0

	// 1. /alist treats 0.0 and -0.0 as the exact same associative key.
	var/alist/A = alist()
	A[pz] = "pos"
	A[nz] = "neg"
	world.log << "alist_zero=len:[A.len]|pz:[A[pz]]|nz:[A[nz]]|eq:[pz == nz]"

	// 2. /list membership, Find, and removal treat 0.0 and -0.0 equivalently.
	var/list/L = list(pz, 1)
	var/in_nz = (nz in L)
	var/find_nz = L.Find(nz)
	L -= nz
	world.log << "list_zero=in:[in_nz]|find:[find_nz]|after_len:[L.len]|rem:[L[1]]"

	// 3. Datum ref keys in /list and /alist, including deletion cleanup.
	var/datum/key_obj/k1 = new("alpha")
	var/datum/key_obj/k2 = new("beta")
	var/list/rmap = list()
	rmap[k1] = 100
	rmap[k2] = 200
	rmap[k1] = 150

	var/alist/amap = alist()
	amap[k1] = "A1"
	amap[k2] = "B2"
	world.log << "refs_before=r1:[rmap[k1]]|r2:[rmap[k2]]|a1:[amap[k1]]|a2:[amap[k2]]|alen:[amap.len]"

	del(k1)
	world.log << "refs_after_del=alen:[amap.len]|a2:[amap[k2]]|r2:[rmap[k2]]|k1_null:[isnull(k1)]"
	del(k2)
	world.log << "refs_empty=alen:[amap.len]"
	del(world)
"#,
        10,
    );

    assert_eq!(
        log,
        vec![
            "alist_zero=len:1|pz:neg|nz:neg|eq:1",
            "list_zero=in:1|find:1|after_len:1|rem:1",
            "refs_before=r1:150|r2:200|a1:A1|a2:B2|alen:2",
            "refs_after_del=alen:1|a2:B2|r2:200|k1_null:1",
            "refs_empty=alen:0",
        ]
    );
}

#[test]
fn compat_sleep_zero_and_spawn_zero_scheduling_order() {
    let log = run_vm_and_ast(
        "sleep_zero_order",
        r#"
/world
	tick_lag = 1

/world/New()
	var/t0 = world.time
	world.log << "start dt=[world.time - t0]"
	spawn(1)
		world.log << "delayed1 dt=[world.time - t0]"
	spawn(0)
		world.log << "s0_a dt=[world.time - t0]"
		spawn(0)
			world.log << "s0_nested dt=[world.time - t0]"
	spawn(0)
		world.log << "s0_b dt=[world.time - t0]"
	sleep(0)
	world.log << "after_sleep0 dt=[world.time - t0]"
	sleep(1)
	world.log << "after_sleep1 dt=[world.time - t0]"
	del(world)
"#,
        20,
    );

    assert_eq!(
        log,
        vec![
            "start dt=0",
            "s0_a dt=0",
            "s0_b dt=0",
            "after_sleep0 dt=0",
            "s0_nested dt=0",
            "delayed1 dt=1",
            "after_sleep1 dt=1",
        ]
    );
}

#[test]
fn compat_try_catch_vs_world_error_dispatch() {
    let log = run_vm_and_ast(
        "try_catch_vs_world_error",
        r#"
var/world_error_hits = 0

/world/Error(exception/e)
	world_error_hits++
	world.log << "world_error#[world_error_hits]=[e.name]"

/proc/boom_crash(msg)
	CRASH(msg)

/proc/boom_null_deref()
	var/datum/d = null
	return d.type

/proc/rethrow_helper(msg)
	try
		boom_crash(msg)
	catch(var/exception/e)
		world.log << "inner_rethrow=[e.name]"
		throw e

/world/New()
	// 1. Caught CRASH and caught null-deref must NOT dispatch to world/Error.
	try
		boom_crash("caught_crash")
	catch(var/exception/e)
		world.log << "caught1=[e.name]"

	try
		boom_null_deref()
	catch(var/exception/e)
		world.log << "caught2_ok=[istype(e, /exception)]"

	// 2. Rethrown exception caught by an outer try must NOT dispatch to world/Error.
	try
		rethrow_helper("rethrow_caught")
	catch(var/exception/e)
		world.log << "outer_caught=[e.name]"

	world.log << "after_caught_hits=[world_error_hits]"

	// 3. Uncaught CRASH and uncaught runtime error DO dispatch to world/Error.
	boom_crash("uncaught_crash")
	boom_null_deref()
	rethrow_helper("rethrow_uncaught")

	world.log << "final_hits=[world_error_hits]"
	del(world)
"#,
        10,
    );

    assert_eq!(log[0], "caught1=caught_crash");
    assert_eq!(log[1], "caught2_ok=1");
    assert_eq!(log[2], "inner_rethrow=rethrow_caught");
    assert_eq!(log[3], "outer_caught=rethrow_caught");
    assert_eq!(log[4], "after_caught_hits=0");
    assert_eq!(log[5], "world_error#1=uncaught_crash");
    assert!(
        log[6].starts_with("world_error#2="),
        "expected world_error#2 for null deref, got {:?}",
        log
    );
    assert_eq!(log[7], "inner_rethrow=rethrow_uncaught");
    assert_eq!(log[8], "world_error#3=rethrow_uncaught");
    assert_eq!(log[9], "final_hits=3");
}
