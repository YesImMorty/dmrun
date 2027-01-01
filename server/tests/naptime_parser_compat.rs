use dmrun::{run_headless_case, HeadlessConfig};

fn run_both(name: &str, src: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join(format!("{name}.dme"));
    std::fs::write(&dme, src).unwrap();

    let vm_res = run_headless_case(
        &dme,
        &HeadlessConfig {
            vm_enabled: true,
            gc_verify: true,
            max_ticks: 20,
            trusted: true,
            lenient: false,
            ..HeadlessConfig::default()
        },
    )
    .unwrap();
    assert!(
        vm_res.error.is_none(),
        "unexpected VM error for {name}: {:?}",
        vm_res.error
    );

    let ast_res = run_headless_case(
        &dme,
        &HeadlessConfig {
            vm_enabled: false,
            gc_verify: true,
            max_ticks: 20,
            trusted: true,
            lenient: false,
            ..HeadlessConfig::default()
        },
    )
    .unwrap();
    assert!(
        ast_res.error.is_none(),
        "unexpected AST error for {name}: {:?}",
        ast_res.error
    );

    assert_eq!(
        vm_res.world_log, ast_res.world_log,
        "VM vs AST mismatch for {name}"
    );
    vm_res.world_log
}

#[test]
fn catch_lvalue_targets_runtime_vm_and_ast() {
    let log = run_both(
        "catch_lvalues_rt",
        r#"
var/G_ERR = "init"

/datum/node
	var/tag_val = "untouched"
	var/datum/node/child = null
	var/list/slots = list("s1", "s2")
	var/static/S_ERR = "s_init"

	proc/catch_into_member()
		try
			throw "member_boom"
		catch(tag_val)

/proc/catch_into_dot()
	. = "none"
	try
		throw "dot_boom"
	catch(.)

/world/New()
	var/datum/node/ca = new
	ca.child = new
	var/datum/node/sibling = new
	var/list/L = list("a", "b")

	// Empty-body field & nested field catch targets (naptime tests/flow.dm pattern).
	try
		throw "err_a"
	catch(ca.tag_val)

	try
		throw "err_child"
	catch(ca.child.tag_val)

	// Indexed list targets (empty body + body reading assigned value).
	try
		throw "err_list1"
	catch(L[1])

	var/seen_in_body = ""
	try
		throw "err_list2"
	catch(L[2])
		seen_in_body = "body:[L[2]]"

	try
		throw "err_member_list"
	catch(ca.slots[2])

	// Existing local variable (persists after try/catch).
	var/existing = "before"
	try
		throw "err_local"
	catch(existing)

	// Member var inside datum proc, global var, static var, dot, pointer deref.
	var/datum/node/self_node = new
	self_node.catch_into_member()

	try
		throw "err_global"
	catch(::G_ERR)

	try
		throw "err_static"
	catch(/datum/node::S_ERR)

	var/ptr_target = "p0"
	var/ptr = &ptr_target
	try
		throw "err_ptr"
	catch(*ptr)

	// Runtime exception object caught into an lvalue field.
	var/datum/node/rt_holder = new
	try
		var/bad = 1 / 0
		world.log << "unreachable=[bad]"
	catch(rt_holder.tag_val)

	// Nested try/catch with lvalue targets (no synthetic catch variable collision).
	var/datum/node/n1 = new
	var/datum/node/n2 = new
	var/datum/node/n3 = new
	try
		try
			throw "nested_inner"
		catch(n1.tag_val)
			throw "nested_outer:[n1.tag_val]"
	catch(n2.tag_val)
		try
			throw "nested_in_catch:[n2.tag_val]"
		catch(n3.tag_val)

	world.log << "fields=[ca.tag_val]|[ca.child.tag_val]|[sibling.tag_val]"
	world.log << "lists=[L[1]]|[L[2]]|[seen_in_body]|[ca.slots[1]]|[ca.slots[2]]"
	world.log << "scopes=[existing]|[self_node.tag_val]|[G_ERR]|[/datum/node::S_ERR]|[catch_into_dot()]|[ptr_target]"
	world.log << "rt_ex=[istype(rt_holder.tag_val, /exception)]|[rt_holder.tag_val:name]"
	world.log << "nested=[n1.tag_val]|[n2.tag_val]|[n3.tag_val]"
	del(world)
"#,
    );

    assert_eq!(
        log,
        vec![
            "fields=err_a|err_child|untouched",
            "lists=err_list1|err_list2|body:err_list2|s1|err_member_list",
            "scopes=err_local|member_boom|err_global|err_static|dot_boom|err_ptr",
            "rt_ex=1|Division by zero",
            "nested=nested_inner|nested_outer:nested_inner|nested_in_catch:nested_outer:nested_inner",
        ]
    );
}

#[test]
fn repeated_var_and_dot_declaration_paths_runtime_vm_and_ast() {
    let log = run_both(
        "repeated_var_paths_rt",
        r#"
var/foo/bar/var/const/w6a_rep_x = 5
var/./var/const/w6a_rep_y = 10
var/const/w6a_rep_z = 15
var/const/w6a_folded_sum = w6a_rep_x + w6a_rep_y + w6a_rep_z

/var/foo/bar/var/const/slash_x = 20
/var/./var/const/slash_y = 25
var/const/const/cc = 30
var/const/var/cv = 35
var/var/const/vc = 40

/datum/box
	var/foo/bar/var/const/dx = 45
	var/./var/const/dy = 50
	var/err_msg = null

/datum/box/var/foo/bar/var/const/qx = 55
/datum/box/var/./var/const/qy = 60

/proc/w6a_test_repeated_const_path_values()
	return "[w6a_rep_x]|[w6a_rep_y]|[w6a_rep_z]|[w6a_folded_sum]"

/proc/check_locals()
	var/foo/bar/var/const/lx = 65
	var/./var/const/ly = 70
	var/foo/bar/var/obj/lobj = new
	return "[lx]|[ly]|[istype(lobj, /obj)]"

/world/New()
	var/datum/box/B = new
	// Verify const enforcement on repeated-var global, combining Gap 1 & Gap 2.
	try
		w6a_rep_x = 999
	catch(B.err_msg)
	world.log << "w6a=[w6a_test_repeated_const_path_values()]"
	world.log << "globals=[slash_x]|[slash_y]|[cc]|[cv]|[vc]"
	world.log << "datum=[B.dx]|[B.dy]|[B.qx]|[B.qy]"
	world.log << "locals=[check_locals()]"
	world.log << "const_guard=[istype(B.err_msg, /exception)]|[w6a_rep_x]"
	del(world)
"#,
    );

    assert_eq!(
        log,
        vec![
            "w6a=5|10|15|30",
            "globals=20|25|30|35|40",
            "datum=45|50|55|60",
            "locals=65|70|1",
            "const_guard=1|5",
        ]
    );
}
