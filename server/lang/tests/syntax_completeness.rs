use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use dm::ast::{BinaryOp, Expression, Follow, PathOp, Statement, Term, VarType};
use dm::constants::Constant;
use dm::indents::IndentProcessor;
use dm::objtree::ObjectTree;
use dm::parser::Parser;
use dm::preprocessor::Preprocessor;
use dm::{Context, DMError, MathMode, Severity, SyntaxMode, WarningLevel};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dmrun-lang-test-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn compile_files(label: &str, files: &[(&str, &str)]) -> (Context, ObjectTree, dm::PragmaState, usize) {
    let dir = temp_dir(label);
    let mut main_path = None;
    for (rel, content) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, content).unwrap();
        if main_path.is_none() {
            main_path = Some(p);
        }
    }
    let dme = main_path.expect("at least one file");
    let ctx = Context::default();
    let mut pp = Preprocessor::new(&ctx, dme).unwrap();
    let tokens: Vec<_> = pp.by_ref().collect();
    let pragmas = pp.pragmas().clone();
    let stack_depth = pp.pragma_stack_depth();
    let tree = Parser::new(&ctx, IndentProcessor::new(&ctx, tokens)).parse_object_tree();
    let _ = fs::remove_dir_all(&dir);
    (ctx, tree, pragmas, stack_depth)
}

fn error_count(ctx: &Context) -> usize {
    ctx.errors().iter().filter(|e| e.severity() == Severity::Error).count()
}

#[test]
fn pragma_multiple_and_duplicate_include_behavior() {
    let (ctx, tree, _, _) = compile_files("pragma_multiple", &[
        ("main.dme", r#"
#define FN f_one
#define VAL 10
#include "multi.dm"
#undef FN
#undef VAL
#define FN f_two
#define VAL 20
#include "multi.dm"
#include "once.dm"
#include "once.dm"
"#),
        ("multi.dm", r#"
#pragma multiple
/datum/Holder/proc/FN()
    return VAL
"#),
        ("once.dm", r#"
/datum/Holder/proc/only_once()
    return 1
"#),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let holder = tree.find("/datum/Holder").unwrap();
    assert!(holder.get_proc("f_one").is_some());
    assert!(holder.get_proc("f_two").is_some());
    assert!(holder.get_proc("only_once").is_some());
    // Duplicate include of `once.dm` without `#pragma multiple` emits a warning, not an error.
    assert!(ctx.errors().iter().any(|e| e.severity() == Severity::Warning && e.description().contains("duplicate #include")));
}

#[test]
fn pragma_push_pop_compatibility_math_warnings_and_image_roundtrip() {
    let (ctx, tree, pragmas, depth) = compile_files("pragma_stack", &[
        ("main.dme", r#"
#pragma push
#pragma compatibility 515
var/const/v_515 = DM_VERSION
#pragma compatibility 999
var/const/v_clamped = DM_VERSION
#pragma compatibility 0
var/const/v_reset = DM_VERSION
#pragma math fast
#pragma ignore unused_var, init_proc
#pragma error frequent_call
#pragma pop
var/const/v_after_pop = DM_VERSION
#pragma compatibility 515
#pragma warn unused_var
"#),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(depth, 0);
    assert_eq!(tree.root().get_value("v_515").unwrap().constant, Some(Constant::Float(515.0)));
    assert_eq!(tree.root().get_value("v_clamped").unwrap().constant, Some(Constant::Float(516.0)));
    assert_eq!(tree.root().get_value("v_reset").unwrap().constant, Some(Constant::Float(516.0)));
    assert_eq!(tree.root().get_value("v_after_pop").unwrap().constant, Some(Constant::Float(516.0)));
    assert_eq!(pragmas.compatibility, 515);
    assert_eq!(pragmas.math, MathMode::Fast);
    assert_eq!(pragmas.warnings.get("unused_var"), Some(&WarningLevel::Warn));
    assert!(!pragmas.warnings.contains_key("frequent_call"));
    assert_eq!(tree.pragmas(), &pragmas);

    let image = tree.compiled_image().unwrap();
    let loaded = ObjectTree::from_compiled_image(&image).unwrap();
    assert_eq!(loaded.pragmas(), &pragmas);
}

#[test]
fn pragma_pop_underflow_and_invalid_warn_report_errors() {
    let (ctx, _, _, _) = compile_files("pragma_errs", &[
        ("main.dme", r#"
#pragma pop
#pragma warn unused_var off
#pragma syntax c switch
"#),
    ]);
    let errs: Vec<String> = ctx.errors().iter().map(|e| e.description().to_owned()).collect();
    assert!(errs.iter().any(|m| m.contains("without a preceding push")), "got: {errs:?}");
    assert!(errs.iter().any(|m| m.contains("expected warning, comma, or end of line")), "got: {errs:?}");
    assert!(errs.iter().any(|m| m.contains("expected C or DM")), "got: {errs:?}");
}

#[test]
fn pragma_warning_levels_filter_and_promote_diagnostics() {
    let ctx = Context::default();
    let loc = dm::Location::builtins();
    let mut state = dm::PragmaState::default();
    state.warnings.insert("unused_var".to_owned(), WarningLevel::Ignore);
    state.warnings.insert("init_proc".to_owned(), WarningLevel::Error);
    ctx.set_pragmas(state);

    DMError::new(loc, "unused x")
        .set_severity(Severity::Warning)
        .with_warning_name("unused_var")
        .register(&ctx);
    DMError::new(loc, "init list")
        .set_severity(Severity::Warning)
        .with_warning_name("init_proc")
        .register(&ctx);

    let errs = ctx.errors();
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].severity(), Severity::Error);
    assert_eq!(errs[0].warning_name(), Some("init_proc"));
}

#[test]
fn elif_conditions_can_call_macros() {
    let (ctx, tree, _, _) = compile_files("elif_macro", &[("main.dme", r#"
#define SAME(x) x
#if 0
#elif SAME(0)
/var/zero = 1
#elif SAME(SAME(1)) && SAME(1)
/var/one = 1
#else
/var/other = 1
#endif
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.root().get_value("one").is_some());
    assert!(tree.root().get_value("zero").is_none() && tree.root().get_value("other").is_none());

    let (ctx, _, _, _) = compile_files("elif_macro_open", &[("main.dme", "#define SAME(x) x\n#if 0\n#elif SAME(1\n#endif\n")]);
    assert_ne!(error_count(&ctx), 0);
}

#[test]
fn predefined_main_and_file_dir_undef_stack() {
    let (ctx, tree, _, _) = compile_files("main_and_file_dir", &[
        ("main.dme", r#"
#define FILE_DIR "dir_a"
#define FILE_DIR "dir_b"
var/const/r1 = 'shared.txt'
#undef FILE_DIR
var/const/r2 = 'shared.txt'
#ifdef __MAIN__
var/const/in_main = 1
#else
var/const/in_main = 0
#endif
#include "sub.dm"
"#),
        ("sub.dm", r#"
#ifdef __MAIN__
var/const/in_sub = 1
#else
var/const/in_sub = 0
#endif
"#),
        ("dir_a/shared.txt", "a"),
        ("dir_b/shared.txt", "b"),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("in_main").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.root().get_value("in_sub").unwrap().constant, Some(Constant::Float(0.0)));
    assert_eq!(tree.root().get_value("r1").unwrap().constant, Some(Constant::Resource("dir_b/shared.txt".into())));
    assert_eq!(tree.root().get_value("r2").unwrap().constant, Some(Constant::Resource("dir_a/shared.txt".into())));
}

#[test]
fn include_names_may_have_brackets_and_dmp_is_a_map() {
    let (ctx, tree, _, _) = compile_files("include_brackets", &[
        ("main.dme", "#include \"[0.01]Roll.dm\"\n#include \"d[1]/a[2][b.dm].dm\"\n#include \"map.dmp\"\n/proc/last()\n"),
        ("[0.01]Roll.dm", "/proc/rolled()\n"),
        ("d[1]/a[2][b.dm].dm", "/proc/nested()\n"),
        ("map.dmp", ""),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    for name in ["rolled", "nested", "last"] {
        assert!(tree.root().get_proc(name).is_some(), "{name}");
    }

    let (ctx, _, _, _) = compile_files("include_open_bracket", &[("main.dme", "#include \"[Roll.dm\"\n"), ("[Roll.dm", "/proc/rolled()\n")]);
    assert_ne!(error_count(&ctx), 0);
}

#[test]
fn preprocessor_if_short_circuit_and_warn_brackets() {
    let (ctx, tree, _, _) = compile_files("pp_if_warn", &[
        ("main.dme", r#"
#   define FLAG 3
#warn [TODO] brackets in warning [1]
#if 0
#warn [unclosed bracket in dead branch
#endif
#if defined(NOPE) && (NOPE > 0)
var/const/bad_sc = 1
#else
var/const/bad_sc = 0
#endif
#if 0 && (1 / 0)
var/const/div0 = 1
#else
var/const/div0 = 0
#endif
#if (FLAG <> 2) && ((FLAG <=> 3) == 0)
var/const/ops_ok = 1
#else
var/const/ops_ok = 0
#endif
"#),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("bad_sc").unwrap().constant, Some(Constant::Float(0.0)));
    assert_eq!(tree.root().get_value("div0").unwrap().constant, Some(Constant::Float(0.0)));
    assert_eq!(tree.root().get_value("ops_ok").unwrap().constant, Some(Constant::Float(1.0)));
}

#[test]
fn conditions_know_the_built_in_constants() {
    let (ctx, tree, _, _) = compile_files("condition_constants", &[("main.dme", r#"
#if NORTH == 1 && FLOAT_LAYER == -1 && defined(MALE) && DM_VERSION >= 516;
/var/constants = 1
#endif
#ifndef DM_VERSION
/var/version = 1
#endif
#undef NORTH
#ifndef NORTH
/var/undefined = 1
#endif
#if 0xFF000000 > 0 && 0x1FFFFFFFF > 0xFFFFFFFF
/var/const/hex = 0x123456789
#endif
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    for name in ["constants", "version", "undefined"] {
        assert!(tree.root().get_value(name).is_some(), "{name}");
    }
    assert_eq!(tree.root().get_value("hex").unwrap().constant, Some(Constant::Float(1_311_768_499_227_459_584.0)));
}

#[test]
fn inactive_branches_skip_unterminated_quotes_and_invalid_tokens() {
    let (ctx, tree, _, _) = compile_files("inactive_quotes", &[("main.dme", r#"
#if 0
don't "stop [here
@
cost $5 0xZZ
'a /* b
#else
var/const/first = 1
#endif
#ifdef NOPE
{"block [x
#endif
"}
"a \
#else
var/const/second = 2
#endif
var/const/text = "still [1 + 1] checked"
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    for name in ["first", "second", "text"] {
        assert!(tree.root().get_value(name).is_some(), "{name}");
    }

    let (ctx, _, _, _) = compile_files("active_quotes", &[("main.dme", "var/a = \"open\n")]);
    assert_ne!(error_count(&ctx), 0);
}

#[test]
fn newlines_inside_block_comments_do_not_start_a_line() {
    let source = r#"
/proc/check(a, b)
	if(a) /* one
		*/ return 1
	if(b)
		/*if(a)
			return 2
		else
			*/if(a == b)
			return 3
		else
			return 4 /* one
two */ + 5
/* one
	*/ /proc/other()
	return "[1 /* two
	*/ + 1]"
/* three
*/#define VALUE 7
var/const/value = VALUE
"#;
    for compact in [false, true] {
        let dir = temp_dir(if compact { "comment_newlines_compact" } else { "comment_newlines_full" });
        let dme = dir.join("main.dme");
        fs::write(&dme, source).unwrap();
        let ctx = Context::default();
        let mut pp = Preprocessor::new(&ctx, dme).unwrap();
        pp.set_compact_tokens(compact);
        let tokens: Vec<_> = pp.by_ref().collect();
        let tree = Parser::new(&ctx, IndentProcessor::new(&ctx, tokens)).parse_object_tree();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(error_count(&ctx), 0, "compact={compact}: {:?}", &*ctx.errors());
        assert!(tree.root().get_proc("other").is_some());
        assert_eq!(tree.root().get_value("value").unwrap().constant, Some(Constant::Float(7.0)));
        let check = tree.root().get_proc("check").unwrap();
        assert_eq!(check.code.as_ref().unwrap().len(), 2, "compact={compact}");
    }
}

#[test]
fn multiline_elif_conditions_evaluate_inside_inactive_branches() {
    let source = r#"
#if 0
don't "unterminated
#elif \
1 && 0
var/const/bad_cont = 1
#elif (1 && \
0)
var/const/bad_paren = 1
#elif /* multi
line */ 1 && 0
var/const/bad_comment = 1
#elif (1 && /* multi
line */ 1)
var/const/good_comment = 1
#else
var/const/bad_else = 1
#endif

#if 0
#elif \  
  (1 && \
  1)
var/const/good_cont = 2
#endif
"#;
    for compact in [false, true] {
        let dir = temp_dir(if compact { "multiline_elif_compact" } else { "multiline_elif_full" });
        let dme = dir.join("main.dme");
        fs::write(&dme, source).unwrap();
        let ctx = Context::default();
        let mut pp = Preprocessor::new(&ctx, dme).unwrap();
        pp.set_compact_tokens(compact);
        let tokens: Vec<_> = pp.by_ref().collect();
        let tree = Parser::new(&ctx, IndentProcessor::new(&ctx, tokens)).parse_object_tree();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(error_count(&ctx), 0, "compact={compact} errors: {:?}", &*ctx.errors());
        for absent in ["bad_cont", "bad_paren", "bad_comment", "bad_else"] {
            assert!(tree.root().get_value(absent).is_none(), "compact={compact} unexpected {absent}");
        }
        assert_eq!(
            tree.root().get_value("good_comment").and_then(|v| v.constant.clone()),
            Some(Constant::Float(1.0)),
            "compact={compact}"
        );
        assert_eq!(
            tree.root().get_value("good_cont").and_then(|v| v.constant.clone()),
            Some(Constant::Float(2.0)),
            "compact={compact}"
        );
    }
}

#[test]
fn a_parameter_name_may_be_a_member_a_call_or_a_list_of_types() {
    let (ctx, tree, _, _) = compile_files("parameter_forms", &[("main.dme", r#"
/proc/member(src:ckey, mob.target, mob/M.act(src, 2), c = 4)
	return target
/proc/types(a, deny[/turf, /area], size[3], w = "map")
	return deny
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let parameters = |name: &str| -> Vec<_> {
        let proc = tree.root().get_proc(name).unwrap();
        proc.parameters.iter().map(|p| (p.name.to_string(), p.var_type.type_path.join("/"), p.default.is_some())).collect()
    };
    let expected = |list: [(&str, &str, bool); 4]| list.map(|(name, path, default)| (name.to_owned(), path.to_owned(), default)).to_vec();
    assert_eq!(parameters("member"), expected([("ckey", "src", false), ("target", "mob", false), ("act", "mob/M", false), ("c", "", true)]));
    assert_eq!(parameters("types"), expected([("a", "", false), ("deny", "list", false), ("size", "list", false), ("w", "", true)]));

    for bad in [
        "/proc/f(a.b)\n\treturn b", "/proc/f(a: b)\n\treturn 1", "/proc/f(a .b)\n\treturn 1", "/proc/f(a?.b)\n\treturn 1",
        "/proc/f(M.act(other))\n\treturn 1", "/proc/f(M.act(src) as mob)\n\treturn 1", "/proc/f(L[/turf, /area] = 5)\n\treturn 1", "/proc/f(L[3]a)\n\treturn 1",
    ] {
        let (ctx, _, _, _) = compile_files("parameter_forms_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "accepted {bad:?}");
    }
}

#[test]
fn pow_is_left_associative_and_operators_parse_cleanly() {
    let (ctx, tree, _, _) = compile_files("pow_and_ops", &[
        ("main.dme", r#"
var/const/pow_val = 2 ** 3 ** 2
var/const/neg_pow = -2 ** 2
/datum/Box
    proc/operator+(x)
        return x
    proc/operator/(x)
        return x
    proc/operator""()
        return "box"
    proc/operator[](k)
        return k
    proc/operator[]=(k, v)
        return v
    proc/test()
        var/a = operator+(1)
        var/b = src.operator/(2)
        var/c = src.operator""()
        var/d = src.operator[](3)
        src.operator[]=(4, 5)
        var/p1 = /datum/Box/proc/operator+
        var/p2 = /datum/Box/proc/operator[]
        var/p3 = /datum/Box/proc/operator[]=
        var/p4 = src.proc/operator+
        var/operator = 10
        return a + b + d + (operator + 1) + ispath(p1) + ispath(p2) + ispath(p3) + ispath(p4) + length(c)
"#),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("pow_val").unwrap().constant, Some(Constant::Float(64.0)));
    assert_eq!(tree.root().get_value("neg_pow").unwrap().constant, Some(Constant::Float(4.0)));
    let expr = tree.root().get_value("pow_val").unwrap().expression.as_ref().unwrap();
    match expr {
        Expression::BinaryOp { op: BinaryOp::Pow, lhs, rhs } => {
            assert!(matches!(lhs.as_ref(), Expression::BinaryOp { op: BinaryOp::Pow, .. }));
            assert!(matches!(rhs.as_term(), Some(Term::Int(2))));
        }
        other => panic!("expected left-associative Pow, got {other:?}"),
    }
    let box_ty = tree.find("/datum/Box").unwrap();
    for op in ["operator+", "operator/", "operator\"\"", "operator[]", "operator[]="] {
        assert!(box_ty.get_proc(op).is_some(), "missing {op}");
    }
}

#[test]
fn a_ternary_may_omit_its_else_before_a_boundary() {
    for body in ["return (x ? 1 :)", "x = \"[x ? 1 :]\"", "x = list(x ? 1 :, x ? 2 :)", "x = x ? 1 :", "if(x) {x = x ? 1 :}", "x = x[x ? 1 :]"] {
        let source = format!("/proc/test(x)\n\t{body}\n");
        let (ctx, _, _, _) = compile_files("empty_else", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 0, "{body}: {:?}", &*ctx.errors());
    }
    for body in ["x = x ? 1 :\n\treturn x", "x = x ? 1 :; return x", "x = (x ? : 1)"] {
        let source = format!("/proc/test(x)\n\t{body}\n");
        let (ctx, _, _, _) = compile_files("missing_else", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "{body}");
    }
}

#[test]
fn proc_var_blocks_declare_each_line_with_the_shared_prefix() {
    let (ctx, tree, _, _) = compile_files("proc_var_blocks", &[("main.dme", r#"
/proc/declare()
    var
        a = 1
        datum/b
        const
            c = 2
    var/list
        d = list(1)
        e
    var { f = 1; g }
    return a
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let declare = tree.root().get_proc("declare").unwrap();
    let code = declare.code.as_ref().unwrap();
    assert_eq!(code.len(), 4);
    let declared = |index: usize| match &code[index].elem {
        Statement::Vars(vars) => vars.iter()
            .map(|var| (var.name.as_str().to_owned(), var.var_type.type_path.join("/"), var.value.is_some()))
            .collect::<Vec<_>>(),
        other => panic!("expected vars, got {other:?}"),
    };
    let var = |name: &str, path: &str, value| (name.to_owned(), path.to_owned(), value);
    assert_eq!(declared(0), [var("a", "", true), var("b", "datum", false), var("c", "", true)]);
    assert_eq!(declared(1), [var("d", "list", true), var("e", "list", false)]);
    assert_eq!(declared(2), [var("f", "", true), var("g", "", false)]);
}

#[test]
fn var_lists_reset_the_type_after_each_comma() {
    let (ctx, tree, _, _) = compile_files("var_lists", &[("main.dme", r#"
/datum/holder
	var/static/list/a = list(), b = 2, var/tmp/obj/c
/proc/test()
	var/x = 1, list/y = list(), var/static/obj/z, w[2]
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let shape = |ty: &VarType| (ty.type_path.join("/"), ty.flags.is_static(), ty.flags.is_tmp());
    let holder = tree.expect("/datum/holder");
    let member = |name: &str| shape(&holder.get_var_declaration(name).unwrap().var_type);
    assert_eq!(member("a"), ("list".into(), true, false));
    assert_eq!(member("b"), ("".into(), false, false));
    assert_eq!(member("c"), ("obj".into(), false, true));
    let test = tree.root().get_proc("test").unwrap();
    let Statement::Vars(vars) = &test.code.as_ref().unwrap()[0].elem else { panic!("expected a var list") };
    let locals: Vec<_> = vars.iter().map(|var| shape(&var.var_type)).collect();
    assert_eq!(locals, [
        ("".into(), false, false), ("list".into(), false, false),
        ("obj".into(), true, false), ("".into(), false, false),
    ]);

    let (ctx, _, _, _) = compile_files("var_list_slash", &[("main.dme", "/proc/a()\n\tvar/x, /list/y\n")]);
    assert_ne!(error_count(&ctx), 0);
}

#[test]
fn close_colon_paths_new_colon_and_top_level_var_arrays() {
    let (ctx, tree, _, _) = compile_files("colon_and_topvar", &[
        ("main.dme", r#"
/datum/P
/datum/P/Sub
/datum/P/Sub/Deep
/datum/V
/datum/V/var/list/arr[2][3]
/datum/V/var/plain_arr[4]
/datum/V/var/num_v = 7 as num
/proc/make()
    var/a = /datum/P:Deep
    var/b = new /datum/P:Deep()
    var/c = new :Deep()
    return list(a, b, c)
"#),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let v_ty = tree.find("/datum/V").unwrap();
    assert!(v_ty.get_value("arr").unwrap().expression.is_some());
    assert!(v_ty.get_value("plain_arr").unwrap().expression.is_some());
    assert_eq!(v_ty.get_value("num_v").unwrap().constant, Some(Constant::Float(7.0)));

    let make = tree.root().get_proc("make").unwrap();
    let block = make.code.as_ref().unwrap();
    // Verify `new /datum/P:Deep()` parsed as NewPrefab with Colon segment, not method call.
    match &block[1].elem {
        Statement::Var(v) => match v.value.as_ref().unwrap() {
            Expression::Base { term, follow } => {
                assert!(follow.is_empty(), "unexpected follow on new /datum/P:Deep(): {follow:?}");
                match &term.elem {
                    Term::NewPrefab { prefab, .. } => {
                        assert_eq!(prefab.path.as_ref(), &[
                            (PathOp::Slash, "datum".to_owned()),
                            (PathOp::Slash, "P".to_owned()),
                            (PathOp::Slash, "Sub".to_owned()),
                            (PathOp::Slash, "Deep".to_owned()),
                        ]);
                    }
                    other => panic!("expected NewPrefab, got {other:?}"),
                }
            }
            other => panic!("unexpected expr: {other:?}"),
        },
        other => panic!("unexpected stmt: {other:?}"),
    }
    // Verify `new :Deep()` parsed & resolved to canonical `/datum/P/Sub/Deep`.
    match &block[2].elem {
        Statement::Var(v) => match v.value.as_ref().unwrap().as_term() {
            Some(Term::NewPrefab { prefab, .. }) => {
                assert_eq!(prefab.path.as_ref(), &[
                    (PathOp::Slash, "datum".to_owned()),
                    (PathOp::Slash, "P".to_owned()),
                    (PathOp::Slash, "Sub".to_owned()),
                    (PathOp::Slash, "Deep".to_owned()),
                ]);
            }
            other => panic!("expected NewPrefab(:Deep), got {other:?}"),
        },
        other => panic!("unexpected stmt: {other:?}"),
    }
    let _ = Follow::ProcReference("".into());
}

#[test]
fn a_dot_and_a_name_is_a_relative_path() {
    let (ctx, tree, _, _) = compile_files("relative_path", &[("main.dme", r#"
/mob/proc/foo()
/mob/frozen/foo()
/mob/frozen/deep
/mob/frozen/deep/proc/test()
	return .frozen/
	return .deep/proc/test
	return .proc/foo
	return .foo
	return .
	return . to 5
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let code = tree.expect("/mob/frozen/deep").get_proc("test").unwrap().code.clone().unwrap();
    let returned: Vec<_> = code.iter().map(|statement| match &statement.elem {
        Statement::Return(Some(value)) => value.clone(),
        other => panic!("expected a return, got {other:?}"),
    }).collect();
    let path = |index: usize| match &*returned[index] {
        Expression::Base { term, .. } => match &term.elem {
            Term::Prefab(prefab) => prefab.path.iter().map(|(_, name)| format!("/{name}")).collect(),
            Term::Ident(name) => name.to_string(),
            other => panic!("unexpected term {other:?}"),
        },
        _ => "operator".to_owned(),
    };
    assert_eq!([path(0), path(1), path(2)], ["/mob/frozen", "/mob/frozen/deep/proc/test", "/mob/proc/foo"]);
    assert_eq!([path(3), path(4), path(5)], ["/mob/frozen/proc/foo", ".", "operator"]);
}

#[test]
fn a_relative_path_must_name_something() {
    for path in [".nosuch", ".foo", ".Click", ".mob/proc/Click", ".proc/nosuch", ".look", ". mob", ".sub.name"] {
        let source = format!("/mob/proc/foo()\n/mob/verb/look()\n/mob/a/sub\n/mob/a/proc/test()\n\treturn {path}\n");
        let (ctx, _, _, _) = compile_files("relative_error", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "{path}");
    }
}

#[test]
fn scope_call_on_a_constant_type_is_a_proc_reference() {
    let (ctx, tree, _, _) = compile_files("scope_proc_reference", &[("main.dme", r#"
/datum/a/proc/f()
/proc/refs(datum/a/typed)
    /datum/a::f(1)
    typed::f()
    ::refs()
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let refs = tree.root().get_proc("refs").unwrap();
    let code = refs.code.as_ref().unwrap();
    let follow = |index: usize| match &code[index].elem {
        Statement::Expr(expression) => match &**expression {
            Expression::Base { follow, .. } => follow.first().map(|follow| follow.elem.clone()),
            other => panic!("expected a base expression, got {other:?}"),
        },
        other => panic!("expected an expression, got {other:?}"),
    };
    assert!(matches!(follow(0), Some(Follow::ProcReference(name)) if name.as_str() == "f"));
    assert!(matches!(follow(1), Some(Follow::Call(..))));
    assert!(follow(2).is_none());
}

#[test]
fn pragma_syntax_c_switch_and_for_desugaring() {
    let (ctx, tree, pragmas, _) = compile_files("pragma_c_syntax", &[
        ("main.dme", r#"
/proc/run_c_syntax(x)
#pragma push
#pragma syntax C
    for(var/i = 0, j = 10; i < 3; i++, j -= 2)
        switch(x)
            case 1:
                x += 1
            case 2:
                break
            default:
                x = 0
#pragma pop
    return x
"#),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(pragmas.for_syntax, SyntaxMode::Dm);
    assert_eq!(pragmas.switch_syntax, SyntaxMode::Dm);
    let proc = tree.root().get_proc("run_c_syntax").unwrap();
    let stmts = proc.code.as_ref().unwrap();
    match &stmts[0].elem {
        Statement::ForLoop { init, block, .. } => {
            assert!(matches!(init.as_deref(), Some(Statement::Vars(vs)) if vs.len() == 2));
            assert!(matches!(&block[0].elem, Statement::Label { name, .. } if name.starts_with("__cswitch_")));
        }
        other => panic!("expected C-style ForLoop, got {other:?}"),
    }
}

#[test]
fn switch_without_braces_takes_one_case() {
    let (ctx, tree, _, _) = compile_files("inline_switch", &[("main.dme", r#"
/proc/x()
/proc/bound(n)
	switch(n) if(1, 3 to 5) x()
	else x()
/proc/outer(n)
	if(n) switch(n) if(1) x()
	else x()
/proc/bare(n)
	switch(n)
	x()
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let body = |name: &str| tree.root().get_proc(name).unwrap().code.clone().unwrap();
    let shape = |statement: &Statement| match statement {
        Statement::Switch { cases, default, .. } => (cases.iter().map(|(values, _)| values.elem.len()).collect(), default.is_some()),
        other => panic!("expected a switch, got {other:?}"),
    };
    assert_eq!(shape(&body("bound")[0].elem), (vec![2], true));
    assert_eq!(shape(&body("bare")[0].elem), (vec![], false));
    assert_eq!(body("bare").len(), 2);
    let outer = body("outer");
    let Statement::If { arms, else_arm } = &outer[0].elem else { panic!("expected an if") };
    assert!(else_arm.is_some());
    assert_eq!(shape(&arms[0].1[0].elem), (vec![1], false));

    let (ctx, _, _, _) = compile_files("inline_switch_junk", &[("main.dme", "/proc/a(n)\n\tswitch(n) return 1\n")]);
    assert_eq!(error_count(&ctx), 1, "errors: {:?}", &*ctx.errors());
}

#[test]
fn later_line_else_binds_to_the_outermost_if_of_a_line() {
    let (ctx, tree, _, _) = compile_files("dangling_else", &[("main.dme", r#"
/proc/later(a, b)
    if(a) if(b) return 1
    else return 2
/proc/same(a, b)
    if(a) if(b) return 1; else return 2
/proc/loop(a, b)
    if(a) for(var/i in 1 to 2) if(b) return 1
    else return 2
/proc/arm(a, b)
    switch(a)
        if(1) if(b) return 1
        else return 2
/proc/braced(a, b, c)
    if(a) { if(b) if(c) return 1
        else return 2
    }
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let first = |name: &str| tree.root().get_proc(name).unwrap().code.as_ref().unwrap()[0].elem.clone();
    let parts = |statement: &Statement| match statement {
        Statement::If { arms, else_arm } => (arms[0].1.clone(), else_arm.is_some()),
        other => panic!("expected if, got {other:?}"),
    };
    for (name, outer_else) in [("later", true), ("same", false)] {
        let (body, has_else) = parts(&first(name));
        assert_eq!((has_else, parts(&body[0].elem).1), (outer_else, !outer_else), "{name}");
    }
    assert!(parts(&first("loop")).1);
    assert!(matches!(first("arm"), Statement::Switch { default: Some(_), .. }));
    let (body, has_else) = parts(&first("braced"));
    assert!(!has_else && parts(&body[0].elem).1);
}

#[test]
fn else_needs_an_if_of_its_own() {
    for body in [
        "else\n\t\tx()",
        "else if(1) x()",
        "if(1) x()\n\telse x()\n\telse x()",
        "if(1) x()\n\tx()\n\telse x()",
        "for(var/i in 1 to 2)\n\t\tif(i) x()\n\telse x()",
        "if(1)\n\t\telse x()",
        "if(1) {x(); else x()}",
        "switch(1)\n\t\tif(1) x()\n\t\telse x()\n\t\telse x()",
    ] {
        let source = format!("/proc/x()\n/proc/test()\n\t{body}\n");
        let (ctx, _, _, _) = compile_files("stray_else", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 1, "{body}: {:?}", &*ctx.errors());
    }
    for body in [
        "if(0);;else x()",
        "if(0)\n\telse x()",
        "if(0) {x()}; else {x()}",
        "for(var/i in 1 to 2) if(i) x()\n\telse x()",
        "switch(1)\n\t\telse x()\n\t\tif(1) x()",
    ] {
        let source = format!("/proc/x()\n/proc/test()\n\t{body}\n");
        let (ctx, _, _, _) = compile_files("bound_else", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 0, "{body}: {:?}", &*ctx.errors());
    }
}

#[test]
fn mixed_case_includes_resources_and_probes_use_the_same_search_order() {
    let dir = temp_dir("mixed_case");
    fs::create_dir_all(dir.join("Code")).unwrap();
    fs::create_dir_all(dir.join("Icons")).unwrap();
    let main = dir.join("main.dme");
    fs::write(&main, r#"
#include "code\nested.dm"
#include "map.dmm"
"#).unwrap();
    fs::write(dir.join("Code/Nested.DM"), r#"
#include "LOCAL.dm"
#include "root.dm"
#if fexists("..\icons\ship.dmi")
var/const/sprite = 'Icons\Ship.dmi'
#endif
"#).unwrap();
    fs::write(dir.join("Code/local.dm"), "var/const/selected = 1\n").unwrap();
    fs::write(dir.join("LOCAL.dm"), "var/const/selected = 2\n").unwrap();
    fs::write(dir.join("ROOT.DM"), "var/const/from_root = 3\n").unwrap();
    fs::write(dir.join("Icons/Ship.dmi"), "icon").unwrap();
    fs::write(dir.join("Map.DMM"), "map").unwrap();
    let ctx = Context::default();
    let mut pp = Preprocessor::with_dependencies(&ctx, main, true).unwrap();
    let tree = Parser::new(&ctx, IndentProcessor::new(&ctx, pp.by_ref())).parse_object_tree();
    assert_eq!(error_count(&ctx), 0, "{:?}", ctx.errors());
    assert_eq!(tree.root().get_value("selected").unwrap().constant, Some(Constant::Float(1.)));
    assert_eq!(tree.root().get_value("from_root").unwrap().constant, Some(Constant::Float(3.)));
    assert_eq!(tree.root().get_value("sprite").unwrap().constant, Some(Constant::Resource("Icons/Ship.dmi".into())));
    assert_eq!(pp.outputs().maps.len(), 1);
    let deps = pp.take_dependencies().unwrap();
    assert!(deps.current(), "{:?}", deps.first_changed_reason());
    fs::write(dir.join("Code/Root.dm"), "var/const/from_root = 4\n").unwrap();
    assert!(!deps.current(), "new local candidate shadows the environment fallback");
    #[cfg(target_os = "linux")]
    {
        fs::remove_file(dir.join("Code/Root.dm")).unwrap();
        assert!(deps.current());
        fs::write(dir.join("Code/LOCAL.dm"), "var/const/selected = 5\n").unwrap();
        assert!(!deps.current(), "exact filename now shadows a case-corrected include");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn for_slot_blocks_take_only_expressions() {
    let source = |init: &str, step: &str| format!("/proc/f()\n\tvar/i\n\tvar/j\n\tfor({init},i<4,{step})\n\t\ti += 0\n");
    for (init, step) in [("i=0", "{i++;j+=3}"), ("i=0", "{i++;}"), ("{i=1;j=2}", "i++"), ("i=0", "{\n\ti++\n\tj++}")] {
        let (ctx, tree, _, _) = compile_files("for_block", &[("main.dme", &source(init, step))]);
        assert_eq!(error_count(&ctx), 0, "{init} {step}: {:?}", &*ctx.errors());
        let proc = tree.root().get_proc("f").unwrap();
        assert!(matches!(&proc.code.as_ref().unwrap()[2].elem,
            Statement::ForLoop { init: Some(_), test: Some(_), inc: Some(_), block } if block.len() == 1), "{init} {step}");
    }
    for (init, step) in [("i=0", "{i++,j++}"), ("i=0", "{i++ j++}"), ("i=0", "{i++"), ("i=0", "{if(i) j++}"), ("i=0", "{i++;break}"), ("i=0", "i++;j++")] {
        let (ctx, _, _, _) = compile_files("bad_for_block", &[("main.dme", &source(init, step))]);
        assert_ne!(error_count(&ctx), 0, "{init} {step}");
    }
}

#[test]
fn macro_raw_spelling_paste_variadic_and_nested_inactive_conditions() {
    let (ctx, tree, _, _) = compile_files("macro_fast_paths", &[("main.dme", r#"
#define JOIN(a,b) a ## b
#define STR(x) #x
#define ADD(a,b) ((a) + (b))
#define ARGS(x,...) list(x, ## __VA_ARGS__)
#ifdef MISSING
#ifndef OTHER
#error inactive
#else
#error also inactive
#endif
#elif defined(ADD) && "abc" == "abc"
var/const/JOIN(val,   ue) = ADD(0x1_0, 2)
var/const/spelling = STR(0x1_0 +  02)
var/const/one = ARGS(1)
var/const/many = ARGS(1, 2, 3)
#endif
"#)]);
    assert_eq!(error_count(&ctx), 0, "{:?}", ctx.errors());
    assert_eq!(tree.root().get_value("value").unwrap().constant, Some(Constant::Float(18.)));
    assert_eq!(tree.root().get_value("spelling").unwrap().constant, Some(Constant::String("0x1_0 +  02".into())));
    for (name, n) in [("one", 1), ("many", 3)] {
        assert!(matches!(&tree.root().get_value(name).unwrap().constant, Some(Constant::List(items)) if items.len() == n));
    }
}

#[test]
fn a_line_break_separates_a_pick_weight_from_its_value() {
    let (ctx, tree, _, _) = compile_files("pick_lines", &[("main.dme", r#"
/proc/test(x)
	return pick(
		prob(50)
			-1,
		prob(20)
			/obj,
		x
			"b", 5)
	return pick("a",
		x ? 1 :
			2,
		"b"
		)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let code = tree.root().get_proc("test").unwrap().code.clone().unwrap();
    let weights: Vec<Vec<bool>> = code.iter().map(|statement| match &statement.elem {
        Statement::Return(Some(value)) => match &**value {
            Expression::Base { term, .. } => match &term.elem {
                Term::Pick(choices) => choices.iter().map(|(weight, _)| weight.is_some()).collect(),
                other => panic!("unexpected term {other:?}"),
            },
            other => panic!("unexpected expression {other:?}"),
        },
        other => panic!("expected a return, got {other:?}"),
    }).collect();
    assert_eq!(weights, [vec![true, true, true, false], vec![false; 3]]);

    for bad in ["pick(prob(50) 1, 2)", "pick(prob(50)\n\t\t1)", "pick(1\n\t\t2\n\t\t3, 4)", "pick(1\n\t\t+ 2, 3)", "max(1\n\t\t2, 3)"] {
        let (ctx, _, _, _) = compile_files("pick_lines_bad", &[("main.dme", &format!("/proc/f()\n\treturn {bad}\n"))]);
        assert_ne!(error_count(&ctx), 0, "accepted {bad:?}");
    }
}

#[test]
fn a_stray_parent_call_and_a_slash_before_a_proc_block_are_ignored() {
    let (ctx, tree, _, _) = compile_files("stray_parent_call", &[("main.dme", r#"
/datum/a
	New()
	..()
	proc/first()
		return 1
	else ..()
	verb/
		second()
			return 2
proc/
	third()
		return 3
..()
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let ty = tree.expect("/datum/a");
    assert!(ty.get_proc("first").is_some() && ty.get_proc("second").is_some());
    assert!(tree.root().get_proc("third").is_some());

    for bad in ["..().x", "..() x = 5", "..(1)", "var/x ..()", "else return 5", "..()\n\t\tx = 5"] {
        let (ctx, _, _, _) = compile_files("stray_parent_call_bad", &[("main.dme", &format!("/datum/a\n\t{bad}\n"))]);
        assert_ne!(error_count(&ctx), 0, "accepted {bad:?}");
    }
    let many = format!("/datum/a\n{}\t..()\n\tvar/last\n", "\tvar/x\n\t..()\n".repeat(700));
    let (ctx, tree, _, _) = compile_files("stray_parent_call_far", &[("main.dme", &many)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.expect("/datum/a").get_var_declaration("last").is_some());
    let (ctx, _, _, _) = compile_files("empty_proc_slash", &[("main.dme", "/datum/a\n\tproc/\n\tvar/x\n")]);
    assert_ne!(error_count(&ctx), 0);
}

#[test]
fn nested_stringify_keeps_argument_layout_with_compact_tokens() {
    let dir = temp_dir("nested_stringify");
    let main = dir.join("main.dme");
    fs::write(&main, r#"
#define STR(x) #x
#define WRAP(x) x
#define FORWARD(x) STR( x )
#define CONSTANT STR(a == 2)
var/const/wrapped = WRAP( STR( a == 2 ) )
var/const/forwarded = FORWARD(0x10 + 1.50)
var/const/constant = WRAP(CONSTANT)
"#).unwrap();
    let ctx = Context::default();
    let mut pp = Preprocessor::new(&ctx, main).unwrap();
    pp.set_compact_tokens(true);
    let tree = Parser::new(&ctx, IndentProcessor::new(&ctx, pp.by_ref())).parse_object_tree();
    assert_eq!(error_count(&ctx), 0, "{:?}", ctx.errors());
    for (name, text) in [("wrapped", "a == 2 "), ("forwarded", "0x10 + 1.50 "), ("constant", "a == 2")] {
        assert_eq!(tree.root().get_value(name).unwrap().constant, Some(Constant::String(text.into())), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_dot_after_a_name_without_a_member_is_ignored() {
    let (ctx, tree, _, _) = compile_files("trailing_dot", &[("main.dme", r#"
/proc/test(x)
	return x.
	return max(x., 1.)
	return x. + 1
	return x.len
	return x ? x. : 1
	x.
	test()
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let code = tree.root().get_proc("test").unwrap().code.clone().unwrap();
    assert_eq!(code.len(), 7);
    let returned = |index: usize| match &code[index].elem {
        Statement::Return(Some(value)) => value.clone(),
        other => panic!("expected a return, got {other:?}"),
    };
    let follows = |index: usize| match &*returned(index) {
        Expression::Base { follow, .. } => follow.len(),
        other => panic!("unexpected expression {other:?}"),
    };
    assert_eq!((follows(0), follows(3)), (0, 1));
    assert!(matches!(&*returned(2), Expression::BinaryOp { op: BinaryOp::Add, .. }));
    assert!(matches!(&*returned(4), Expression::TernaryOp { .. }));

    for bad in ["x .", "x[1].", "test().", "\"a\".", "(x).", "x.(1)", "x. .", "x?.", "x. 5", "1.5.", "x.?5:6"] {
        let (ctx, _, _, _) = compile_files("trailing_dot_bad", &[("main.dme", &format!("/proc/test(x)\n\treturn {bad}\n"))]);
        assert_ne!(error_count(&ctx), 0, "accepted {bad:?}");
    }
}

#[test]
fn indexed_members_relative_procs_and_inheritance_survive_image_reload() {
    use std::fmt::Write;
    let mut source = String::from("/datum/Base\n/datum/Base/Sub\n/datum/Base/Sub/Leaf\n");
    for i in 0..96 {
        writeln!(source, "/datum/Base/var/const/v{i} = {i}\n/datum/Base/proc/p{i}()\n    return v{i}").unwrap();
    }
    source.push_str(r#"
/datum/Base/proc/relative(arg = /datum/Base:Leaf)
    var/local = /datum/Base:Leaf
    local = /datum/Base:Leaf
    return /datum/Base:Leaf
/datum/Other
    parent_type = /datum/Base
    var/const/derived = v95 + 1
"#);
    let (ctx, tree, _, _) = compile_files("indexed_members", &[("main.dme", &source)]);
    assert_eq!(error_count(&ctx), 0, "{:?}", ctx.errors());
    let image = tree.compiled_image().unwrap();
    let restored = ObjectTree::from_compiled_image(&image).unwrap();
    assert_eq!(image, restored.compiled_image().unwrap());
    for t in [&tree, &restored] {
        let other = t.expect("/datum/Other");
        assert_eq!(other.get_value("derived").unwrap().constant, Some(Constant::Float(96.)));
        assert_eq!(other.get_value("v95").unwrap().constant, Some(Constant::Float(95.)));
        assert!(other.get_proc("p95").is_some());
        assert!(other.get_proc("missing").is_none());
        assert_eq!(t.expect("/datum/Base").vars.keys().nth(12).unwrap(), "v12");
        let relative = other.get_proc("relative").unwrap();
        let code = relative.code.as_ref().unwrap();
        let Statement::Return(Some(expr)) = &code[2].elem else { panic!("missing return") };
        for expr in [relative.parameters[0].default.as_ref().unwrap(), &**expr] {
            let Some(Term::Prefab(prefab)) = expr.as_term() else { panic!("missing prefab") };
            assert_eq!(prefab.path[2], (PathOp::Slash, "Sub".to_owned()));
        }
    }
}

#[test]
fn a_dot_or_colon_before_a_block_is_skipped() {
    let source = |mark: &str| format!("/mob\n\t{mark}\n\tvar/a\n/proc/f(x)\n\tif(x) {mark}\n\t\treturn 1\n\telse{mark}\n\t\treturn 2\n\tif(x) {mark} return 3\n");
    for mark in [".", ":"] {
        let (ctx, tree, _, _) = compile_files("block_mark", &[("main.dme", &source(mark))]);
        assert_eq!(error_count(&ctx), 0, "{mark}: {:?}", &*ctx.errors());
        let proc = tree.root().get_proc("f").unwrap();
        let code = proc.code.as_ref().unwrap();
        let [first, second] = code.as_ref() else { panic!("{mark}: {code:?}") };
        for statement in [first, second] {
            let Statement::If { arms, .. } = &statement.elem else { panic!("{mark}: {statement:?}") };
            assert!(matches!(arms[0].1[0].elem, Statement::Return(Some(_))), "{mark}");
        }
    }
    for mark in ["::", ". :", ","] {
        let (ctx, _, _, _) = compile_files("bad_block_mark", &[("main.dme", &source(mark))]);
        assert_ne!(error_count(&ctx), 0, "{mark}");
    }
}

#[test]
fn directive_in_argument_keeps_call_site_definition() {
    let (ctx, tree, _, _) = compile_files("macro_redefined", &[("main.dme", r#"
#define SHIFT(x) ((x) + 1)
var/const/first = SHIFT(
#undef SHIFT
#define SHIFT(x) ((x) + 2)
4)
var/const/second = SHIFT(4)
"#)]);
    assert_eq!(error_count(&ctx), 0, "{:?}", ctx.errors());
    assert_eq!(tree.root().get_value("first").unwrap().constant, Some(Constant::Float(5.)));
    assert_eq!(tree.root().get_value("second").unwrap().constant, Some(Constant::Float(6.)));
}

#[test]
fn lone_names_are_labels_and_unknown_targets_are_errors() {
    let (ctx, tree, _, _) = compile_files("bare_labels", &[("main.dme", r#"
/proc/jump(x)
    x
    goto done
    again
        break again
    done
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let jump = tree.root().get_proc("jump").unwrap();
    let labels: Vec<_> = jump.code.as_ref().unwrap().iter().filter_map(|statement| match &statement.elem {
        Statement::Label { name, block } => Some((name.as_str(), block.len())),
        _ => None,
    }).collect();
    assert_eq!(labels, [("x", 0), ("again", 1), ("done", 0)]);

    for target in ["goto", "break", "continue"] {
        let source = format!("/proc/a()\n\t{target} typo\n/proc/b()\n\ttypo:\n");
        let (ctx, _, _, _) = compile_files("unknown_label", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 1, "{target}: {:?}", &*ctx.errors());
    }
}

#[test]
fn label_colon_can_lead_touch_a_brace_or_follow_a_jump_target() {
    let (ctx, tree, _, _) = compile_files("label_forms", &[("main.dme", r#"
/proc/jump()
    :lead
    :both:
    :block
        return
    tight:{return}
    if(1) goto lead:
    while(1)
        break(both)
    goto tight:
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let jump = tree.root().get_proc("jump").unwrap();
    let labels: Vec<_> = jump.code.as_ref().unwrap().iter().filter_map(|statement| match &statement.elem {
        Statement::Label { name, block } => Some((name.as_str(), block.len())),
        _ => None,
    }).collect();
    assert_eq!(labels, [("lead", 0), ("both", 0), ("block", 1), ("tight", 1)]);

    for line in [": b\n\tgoto b", ":a()", "goto :a", "goto a()", "goto()"] {
        let source = format!("/proc/f()\n\ta:\n\t{line}\n");
        let (ctx, _, _, _) = compile_files("bad_label", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "{line}");
    }
}

#[test]
fn var_and_set_take_a_block_a_list_or_only_the_next_line() {
    let (ctx, tree, _, _) = compile_files("var_set_blocks", &[("main.dme", r#"
/datum/a
    var
    first = 1
    second = 2
/proc/f()
    set
        name = "x"
        hidden = 1
    set desc = "y", src in view()
    var/{a = 1; b}
    var
    c = 3
    c = 4
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let datum = tree.expect("/datum/a");
    assert!(datum.get_value("first").is_some());
    assert!(datum.get_var_declaration("first").is_some());
    assert!(datum.get_var_declaration("second").is_none());
    let proc = tree.root().get_proc("f").unwrap();
    let code = proc.code.as_ref().unwrap();
    let settings = code.iter().filter(|s| matches!(s.elem, Statement::Setting { .. })).count();
    assert_eq!(settings, 4);
    assert!(matches!(&code[4].elem, Statement::Vars(vars) if vars.len() == 2));
    assert!(matches!(code[5].elem, Statement::Var(_)));
    assert!(matches!(code[6].elem, Statement::Expr(_)));

    for line in ["var\n\treturn", "var\n\tif(1) return", "var\n\tworld.log << 1", "var", "var/{a, b}", "set", "set\n\treturn",
        "set {name = \"a\", desc = \"b\"}", "set name = \"a\", 5", "set name = \"a\","] {
        let source = format!("/proc/f()\n\t{line}\n");
        let (ctx, _, _, _) = compile_files("bad_var_set", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "{line}");
    }
}

#[test]
fn definitions_of_a_proc_keep_their_source_order() {
    let (ctx, tree, _, _) = compile_files("definition_order", &[("main.dme", r#"/datum/a/f()
    return 1
/datum/a/proc/f()
    return 2
/datum/a/f()
    return 3
/g()
    return 1
/proc/g()
    return 2
/g()
    return 3
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let lines = |ty: &str, name: &str| -> Vec<u32> {
        tree.find(ty).unwrap().get().procs[name].value.iter().map(|v| v.location.line).collect()
    };
    assert_eq!(lines("/datum/a", "f"), [1, 3, 5]);
    let g = &tree.root().get().procs["g"].value;
    assert_eq!(g.iter().map(|v| v.location.line).collect::<Vec<_>>(), [9]);
}

#[test]
fn declaration_groups_preserve_depth_first_order_and_parent_cycles_terminate() {
    let (ctx, tree, _, _) = compile_files("groups_cycles", &[("main.dme", r#"
/datum/Parent
    var/first = 1
    var/second = 2
/datum/Other/var/third = 3
/datum/Parent/var/fourth = 4
/datum/A
    parent_type = /datum/B
/datum/B
    parent_type = /datum/A
"#)]);
    let parent = tree.expect("/datum/Parent");
    let first = parent.get_value("first").unwrap().declaration_order;
    let second = parent.get_value("second").unwrap().declaration_order;
    let fourth = parent.get_value("fourth").unwrap().declaration_order;
    let third = tree.expect("/datum/Other").get_value("third").unwrap().declaration_order;
    assert!(first < second && second < fourth && fourth <= parent.declaration_end);
    assert!(parent.declaration_end < third);
    assert_eq!(error_count(&ctx), 1, "{:?}", ctx.errors());
    assert!(ctx.errors().iter().any(|e| e.description().contains("parent_type cycle")));
    assert!(tree.expect("/datum/B").get_proc("absent").is_none());
}

#[test]
fn a_slash_may_follow_a_variable_name() {
    let (ctx, tree, _, _) = compile_files("name_slash", &[("main.dme", r#"
/proc/test(var/obj/instance/, mob/living/ as mob, plain/)
	var/obj/x/
	var/
		y/
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let test = tree.root().get_proc("test").unwrap();
    let parameters: Vec<_> = test.parameters.iter().map(|p| (p.name.as_str(), p.var_type.type_path.join("/"))).collect();
    assert_eq!(parameters, [("instance", "obj".into()), ("living", "mob".into()), ("plain", "".into())]);

    let (ctx, _, _, _) = compile_files("name_missing", &[("main.dme", "/proc/test()\n\tvar/\n\treturn\n")]);
    assert_ne!(error_count(&ctx), 0);
}
