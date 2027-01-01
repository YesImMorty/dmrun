use dmrun::{run_headless_case, HeadlessConfig};

fn run_both(name: &str, src: &str, extra_files: &[(&str, &[u8])]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    for (rel, bytes) in extra_files {
        let path = dir.path().join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }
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
        "unexpected VM error: {:?}",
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
        "unexpected AST error: {:?}",
        ast_res.error
    );

    assert_eq!(
        vm_res.world_log, ast_res.world_log,
        "VM vs AST mismatch for {name}"
    );
    vm_res.world_log
}

#[test]
fn byond_516_1694_version_rgb_and_icon_size_including_gif() {
    // Minimal valid 2x3 PNG (1-state icon) and minimal valid 48x19 GIF89a header.
    let png_bytes = dmrun_dmi::encode_dmi(&dmrun_dmi::Icon {
        w: 48,
        h: 24,
        states: vec![("".into(), dmrun_dmi::Sprite::empty(48, 24))],
    })
    .unwrap();
    let mut gif_bytes = Vec::new();
    gif_bytes.extend_from_slice(b"GIF89a");
    gif_bytes.extend_from_slice(&64u16.to_le_bytes()); // width = 64
    gif_bytes.extend_from_slice(&19u16.to_le_bytes()); // height = 19
    gif_bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x3b]);

    let log = run_both(
        "version_rgb_icon",
        r#"
var/const/CONST_RGB_NULL = rgb(255, 16, 32, null)
var/const/CONST_RGB_NAMED_NULL = rgb(255, 16, 32, alpha = null)
var/const/CONST_RGB_ZERO = rgb(255, 16, 32, 0)

/world/New()
	world.log << "build=[DM_VERSION].[DM_BUILD] world=[world.byond_version].[world.byond_build]"
	var/n = null
	world.log << "const=[CONST_RGB_NULL]|[CONST_RGB_NAMED_NULL]|[CONST_RGB_ZERO]"
	world.log << "rt=[rgb(255, 16, 32, null)]|[rgb(255, 16, 32, n)]|[rgb(255, 16, 32, alpha = null)]|[rgb(255, 16, 32, a = n)]|[rgb(255, 16, 32, 0)]"

	var/icon/I = new('rect.dmi')
	var/vector/sz = I.Size()
	world.log << "dmi=[istype(sz, /vector)] [sz.x]x[sz.y] len=[sz.len]"
	I.Scale(12, 34)
	var/vector/sz2 = I.Size()
	world.log << "scaled=[sz2.x]x[sz2.y]"

	var/icon/blank = new /icon()
	var/vector/bsz = blank.Size()
	world.log << "blank=[istype(bsz, /vector)] [bsz.x]x[bsz.y]"

	var/icon/G = new('banner.gif')
	var/vector/gsz = G.Size()
	world.log << "gif=[G.Width()]x[G.Height()] vec=[gsz.x]x[gsz.y]"
	del(world)
"#,
        &[("rect.dmi", &png_bytes), ("banner.gif", &gif_bytes)],
    );

    assert_eq!(
        log,
        vec![
            "build=516.1694 world=516.1694",
            "const=#ff1020|#ff1020|#ff102000",
            "rt=#ff1020|#ff1020|#ff1020|#ff1020|#ff102000",
            "dmi=1 48x24 len=2",
            "scaled=12x34",
            "blank=1 0x0",
            "gif=64x19 vec=64x19",
        ]
    );
}

#[test]
fn byond_516_1693_filter_numeric_index_replaces_duplicate_name() {
    let log = run_both(
        "filter_num_idx",
        r#"
/proc/dump_filters(obj/O)
	var/list/parts = list()
	for(var/i in 1 to O.filters.len)
		var/F = O.filters[i]
		parts += "[F:name]=[F:size]"
	return parts.Join(",")

/world/New()
	var/obj/O = new
	O.filters = list(
		filter(type = "blur", name = "a", size = 1),
		filter(type = "blur", name = "b", size = 2),
		filter(type = "blur", name = "c", size = 3),
	)
	// Replace index 3 ("c") with a new filter named "a" (old "a" is BEFORE pos=3).
	O.filters[3] = filter(type = "blur", name = "a", size = 30)
	world.log << "after_hi=[O.filters.len]|[dump_filters(O)]"

	// Replace index 1 ("b") with a new filter named "a" (old "a" is AFTER pos=1).
	O.filters[1] = filter(type = "blur", name = "a", size = 10)
	world.log << "after_lo=[O.filters.len]|[dump_filters(O)]"

	// Replace index 1 ("a") with another "a" (preserves handle).
	var/h = O.filters["a"]
	O.filters[1] = filter(type = "blur", name = "a", size = 77)
	world.log << "same_handle=[h:size]|[O.filters.len]|[dump_filters(O)]"
	del(world)
"#,
        &[],
    );

    assert_eq!(
        log,
        vec![
            "after_hi=2|b=2,a=30",
            "after_lo=1|a=10",
            "same_handle=77|1|a=77",
        ]
    );
}

#[test]
fn byond_516_1690_1691_operators_exceptions_shift_assign_and_incdec() {
    let log = run_both(
        "operators_516_1690",
        r#"
#pragma push
#pragma optimize ** off
#pragma optimize ** on
#pragma optimize **
#pragma pop

/datum/box
	var/v = 0
	New(n)
		v = n
	proc/operator<<=(x)
		if(x == 99)
			return new /datum/box(777)
		if(x == -1)
			CRASH("lshift boom")
		v <<= x
	proc/operator>>=(x)
		if(x == 99)
			return new /datum/box(888)
		v >>= x
	proc/operator++(post)
		if(v >= 10)
			return new /datum/box(v + 1)
		v += 1
	proc/operator--(post)
		if(v <= 5)
			return new /datum/box(v - 1)
		v -= 1
	proc/operator+(x)
		throw EXCEPTION("plus err [x]")
	proc/operator[](k)
		CRASH("idx err [k]")
	proc/operator""()
		. = "B([v])"
		CRASH("text suppressed")

/world/New()
	var/datum/box/m = new(4)
	var/r1 = (m <<= 1)
	world.log << "lsh_default=[m.v] same=[m == r1]"
	var/r2 = (m <<= 99)
	world.log << "lsh_replace=[m.v] r=[r2:v] same=[m == r2]"
	var/r3 = (m >>= 99)
	world.log << "rsh_replace=[m.v] r=[r3:v] same=[m == r3]"

	// Statement-only ++ / -- on overloaded objects (including hot loop & new-object return)
	var/datum/box/c = new(10)
	for(var/i in 1 to 150)
		c++
		++c
	c--
	--c
	world.log << "incdec=[c.v] isbox=[istype(c, /datum/box)]"

	// Exception propagation for operator overloads (except operator"")
	var/datum/box/ebox = new(1)
	try
		var/tmp1 = ebox + 42
		world.log << "bad1=[tmp1]"
	catch(var/exception/e)
		world.log << "caught_plus=[e.name]"
	try
		ebox <<= -1
		world.log << "bad2"
	catch(var/exception/e)
		world.log << "caught_lsh=[e.name]"
	try
		var/tmp2 = ebox["k"]
		world.log << "bad3=[tmp2]"
	catch(var/exception/e)
		world.log << "caught_idx=[e.name]"
	world.log << "text_ok=[ebox]"
	del(world)
"#,
        &[],
    );

    assert_eq!(
        log,
        vec![
            "lsh_default=8 same=1",
            "lsh_replace=777 r=777 same=1",
            "rsh_replace=888 r=888 same=1",
            "incdec=308 isbox=1",
            "caught_plus=plus err 42",
            "caught_lsh=lshift boom",
            "caught_idx=idx err k",
            "text_ok=B(1)",
        ]
    );
}

#[test]
fn byond_516_1690_to_1693_safenav_lhs_pointers_div_loops_try_json_and_del() {
    let log = run_both(
        "lang_and_runtime_fixes",
        r#"
var/G = 50
var/GLOBAL_DIV = G/10
var/side_hits = 0

/proc/bump(val)
	side_hits++
	return val

/proc/div_default(x = G/10)
	return x

/datum/leaf
	var/x = 1
	var/list/arr = list(10, 20)

/datum/holder
	var/datum/leaf/child
	var/ptr
	proc/get_leaf()
		return child

/datum/ring
	var/datum/ring/other
	Del()
		other = null
		..()
		world.log << "must_not_run_after_del_parent"

/world/New()
	// 1. Division vs path in global var and proc default arg
	world.log << "div=[GLOBAL_DIV]|[div_default()]|[div_default(7)]"

	// 2. Null-conditional LHS chains & pointers
	var/datum/holder/nil_h = null
	var/datum/holder/h = new
	h.child = new /datum/leaf
	nil_h?.get_leaf().x = bump(99)
	nil_h?.get_leaf().arr[1] = bump(88)
	nil_h?.child.x ||= bump(77)
	nil_h?.child.x &&= bump(66)
	world.log << "nil_hits=[side_hits]"

	h?.get_leaf().x = bump(42)
	h?.get_leaf().arr[1] = bump(55)
	world.log << "set_ok=[h.child.x]|[h.child.arr[1]]|hits=[side_hits]"

	var/target = 5
	h.ptr = &target
	*nil_h?.ptr = bump(100)
	*h?.ptr = 99
	world.log << "ptr=[target]|hits=[side_hits]"

	// Non-null receiver whose method returns null still raises on non-safe `.x`
	h.child = null
	var/errored = 0
	try
		h?.get_leaf().x = 123
	catch(var/exception/e)
		errored = 1
	world.log << "non_safe_tail_err=[errored]"

	// 3. Labeled while() / do-while() nested inside for() with continue label
	var/w_sum = 0
	for(var/i in 1 to 2)
		var/j = 0
		wloop:
			while(j < 4)
				j++
				if(j == 2)
					continue wloop
				w_sum += j
		var/k = 0
		dloop:
			do
				k++
				if(k == 2)
					continue dloop
				w_sum += k * 10
			while(k < 3)
	world.log << "labeled=[w_sum]"

	// 4. for(in list) inside try nested inside outer for(in list)
	var/list/outer_res = list()
	for(var/a in list("A", "B", "C"))
		try
			for(var/b in list(1, 2, 3))
				if(a == "B" && b == 2)
					CRASH("inner boom")
				outer_res += "[a][b]"
		catch(var/exception/e)
			outer_res += "CATCH([a])"
	world.log << "nested_try_for=[outer_res.Join(",")]"

	// 5. json_encode() ASCII 1..31 control characters
	var/ctrl = ""
	for(var/code in 1 to 31)
		ctrl += ascii2text(code)
	var/enc = json_encode(ctrl)
	var/dec = json_decode(enc)
	world.log << "json_ctrl_roundtrip=[dec == ctrl] has_u0001=[findtext(enc, "\\u0001") > 0] has_u001f=[findtext(enc, "\\u001f") > 0]"

	// 6. Circular-reference Del()
	var/datum/ring/r1 = new
	var/datum/ring/r2 = new
	r1.other = r2
	r2.other = r1
	del(r1)
	del(r2)
	world.log << "del_ring=[isnull(r1)],[isnull(r2)]"
	del(world)
"#,
        &[],
    );

    assert_eq!(
        log,
        vec![
            "div=5|5|7",
            "nil_hits=0",
            "set_ok=42|55|hits=2",
            "ptr=99|hits=2",
            "non_safe_tail_err=1",
            "labeled=96",
            "nested_try_for=A1,A2,A3,B1,CATCH(B),C1,C2,C3",
            "json_ctrl_roundtrip=1 has_u0001=1 has_u001f=1",
            "del_ring=1,1",
        ]
    );
}
