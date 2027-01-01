use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use dm::ast::{AssignOp, Expression, Follow, Statement, Term};
use dm::constants::Constant;
use dm::indents::IndentProcessor;
use dm::objtree::ObjectTree;
use dm::parser::Parser;
use dm::preprocessor::Preprocessor;
use dm::{Context, Severity};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "dmrun_naptime_compat_{}_{}_{}",
        std::process::id(),
        id,
        label
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn compile_source(label: &str, source: &str) -> (Context, ObjectTree) {
    let dir = temp_dir(label);
    let main = dir.join("main.dme");
    fs::write(&main, source).unwrap();
    let ctx = Context::default();
    let mut pp = Preprocessor::new(&ctx, main).unwrap();
    let tree = Parser::new(&ctx, IndentProcessor::new(&ctx, pp.by_ref())).parse_object_tree();
    let _ = fs::remove_dir_all(&dir);
    (ctx, tree)
}

fn error_count(ctx: &Context) -> usize {
    ctx.errors()
        .iter()
        .filter(|e| e.severity() == Severity::Error)
        .count()
}

#[test]
fn catch_lvalue_targets_and_declarations() {
    let source = r#"
var/g_err = null

/datum/holder
	var/tag_val = null
	var/datum/holder/child = null
	var/list/items = list(null, null)
	var/static/s_err = null

/proc/catch_lvalues(datum/holder/ca, list/L, ptr)
	var/existing_local = null
	try
		throw "err_a"
	catch(ca.tag_val)

	try
		throw "err_child"
	catch(ca.child.tag_val)

	try
		throw "err_idx"
	catch(L[1])

	try
		throw "err_chain_idx"
	catch(ca.items[1])
		ca.tag_val = "after"

	try
		throw "err_colon"
	catch(ca:tag_val)

	try
		throw "err_safe"
	catch(ca?.tag_val)

	try
		throw "err_deref"
	catch(*ptr)

	try
		throw "err_global"
	catch(::g_err)

	try
		throw "err_static"
	catch(/datum/holder::s_err)

	try
		throw "err_dot"
	catch(.)

	try
		throw "err_paren"
	catch((ca.tag_val))

	try
		throw "err_existing"
	catch(existing_local)

	try
		try
			throw "inner_try"
		catch(ca.tag_val)
			throw "rethrow"
	catch(ca.child.tag_val)
		try
			throw "inner_catch"
		catch(L[2])

	return ca

/proc/catch_standard_forms()
	try
		throw "a"
	catch(var/e)
		return e
	try
		throw "b"
	catch(var/exception/ex)
		return ex
	try
		throw "c"
	catch(exception/ex2)
		return ex2
	try
		throw "d"
	catch(var/e1, var/e2)
		return e1
	try
		throw "e"
	catch()
		return 1
	try
		throw "f"
	catch
		return 2
"#;

    let (ctx, tree) = compile_source("catch_lvalues", source);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    // Compiled image roundtrip must stay bit-for-bit deterministic before hydration.
    let img1 = tree.compiled_image().unwrap();
    let restored = ObjectTree::from_compiled_image(&img1).unwrap();
    let img2 = restored.compiled_image().unwrap();
    assert_eq!(img1, img2);

    let proc_lv = restored.root().get_proc("catch_lvalues").unwrap();
    let stmts = proc_lv.code.as_ref().unwrap();

    // Statement 1: empty-body `catch(ca.tag_val)` desugars into synth catch param + prepended assignment.
    let Statement::TryCatch {
        catch_params,
        catch_block,
        ..
    } = &stmts[1].elem
    else {
        panic!("expected TryCatch at stmts[1], got {:?}", stmts[1].elem);
    };
    assert_eq!(catch_params.len(), 1);
    let synth1 = catch_params[0].last().unwrap().clone();
    assert!(synth1.starts_with("__dmrun_catch_"), "unexpected synth: {synth1}");
    assert_eq!(catch_block.len(), 1, "empty catch body should contain prepended assignment");
    match &catch_block[0].elem {
        Statement::Expr(expr) => match &**expr {
            Expression::AssignOp {
                op: AssignOp::Assign,
                lhs,
                rhs,
            } => {
                assert!(matches!(
                    lhs.as_ref(),
                    Expression::Base { follow, .. }
                        if follow.len() == 1 && matches!(follow[0].elem, Follow::Field(_, ref f) if f == "tag_val")
                ));
                assert!(matches!(rhs.as_term(), Some(Term::Ident(id)) if id.as_str() == synth1));
            }
            other => panic!("expected assignment expr, got {other:?}"),
        },
        other => panic!("expected Statement::Expr, got {other:?}"),
    }

    // Statement 2: `catch(ca.child.tag_val)` gets a distinct synth param.
    let Statement::TryCatch {
        catch_params: cp2,
        catch_block: cb2,
        ..
    } = &stmts[2].elem
    else {
        panic!("expected TryCatch at stmts[2]");
    };
    let synth2 = cp2[0].last().unwrap().clone();
    assert_ne!(synth1, synth2, "consecutive catches must not collide");
    assert_eq!(cb2.len(), 1);

    // Statement 4: `catch(ca.items[1])` with a body prepends assignment BEFORE body statement.
    let Statement::TryCatch {
        catch_block: cb4, ..
    } = &stmts[4].elem
    else {
        panic!("expected TryCatch at stmts[4]");
    };
    assert_eq!(cb4.len(), 2);

    // Nested try/catch (stmts[13]): inner try's catch, outer catch, and catch-inside-catch all have unique synths.
    let Statement::TryCatch {
        try_block: outer_try,
        catch_params: outer_cp,
        catch_block: outer_cb,
    } = &stmts[13].elem
    else {
        panic!("expected nested TryCatch at stmts[13]");
    };
    let Statement::TryCatch {
        catch_params: inner_try_cp,
        ..
    } = &outer_try[0].elem
    else {
        panic!("expected inner TryCatch in try_block");
    };
    let Statement::TryCatch {
        catch_params: inner_catch_cp,
        ..
    } = &outer_cb[1].elem
    else {
        panic!("expected inner TryCatch in catch_block, got {:?}", outer_cb);
    };
    let s_inner_try = inner_try_cp[0].last().unwrap();
    let s_outer = outer_cp[0].last().unwrap();
    let s_inner_catch = inner_catch_cp[0].last().unwrap();
    assert_ne!(s_inner_try, s_outer);
    assert_ne!(s_outer, s_inner_catch);
    assert_ne!(s_inner_try, s_inner_catch);

    // Standard `catch(var/...)`, `catch(exception/ex2)`, `catch()`, `catch` keep exact original shapes.
    let proc_std = restored.root().get_proc("catch_standard_forms").unwrap();
    let std_stmts = proc_std.code.as_ref().unwrap();
    let get_params = |idx: usize| -> Vec<Vec<String>> {
        let Statement::TryCatch {
            catch_params,
            catch_block,
            ..
        } = &std_stmts[idx].elem
        else {
            panic!("expected TryCatch at {idx}");
        };
        assert_eq!(catch_block.len(), 1, "no synthetic assign should be prepended at {idx}");
        catch_params.iter().map(|p| p.to_vec()).collect()
    };
    assert_eq!(get_params(0), vec![vec!["e"]]);
    assert_eq!(get_params(1), vec![vec!["exception", "ex"]]);
    assert_eq!(get_params(2), vec![vec!["exception", "ex2"]]);
    assert_eq!(get_params(3), vec![vec!["e1"], vec!["e2"]]);
    assert!(get_params(4).is_empty());
    assert!(get_params(5).is_empty());

    // Invalid catch targets must still report parse errors.
    for bad in [
        "/proc/f()\n\ttry\n\t\tthrow 1\n\tcatch(123)\n",
        "/proc/f()\n\ttry\n\t\tthrow 1\n\tcatch(\"bad\")\n",
        "/proc/f()\n\ttry\n\t\tthrow 1\n\tcatch(foo())\n",
        "/proc/f(a, b)\n\ttry\n\t\tthrow 1\n\tcatch(a + b)\n",
        "/proc/f()\n\ttry\n\t\tthrow 1\n\tcatch(var/)\n",
        "/proc/f()\n\ttry\n\t\tthrow 1\n\tcatch(var)\n",
    ] {
        let (bad_ctx, _) = compile_source("catch_bad", bad);
        assert_ne!(error_count(&bad_ctx), 0, "expected parse error for:\n{bad}");
    }
}

#[test]
fn repeated_var_and_dot_declaration_paths() {
    let source = r#"
var/foo/bar/var/const/w6a_rep_x = 5
var/./var/const/w6a_rep_y = 10
var/const/w6a_rep_z = 15
var/const/w6a_sum = w6a_rep_x + w6a_rep_y + w6a_rep_z

/var/foo/bar/var/const/slash_x = 7
/var/./var/const/slash_y = 8
var/const/const/double_const = 1
var/const/var/const_then_var = 2
var/var/const/var_then_const = 3
var/././var/const/double_dot = 4
var/foo/./bar/var/const/mid_dot = 6
var/foo/bar/var/obj/typed_obj = null

var/foo/bar/var/const
	blk_x = 21
	blk_y = 22
var/./var/const
	blk_z = 23

/datum/holder
	var/foo/bar/var/const/dx = 11
	var/./var/const/dy = 12

/datum/holder/var/foo/bar/var/const/qx = 13
/datum/holder/var/./var/const/qy = 14

/proc/local_repeated()
	var/foo/bar/var/const/lx = 31
	var/./var/const/ly = 32
	var/foo/bar/var/obj/lobj = new
	var/a = 1, var/./var/const/lc = 33, /var/./var/const/gc = 34
	return list(lx, ly, lobj, a, lc, gc)
"#;

    let (ctx, tree) = compile_source("repeated_var_paths", source);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    // Repeated `var` segments must NOT create bogus `/foo` or `/foo/bar` types.
    assert!(tree.find("/foo").is_none(), "bogus /foo type created");
    assert!(tree.find("/foo/bar").is_none(), "bogus /foo/bar type created");

    // Verify all root globals, flags, empty type_paths, and constant-folded values.
    let root = tree.root();
    for (name, expected) in [
        ("w6a_rep_x", 5.0),
        ("w6a_rep_y", 10.0),
        ("w6a_rep_z", 15.0),
        ("w6a_sum", 30.0),
        ("slash_x", 7.0),
        ("slash_y", 8.0),
        ("double_const", 1.0),
        ("const_then_var", 2.0),
        ("var_then_const", 3.0),
        ("double_dot", 4.0),
        ("mid_dot", 6.0),
        ("blk_x", 21.0),
        ("blk_y", 22.0),
        ("blk_z", 23.0),
        ("gc", 34.0),
    ] {
        let decl = root
            .get_var_declaration(name)
            .unwrap_or_else(|| panic!("missing root var {name}"));
        assert!(decl.var_type.flags.is_const(), "{name} should be const");
        assert!(
            decl.var_type.type_path.is_empty(),
            "{name} should have empty type_path, got {:?}",
            decl.var_type.type_path
        );
        assert_eq!(
            root.get_value(name).unwrap().constant,
            Some(Constant::Float(expected)),
            "wrong constant for {name}"
        );
    }

    // `var/foo/bar/var/obj/typed_obj` discards `foo/bar` and keeps `obj`.
    let typed_decl = root.get_var_declaration("typed_obj").unwrap();
    assert_eq!(typed_decl.var_type.type_path.as_ref(), &["obj"]);

    // Verify member vars on `/datum/holder` (indented and path-qualified).
    let holder = tree.expect("/datum/holder");
    for (name, expected) in [("dx", 11.0), ("dy", 12.0), ("qx", 13.0), ("qy", 14.0)] {
        let decl = holder
            .get_var_declaration(name)
            .unwrap_or_else(|| panic!("missing /datum/holder var {name}"));
        assert!(decl.var_type.flags.is_const(), "/datum/holder/{name} should be const");
        assert!(decl.var_type.type_path.is_empty());
        assert_eq!(
            holder.get_value(name).unwrap().constant,
            Some(Constant::Float(expected)),
            "wrong constant for /datum/holder/{name}"
        );
    }

    // Verify local vars inside `/proc/local_repeated`.
    let local = root.get_proc("local_repeated").unwrap();
    let code = local.code.as_ref().unwrap();
    let Statement::Var(lx) = &code[0].elem else { panic!("expected lx") };
    assert_eq!(lx.name.as_str(), "lx");
    assert!(lx.var_type.flags.is_const());
    assert!(lx.var_type.type_path.is_empty());

    let Statement::Var(ly) = &code[1].elem else { panic!("expected ly") };
    assert_eq!(ly.name.as_str(), "ly");
    assert!(ly.var_type.flags.is_const());
    assert!(ly.var_type.type_path.is_empty());

    let Statement::Var(lobj) = &code[2].elem else { panic!("expected lobj") };
    assert_eq!(lobj.name.as_str(), "lobj");
    assert_eq!(lobj.var_type.type_path.as_ref(), &["obj"]);

    let Statement::Vars(list_vars) = &code[3].elem else { panic!("expected Vars for comma list") };
    assert_eq!(list_vars.len(), 2);
    assert_eq!(list_vars[0].name.as_str(), "a");
    assert_eq!(list_vars[1].name.as_str(), "lc");
    assert!(list_vars[1].var_type.flags.is_const());
    assert!(list_vars[1].var_type.type_path.is_empty());

    // Malformed var paths must still error.
    for bad in [
        "var/./ = 1\n",
        "var/. = 1\n",
        "var/./var = 1\n",
        "/var/./var = 1\n",
        "var/foo/bar/var = 1\n",
        "/var/foo/bar/var = 1\n",
        "/proc/bad_local()\n\tvar/./ = 1\n",
        "/proc/bad_local2()\n\tvar/foo/bar/var = 1\n",
    ] {
        let (bad_ctx, _) = compile_source("repeated_var_bad", bad);
        assert_ne!(error_count(&bad_ctx), 0, "expected parse error for:\n{bad}");
    }
}
