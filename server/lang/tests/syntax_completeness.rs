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

    // Unclosed macro calls (including line-continued #endif) report clean errors without panicking.
    for bad in [
        "#define SAME(x) x\n#if 0\n#elif SAME(1\n#endif\n",
        "#define F(x) x\n#if 0\n#elif F(1 \\\n#endif\n",
        "#define F(x) x\n#if 1\n#if 0\n#elif F(1 \\\n#endif\n#endif\n",
        "#define F(x) x\n#if F(1 \\\n#endif\n",
        "#define F(x) x\n#if 0\n#elif F(1 \\\n#endif)\n",
    ] {
        let (ctx, _, _, _) = compile_files("elif_macro_open", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad:?}");
    }

    // Skipped #elif branches after an already-taken branch must not expand macros or evaluate conditions.
    let (ctx, tree, _, _) = compile_files("elif_skipped_after_taken", &[("main.dme", r#"
#define F(x) x
#ifndef UNDEF_M
/var/ok_ifndef = 1
#elif UNDEF_M >= 2
/var/bad_ifndef = 1
#endif
#if 1
/var/ok_arity = 1
#elif F(1, 2)
/var/bad_arity = 1
#endif
#if 1
/var/ok_unclosed = 1
#elif F(1
/var/bad_unclosed = 1
#endif
#if 1
/var/ok_undef_call = 1
#elif NO_SUCH_MACRO(1)
/var/bad_undef_call = 1
#endif
#if 1
/var/ok_syntax = 1
#elif 1 + + *
/var/bad_syntax = 1
#endif
#if 0
#elif 1
/var/ok_chain = 1
#elif 0
/var/bad_chain1 = 1
#elif F(1, 2)
/var/bad_chain2 = 1
#endif
#if 1
/var/ok_cont = 1
#elif 1 \
	+ UNDEF_M /* multi
#endif
*/ + F(1, 2)
/var/bad_cont = 1
#endif
#if 1
/var/ok_empty = 1
#elif
/var/bad_empty = 1
#endif
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    for ok in ["ok_ifndef", "ok_arity", "ok_unclosed", "ok_undef_call", "ok_syntax", "ok_chain", "ok_cont", "ok_empty"] {
        assert!(tree.root().get_value(ok).is_some(), "missing {ok}");
    }
    for bad in ["bad_ifndef", "bad_arity", "bad_unclosed", "bad_undef_call", "bad_syntax", "bad_chain1", "bad_chain2", "bad_cont", "bad_empty"] {
        assert!(tree.root().get_value(bad).is_none(), "unexpected {bad}");
    }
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
        ("main.dme", concat!(
            "#include \"[0.01]Roll.dm\"\n",
            "#include \"d[1]/a[2][b.dm].dm\"\n",
            "#include \"a[b]].dm\"\n",
            "#include \"a[[b]]].dm\"\n",
            "#include \"a]b[c].dm\"\n",
            "#include \"dir\\[a[b].dm\"\n",
            "#include \"dir\\\\[a].dm\"\n",
            "#include \"[a]\\\nb.dm\"\n",
            "#include \"[a]\\\r\n  c.dm\"\n",
            "#include \"a\\\n[d].dm\"\n",
            "#include \"a[b\\]c].dm\"\n",
            "#include \"a[b\\[c].dm\"\n",
            "#include \"dir\\n[a].dm\"\n",
            "#include \"map.dmp\"\n",
            "/proc/last()\n",
        )),
        ("[0.01]Roll.dm", "/proc/rolled()\n"),
        ("d[1]/a[2][b.dm].dm", "/proc/nested()\n"),
        ("a[b]].dm", "/proc/extra_close()\n"),
        ("a[[b]]].dm", "/proc/nested_extra_close()\n"),
        ("a]b[c].dm", "/proc/leading_close()\n"),
        ("dir/[a[b].dm", "/proc/sep_escaped_open()\n"),
        ("dir/[a].dm", "/proc/double_sep()\n"),
        ("[a]b.dm", "/proc/cont_lf()\n"),
        ("[a]c.dm", "/proc/cont_crlf()\n"),
        ("a[d].dm", "/proc/cont_before()\n"),
        ("a[b/]c].dm", "/proc/escaped_close_inside()\n"),
        ("a[b/[c].dm", "/proc/escaped_open_inside()\n"),
        ("dir/n[a].dm", "/proc/sep_before_n()\n"),
        ("map.dmp", ""),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    for name in [
        "rolled", "nested", "extra_close", "nested_extra_close", "leading_close",
        "sep_escaped_open", "double_sep", "cont_lf", "cont_crlf", "cont_before",
        "escaped_close_inside", "escaped_open_inside", "sep_before_n", "last",
    ] {
        assert!(tree.root().get_proc(name).is_some(), "{name}");
    }

    for (src, file) in [
        ("#include \"[Roll.dm\"\n", "[Roll.dm"),
        ("#include \"]a[.dm\"\n", "]a[.dm"),
        ("#include \"][][.dm\"\n", "][][.dm"),
        ("#include \"a]b[c]d[e.dm\"\n", "a]b[c]d[e.dm"),
        ("#include \"a[[b].dm\"\n", "a[[b].dm"),
        ("#include \"dir/[a\\].dm\"\n", "dir/[a/].dm"),
        ("#include \"dir\\\\[a.dm\"\n", "dir/[a.dm"),
        ("#include \"a[[b\\]].dm\"\n", "a[[b/]].dm"),
        ("#include \"[a\\\nb].dm\"\n", "[ab].dm"),
    ] {
        let (ctx, _, _, _) = compile_files("include_open_bracket", &[("main.dme", src), (file, "/proc/rolled()\n")]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {src:?}");
    }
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
#if 0xFF000000 > 0 && 0x1FFFFFFFF > 0xFFFFFFFF && 0x00000000100000000 == 0 && 0x00000000123456789 == 0x23456789 && 0x00000000FFFFFFFF00000005 == 5
/var/const/hex = 0x123456789
/var/const/hex_f64 = 0x01000001FFFFFFFF
#endif
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    for name in ["constants", "version", "undefined"] {
        assert!(tree.root().get_value(name).is_some(), "{name}");
    }
    assert_eq!(tree.root().get_value("hex").unwrap().constant, Some(Constant::Float(1_311_768_499_227_459_584.0)));
    assert_eq!(tree.root().get_value("hex_f64").unwrap().constant, Some(Constant::Float(72_057_602_627_862_528.0)));

    // `#undef DM_VERSION` and `#define DM_VERSION` must emit 0 warnings and keep `#pragma compatibility` working.
    let (ctx, tree, _, _) = compile_files("dm_version_lifecycle", &[("main.dme", r#"
#undef DM_VERSION
#ifndef DM_VERSION
#if DM_VERSION == 516
/var/const/after_undef = DM_VERSION
#endif
#endif
#pragma compatibility 515
#ifndef DM_VERSION
#if DM_VERSION == 515
/var/const/compat_515 = DM_VERSION
#endif
#endif
#define DM_VERSION 999
#ifdef DM_VERSION
#if DM_VERSION == 999
/var/const/user_def = DM_VERSION
#endif
#endif
#pragma compatibility 516
/var/const/still_user = DM_VERSION
#undef DM_VERSION
#ifndef DM_VERSION
#if DM_VERSION == 516
/var/const/restored = DM_VERSION
#endif
#endif
"#)]);
    assert!(ctx.errors().is_empty(), "expected 0 errors and 0 warnings, got: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("after_undef").unwrap().constant, Some(Constant::Float(516.0)));
    assert_eq!(tree.root().get_value("compat_515").unwrap().constant, Some(Constant::Float(515.0)));
    assert_eq!(tree.root().get_value("user_def").unwrap().constant, Some(Constant::Float(999.0)));
    assert_eq!(tree.root().get_value("still_user").unwrap().constant, Some(Constant::Float(999.0)));
    assert_eq!(tree.root().get_value("restored").unwrap().constant, Some(Constant::Float(516.0)));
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
fn directives_work_anywhere_on_a_line() {
    let (ctx, tree, _, _) = compile_files("mid_line_directives", &[("main.dme", r#"
#if 0
/var/dead = 1 #endif
/var/a = 1; #if 0
/var/skipped = 1
	isn't
#else 1
/var/b = 1
#endif b
/var/c = 1 + \
#if 1
2
#elif NOSUCH(
#endif
#if 1
/var/open = 1
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    for (name, exists) in [("dead", false), ("a", true), ("skipped", false), ("b", true), ("c", true), ("open", true)] {
        assert_eq!(tree.root().get_value(name).is_some(), exists, "{name}");
    }

    let (ctx, _, _, _) = compile_files("open_dead_branch", &[("main.dme", "#if 1\n#else\n/var/x\n")]);
    assert_eq!(error_count(&ctx), 1);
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
    for body in [
        "return (x ? 1 :)",
        "x = \"[x ? 1 :]\"",
        "x = list(x ? 1 :, x ? 2 :)",
        "x = x ? 1 :",
        "if(x) {x = x ? 1 :}",
        "if(1) { . = x ? 1 :;; }",
        ". = x ? 1 :;;",
        "x = x[x ? 1 :]",
    ] {
        let source = format!("/proc/test(x)\n\t{body}\n");
        let (ctx, _, _, _) = compile_files("empty_else", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 0, "{body}: {:?}", &*ctx.errors());
    }
    // Trailing `;` at EOF (both with and without newline) and semicolon-terminated macros.
    for source in [
        "/proc/f(x)\n\t. = x ? 1 :;",
        "/proc/f(x)\n\t. = x ? 1 :;\n",
        "var/ga = 0 ? 1 :;",
        "var/ga = 0 ? 1 :;\n",
        "#define M(x) . = x ? 1 :;\n/proc/f(x)\n\tM(x);\n",
    ] {
        let (ctx, _, _, _) = compile_files("empty_else_eof", &[("main.dme", source)]);
        assert_eq!(error_count(&ctx), 0, "{source}: {:?}", &*ctx.errors());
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

    for bad in [
        "/proc/a()\n\tvar/x, /list/y\n",
        "/proc/a()\n\tvar/x, /datum/y\n",
        "/proc/a()\n\tvar/x, /var = 2\n",
        "/proc/a()\n\tvar/x, /var b = 2\n",
        "/proc/a()\n\tvar/x, /var/ = 2\n",
        // Commas inside `var` / `var/<prefix>` blocks are rejected by BYOND.
        "/datum/d\n\tvar/tmp\n\t\ta = 1, b = 2\n",
        "/datum/d\n\tvar\n\t\ta = 1, b = 2\n",
        "/datum/d\n\tvar { a = 1, b = 2 }\n",
        "/mob/var/tmp\n\ta = 1, b = 2\n",
        "/proc/f()\n\tvar/static\n\t\ta = 1, b = 2\n",
        "/proc/f()\n\tvar\n\t\ta = 1, b = 2\n",
        "/proc/f()\n\tvar { a = 1, b = 2 }\n",
    ] {
        let (ctx, _, _, _) = compile_files("var_list_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }

    // Optional `/var/...` after `,` works in global, datum (declares global), and proc (declares global) scopes.
    let (ctx, tree, _, _) = compile_files("var_list_slash_var", &[("main.dme", r#"
var/ga = 1, /var/list/gb = list(2), gc = 3
/datum/d
	var/da = 1, /var/list/g_datum = list(2), dc = 3
/proc/f()
	var/pa = 1, /var/list/g_proc = list(2)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(shape(&tree.root().get_var_declaration("gb").unwrap().var_type), ("list".into(), false, false));
    assert_eq!(shape(&tree.root().get_var_declaration("g_datum").unwrap().var_type), ("list".into(), false, false));
    assert_eq!(shape(&tree.root().get_var_declaration("g_proc").unwrap().var_type), ("list".into(), false, false));
    let d = tree.expect("/datum/d");
    assert!(d.get_var_declaration("da").is_some());
    assert!(d.get_var_declaration("dc").is_some());
    assert!(d.get_var_declaration("g_datum").is_none());

    // Malformed `, var` must not inject a synthetic `<error>` var into the tree or proc locals.
    let (ctx, tree, _, _) = compile_files("var_list_malformed_member", &[("main.dme", "/datum/d\n\tvar/a = 1, var = 2\n")]);
    assert_ne!(error_count(&ctx), 0);
    assert!(tree.expect("/datum/d").get_var_declaration("<error>").is_none());

    let (ctx, tree, _, _) = compile_files("var_list_malformed_local", &[("main.dme", "/proc/f()\n\tvar/a = 1, var = 2\n")]);
    assert_ne!(error_count(&ctx), 0);
    let f_proc = tree.root().get_proc("f").unwrap();
    let f_code = f_proc.code.as_ref().unwrap();
    match &f_code[0].elem {
        Statement::Var(v) => assert_eq!(v.name.as_str(), "a"),
        Statement::Vars(vs) => assert!(vs.iter().all(|v| v.name.as_str() != "<error>")),
        other => panic!("unexpected stmt: {other:?}"),
    }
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
/proc/foo()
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
	return /.proc/foo
	return /.mob/frozen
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
    assert_eq!([path(3), path(4), path(5)], ["/mob/frozen/foo", ".", "operator"]);
    assert_eq!([path(6), path(7)], ["/proc/foo", "/mob/frozen"]);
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
fn a_relative_path_finds_library_procs_but_no_engine_procs() {
    for (path, found) in [
        ("/regex.proc/Replace", true), ("/regex:Replace", true), ("/regex:proc/Replace", true),
        ("/icon.proc/Blend", true), ("/icon:Blend", true), ("/matrix.proc/Turn", true),
        ("/generator.proc/Rand", true), ("/database/query.proc/Error", true), ("/database/query.proc/Clear", true),
        ("/matrix.proc/New", false), ("/image.New", false),
        ("/vector.proc/Dot", false), ("/mob.proc/Move", false), ("/list.proc/Add", false), ("/world.proc/Reboot", false),
    ] {
        let source = format!("/regex/Replace()\n\treturn /regex.Replace\n/proc/test()\n\treturn {path}\n");
        let (ctx, _, _, _) = compile_files("library_procs", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx) == 0, found, "{path}: {:?}", &*ctx.errors());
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
fn for_loops_take_any_assignable_target() {
    for (header, list) in [
        (". in L", true), (".", true), (".[1] in L", true), (".in L", true),
        ("H.idx in L", true), ("L[2] in L", true), ("H?.idx as num in L", true), ("H.idx", true),
        ("H.idx as obj", true), (". as obj", true), ("H.idx;", true), ("H.idx,", true),
        ("H.idx as obj;", true), ("H.idx as obj,", true),
        ("::gg in L", true), ("*ptr in L", true), ("..().idx in L", true),
        (". = 1 to 3", false), (".=1 to 2", false), ("::gg = 1 to 2", false), ("*ptr = 1 to 2", false),
        ("L[1] in 3 to 1 step -1", false), ("var/x in 1 to 5;", false),
    ] {
        let source = format!("/var/gg\n/proc/f(H, list/L, ptr)\n    for({header})\n        world.log << 1\n");
        let (ctx, tree, _, _) = compile_files("for_targets", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 0, "{header}: {:?}", &*ctx.errors());
        let block = tree.root().get().procs["f"].main_value().code.clone().unwrap();
        assert_eq!(matches!(block[0].elem, Statement::ForList(_)), list, "{header}");
        assert_eq!(matches!(block[0].elem, Statement::ForRange(_)), !list, "{header}");
    }

    // Relative-path static field target via TightDot.
    let (ctx, tree, _, _) = compile_files("for_target_rel_static", &[("main.dme", r#"
/datum/h/sub
    var/static/sub_shared
/datum/h/proc/f(list/L)
    for(.sub::sub_shared in L)
        world.log << .sub::sub_shared
"#)]);
    assert_eq!(error_count(&ctx), 0, "{:?}", &*ctx.errors());
    assert!(matches!(tree.expect("/datum/h").get_proc("f").unwrap().code.as_ref().unwrap()[0].elem, Statement::ForList(_)));

    // Key/value targets (including TightDot `,`, trailing separators, and C syntax).
    for (prefix, header) in [
        ("", "., H.idx in L"),
        ("", "H.idx, . in L"),
        ("", "L[1], L[2] in L;"),
        ("", "L[1], L[2] in L,"),
        ("", "var/k, H.idx in L"),
        ("#pragma syntax C for\n", "var/k, H.idx in L"),
        ("#pragma syntax C for\n", "var/k, H.idx in L;"),
    ] {
        let source = format!("{prefix}/proc/f(H, list/L)\n    for({header})\n        world.log << 1\n");
        let (ctx, tree, _, _) = compile_files("for_kv_targets", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 0, "{header}: {:?}", &*ctx.errors());
        let block = tree.root().get().procs["f"].main_value().code.clone().unwrap();
        assert!(matches!(block[0].elem, Statement::ForKeyValue(_)), "{header}: {:?}", block[0]);
    }

    // Valid 3-slot loops using `in` in slot 1 or slot 2 must rewind to ForLoop.
    for (prefix, header) in [
        ("", "H.idx in S, i < 3, i++"),
        ("", "H.idx, i in S, i++"),
        ("", "var/k, i in S, i++"),
        ("", "i, i in S, i++"),
        ("", "var/k, H.idx in S, k++"),
        ("#pragma syntax C for\n", "H.idx in S; i < 3; i++"),
        ("#pragma syntax C for\n", "H.idx; i in S; i++"),
    ] {
        let source = format!("{prefix}/proc/f(H, list/S, i)\n    for({header})\n        world.log << i\n");
        let (ctx, tree, _, _) = compile_files("for_3slot_in", &[("main.dme", &source)]);
        assert_eq!(error_count(&ctx), 0, "{header}: {:?}", &*ctx.errors());
        let block = tree.root().get().procs["f"].main_value().code.clone().unwrap();
        assert!(matches!(block[0].elem, Statement::ForLoop { .. }), "{header}: {:?}", block[0]);
    }

    // Non-assignable 1-slot `in` targets and malformed headers must error.
    for (prefix, header) in [
        ("", "1 in L"),
        ("", "\"a\" in L"),
        ("", "g() in L"),
        ("", "H.idx + 1 in L"),
        ("", "(1 + 2) in L"),
        ("", "H.idx++ in L"),
        ("", "initial(H.idx) in L"),
        ("", "1 in L;"),
        ("", "1 in L,"),
        ("", "H.idx as /obj in L"),
        ("", "H.idx as /obj"),
        ("", "H.idx in"),
        ("#pragma syntax C for\n", "H.idx,"),
        ("#pragma syntax C for\n", "var/k, H.idx in L,"),
    ] {
        let source = format!("{prefix}/proc/g()\n    return 1\n/proc/f(H, list/L)\n    for({header})\n        world.log << 1\n");
        let (ctx, _, _, _) = compile_files("for_target_bad", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {prefix}{header}");
    }

    // Speculative rewind must not duplicate `member_parameter_uses` errors on 3-slot loops.
    let (ctx, _, _, _) = compile_files("for_rewind_member_uses", &[("main.dme", r#"
/proc/f(nosuch.H)
    for(H.idx = 0, H.idx < 2, H.idx++)
        world.log << 1
"#)]);
    assert_eq!(error_count(&ctx), 3, "expected exactly 3 errors (one per H), got: {:?}", &*ctx.errors());
}

#[test]
fn for_slot_blocks_accept_non_block_statements_and_braced_conditions() {
    let source = |init: &str, cond: &str, step: &str| format!(
        "/proc/g(a, b)\n\treturn a + b\n/proc/f()\n\tvar/i\n\tvar/j\n\touter:\n\t\tfor({init},{cond},{step})\n\t\t\ti += 0\n\tdone:\n"
    );
    for (init, cond, step) in [
        ("i=0", "i<4", "{i++;j+=3}"),
        ("i=0", "i<4", "{i++;}"),
        ("{i=1;j=2}", "i<4", "i++"),
        ("i=0", "i<4", "{\n\ti++\n\tj++}"),
        ("i=0", "i<4", "{i++ j++}"),
        ("i=0", "i<4", "{g(1,\n2) j++}"),
        ("{var/a=0; var/b=10}", "{a < 4}", "{a++; b++}"),
        ("{var/a=0; var/b=10}", "{a < 4;}", "{var/k = 2 a++ b += k}"),
        ("i=0", "{}", "{i++; break}"),
        ("i=0", "{;}", "{i++; break outer}"),
        ("i=0", "i<4", "{i++; continue outer}"),
        ("i=0", "i<4", "{goto done}"),
        ("i=0", "i<4", "{goto skip; j++; skip: i++}"),
        ("i=0", "i<4", "{lbl: i++}"),
        ("{del(i); i=0}", "i<4", "{del i; i++}"),
        ("{set name = \"x\"; i=0}", "i<4", "{CRASH(\"boom\"); i++}"),
        ("{throw 1}", "i<4", "{return 42}"),
    ] {
        let (ctx, tree, _, _) = compile_files("for_block_ok", &[("main.dme", &source(init, cond, step))]);
        assert_eq!(error_count(&ctx), 0, "{init} | {cond} | {step}: {:?}", &*ctx.errors());
        let proc = tree.root().get_proc("f").unwrap();
        assert!(matches!(&proc.code.as_ref().unwrap()[2].elem,
            Statement::Label { block, .. } if matches!(&block[0].elem, Statement::ForLoop { .. })),
            "{init} | {cond} | {step}");
    }
    // Verify `del` and `CRASH` parse as dedicated statements, not `Term::Call`, and `lbl: i++` as `Statement::Label`.
    let (ctx, tree, _, _) = compile_files("for_block_ast", &[("main.dme", r#"
/proc/f()
	for(var/i = 0, i < 2, {del(i); CRASH("boom"); lbl: i++})
		i += 0
"#)]);
    assert_eq!(error_count(&ctx), 0, "{:?}", &*ctx.errors());
    let f_proc = tree.root().get_proc("f").unwrap();
    let Statement::ForLoop { inc: Some(inc), .. } = &f_proc.code.as_ref().unwrap()[0].elem else {
        panic!("expected ForLoop");
    };
    let Statement::Block(stmts) = inc.as_ref() else { panic!("expected Block in inc, got {inc:?}") };
    assert!(matches!(stmts[0].elem, Statement::Del(_)), "{:?}", stmts[0]);
    assert!(matches!(stmts[1].elem, Statement::Crash(Some(_))), "{:?}", stmts[1]);
    assert!(matches!(stmts[2].elem, Statement::Label { ref name, .. } if name == "lbl"), "{:?}", stmts[2]);

    // Disallowed forms inside braced slots and 1-clause `for({ ... })`.
    for (init, cond, step) in [
        ("i=0", "i<4", "{i++,j++}"),
        ("{var/a=0, b=1}", "a<4", "a++"),
        ("i=0", "i<4", "{i++"),
        ("i=0", "i<4", "{if(i) j++}"),
        ("i=0", "i<4", "{for(var/k in 1 to 1) j++}"),
        ("i=0", "i<4", "{while(0) j++}"),
        ("i=0", "i<4", "{do j++ while(0)}"),
        ("i=0", "i<4", "{switch(i) { if(0) j++ }}"),
        ("i=0", "i<4", "{spawn(0) j++}"),
        ("i=0", "i<4", "{try { j++ } catch {}}"),
        ("i=0", "i<4", "{{j++}}"),
        ("i=0", "{j++; i<4}", "i++"),
        ("i=0", "i<4", "i++;j++"),
    ] {
        let (ctx, _, _, _) = compile_files("bad_for_block", &[("main.dme", &source(init, cond, step))]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {init} | {cond} | {step}");
    }
    let (ctx, _, _, _) = compile_files("bad_for_1clause", &[("main.dme", "/proc/f()\n\tvar/i\n\tfor({i=1; i<3})\n\t\tbreak\n")]);
    assert_ne!(error_count(&ctx), 0, "1-clause for({{...}}) must fail");
    // Error recovery inside braced slot should not cascade into subsequent statements.
    let (ctx, tree, _, _) = compile_files("for_slot_recovery", &[("main.dme", r#"
/proc/f()
	var/i = 0
	for(i = 0, i < 2, {if(i) i++})
		i++
	return i
"#)]);
    assert_eq!(error_count(&ctx), 1, "errors: {:?}", &*ctx.errors());
    assert!(matches!(tree.root().get_proc("f").unwrap().code.as_ref().unwrap().last().unwrap().elem, Statement::Return(Some(_))));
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
fn a_backslash_puts_any_character_into_a_name() {
    let (ctx, tree, _, _) = compile_files("escaped_names", &[("main.dme", r#"
#define NAME\+X 1
#ifdef NAME\+X
/datum/raw
#endif
#define F 5
#define JOIN(name) /proc/get_##name() { return #name }
JOIN(x\+y)
/datum/a\-b
    var/v\tw = \F
    verb/Ki\-\Blast(m\/n)
        return m\/n \+ 1
    proc/\+\1_Strength()
        i\f(1) return n\ull
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.find("/datum/raw").is_some());
    assert!(tree.root().get_proc("get_x+y").is_some());
    let ty = tree.expect("/datum/a-b");
    assert!(ty.get_value("v\tw").is_some());
    assert_eq!(ty.get_proc("Ki-Blast").unwrap().parameters[0].name.as_str(), "m/n");
    let code = ty.get_proc("+1_Strength").unwrap().code.clone().unwrap();
    assert!(matches!(code[0].elem, Statement::If { .. }));

    for bad in [r"return (1 \+2)", r"return \(x)", "return \\\"x\""] {
        let source = format!("/proc/f(x)\n\t{bad}\n");
        let (ctx, _, _, _) = compile_files("escaped_names_bad", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "accepted {source:?}");
    }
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

    // PR #54 regression cases: macros, backslash continuations, touching keywords,
    // `.proc/`/`.verb/` prefabs, `. to`/`. as`, `..()`, standalone `.`/`:` lines/blocks,
    // var-block separators, declaration block headers, and `lbl:.`.
    let (ctx, tree, _, _) = compile_files("block_mark_extended", &[("main.dme", r#"
#define GUARD(c, b) if(c): b
#define DOT_MACRO(x) if(x): . = 5
/
	datum
		sub1
			var
				.
				a = 1
				:
				b = 2
/datum/sub1
	.
		var/c = 3
	:
		var/d = 4
	/
		datum/sub2
			var/e = 5
/proc/foo()
	return 1
/verb/vfoo()
	return 1
/proc/g()
	return 2
/datum/base/proc/sup(x)
	return "SUP"
/datum/base/child/sup(x)
	if(x): ..()
	if(x). ..()
/proc/edge_cases(x)
	var
		.
		a = 1
		:
		b = 2
	GUARD(x, return 1)
	GUARD(x, a = 9)
	DOT_MACRO(x)
	if(x) : \
		return 1
	if(x): \
		a = 9
	if(x):return 1
	else:return 2
	if(x):break
	if(x):continue
	if(x):goto done
	if(x):set name = "a"
	if(x) .proc/foo == /proc/foo
	if(x) .verb/vfoo
	if(x) . to 5
	if(x) . as num
	if(x) .g()
	if(x).return 7
	if(x) . a = 7
	:
	.
	:
		. += 1
	.
		. += 2
	: { . += 3 }
	. { . += 4 }
	switch(x)
		.
		if(1)
			return 1
		:
		else
			return 2
	lbl:.
		return 42
	done:
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.expect("/datum/sub1").get_var_declaration("a").is_some());
    assert!(tree.expect("/datum/sub1").get_var_declaration("c").is_some());
    assert!(tree.expect("/datum/sub1").get_var_declaration("d").is_some());
    assert!(tree.expect("/datum/sub2").get_var_declaration("e").is_some());
    // Verify `if(x) .proc/foo == /proc/foo` parsed `.proc/foo` as Term::Prefab, not BinaryOp::Div.
    let edge_proc = tree.root().get_proc("edge_cases").unwrap();
    let edge = edge_proc.code.as_ref().unwrap();
    let has_dot_proc_prefab = edge.iter().any(|s| match &s.elem {
        Statement::If { arms, .. } => match &arms[0].1.first().map(|st| &st.elem) {
            Some(Statement::Expr(expr)) => matches!(&**expr, Expression::BinaryOp { op: BinaryOp::Eq, lhs, .. }
                if matches!(lhs.as_term(), Some(Term::Prefab(p)) if p.path.first().map(|(_, name)| name.as_str()) == Some("proc"))),
            _ => false,
        },
        _ => false,
    });
    assert!(has_dot_proc_prefab, "expected `.proc/foo` to parse as Term::Prefab");

    // Rejected declaration separator pairs and over-accepted `skip_block_mark()` forms.
    for bad in [
        "/ /\n",
        ". /\n",
        ": /\n",
        "/proc/f(x)\n\tif(x) : lbl\n\t\treturn 1\n",
        "/proc/f(x)\n\tif(x) : lbl:\n\t\t. += 1\n",
        "/proc/f(x)\n\tif(x) . lbl:\n\t\t. += 1\n",
        "/proc/f(x)\n\tvar/a = 1\n\tif(x) .a = 7\n",
        "#define M(x) if(x) .a = 7\n/proc/f(x)\n\tvar/a = 1\n\tM(x)\n",
        "/proc/f(x)\n\tif(x): spawn(0) return 1\n",
        "/proc/f(x)\n\tif(x). spawn(0) return 1\n",
        "/proc/f(x)\n\tif(x): throw 1\n",
        "/proc/f(x)\n\tif(x). throw 1\n",
        "/proc/f(x)\n\tif(x): set name = \"a\"\n",
        "/proc/f(x)\n\tif(x). set name = \"a\"\n",
        "/proc/f()\n\ttry . catch return 1\n",
    ] {
        let (ctx, _, _, _) = compile_files("bad_dot_colon", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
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
fn sleep_takes_its_delay_without_parentheses() {
    let is_sleep_call = |stmt: &Statement, arity: usize| match stmt {
        Statement::Expr(e) => matches!(
            &**e,
            Expression::Base { term, follow }
                if follow.is_empty()
                    && matches!(&term.elem, Term::Call(name, args) if name == "sleep" && args.len() == arity)
        ),
        _ => false,
    };

    let (ctx, tree, _, _) = compile_files("bare_sleep", &[("main.dme", r#"
#define NEG -1
/datum/sleep
/datum/rel_host/b
    var/static/C = 1
/datum/rel_host/proc/rel_sleep()
    sleep .b::C
/datum/base/proc/p()
    return 1
/datum/base/child/p()
    sleep ..()
/proc/neg2()
    return -2
/proc/f(sleep, x)
    sleep 2 * 3
    sleep -1
    if(1) sleep world.tick_lag
    else sleep 1
    sleep
    sleep x = 2
    sleep .;
    if(1) {sleep .}
    sleep .+1
    sleep .(1)
    sleep -1.5
    sleep -0x1
    sleep -1e1
    sleep NEG
    for({sleep 1; var/i = 0}, i < 2, {sleep; :sleep 1; .sleep 1; i++})
        :sleep 1
    .sleep 1
    if(1):sleep 1
    if(1).sleep 1
    :sleep
    .sleep
    : sleep(1)
    . sleep(1)
    lbl: sleep(1)
    lbl2:
        sleep 1
    lbl3:; sleep 1
/proc/g(sleep)
    sleep = 3
    sleep.x = 4
    sleep/*hi*/.x = 7
    sleep++
    sleep - neg2()
    sleep -neg2()
    sleep - 1
    sleep -x
    sleep -(1)
    sleep as num
    sleep to 5
/proc/decls() as /datum/sleep
    var
        sleep = 7
    return sleep
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    let f_code = tree.root().get_proc("f").unwrap().code.clone().unwrap();
    assert!(is_sleep_call(&f_code[0].elem, 1), "{:?}", f_code[0]);
    assert!(is_sleep_call(&f_code[1].elem, 1), "{:?}", f_code[1]);
    // Assert both `if` and `else` arms parsed as bare sleep calls.
    match &f_code[2].elem {
        Statement::If { arms, else_arm: Some(else_block) } => {
            assert!(is_sleep_call(&arms[0].1[0].elem, 1), "{:?}", arms[0].1[0]);
            assert!(is_sleep_call(&else_block[0].elem, 1), "{:?}", else_block[0]);
        }
        other => panic!("expected if/else, got {other:?}"),
    }
    // Argumentless bare `sleep` is `sleep()`, not a label.
    assert!(is_sleep_call(&f_code[3].elem, 0), "{:?}", f_code[3]);
    // `sleep x = 2` wraps the assignment in `Term::Expr` so it is not a named call argument.
    match &f_code[4].elem {
        Statement::Expr(e) => match &**e {
            Expression::Base { term, .. } => match &term.elem {
                Term::Call(name, args) if name == "sleep" && args.len() == 1 => {
                    assert!(matches!(args[0].as_term(), Some(Term::Expr(inner)) if matches!(**inner, Expression::AssignOp { op: dm::ast::AssignOp::Assign, .. })), "{:?}", args[0]);
                }
                other => panic!("expected sleep call, got {other:?}"),
            },
            other => panic!("expected Base, got {other:?}"),
        },
        other => panic!("expected Expr, got {other:?}"),
    }
    // Dot/tight-dot/negative/macro bare sleeps.
    for idx in [5, 7, 8, 9, 10, 11, 12] {
        assert!(is_sleep_call(&f_code[idx].elem, 1), "idx={idx}: {:?}", f_code[idx]);
    }
    // `{sleep .}` inside `if(1)`.
    match &f_code[6].elem {
        Statement::If { arms, .. } => assert!(is_sleep_call(&arms[0].1[0].elem, 1), "{:?}", arms[0].1[0]),
        other => panic!("expected if, got {other:?}"),
    }
    // Braced for-loop slots contain bare sleep calls.
    match &f_code[13].elem {
        Statement::ForLoop { init: Some(init), inc: Some(inc), block, .. } => {
            let Statement::Block(init_stmts) = init.as_ref() else { panic!("expected init block") };
            assert!(is_sleep_call(&init_stmts[0].elem, 1), "{:?}", init_stmts[0]);
            let Statement::Block(inc_stmts) = inc.as_ref() else { panic!("expected inc block") };
            assert!(is_sleep_call(&inc_stmts[0].elem, 0), "{:?}", inc_stmts[0]);
            assert!(is_sleep_call(&inc_stmts[1].elem, 1), "{:?}", inc_stmts[1]);
            assert!(is_sleep_call(&inc_stmts[2].elem, 1), "{:?}", inc_stmts[2]);
            assert!(is_sleep_call(&block[0].elem, 1), "{:?}", block[0]);
        }
        other => panic!("expected ForLoop, got {other:?}"),
    }
    // Tight `.sleep 1`, `if(1):sleep 1`, `if(1).sleep 1`, `:sleep`, `.sleep`.
    assert!(is_sleep_call(&f_code[14].elem, 1), "{:?}", f_code[14]);
    for idx in [15, 16] {
        match &f_code[idx].elem {
            Statement::If { arms, .. } => assert!(is_sleep_call(&arms[0].1[0].elem, 1), "{:?}", arms[0].1[0]),
            other => panic!("expected if at {idx}, got {other:?}"),
        }
    }
    assert!(is_sleep_call(&f_code[17].elem, 0), "{:?}", f_code[17]);
    assert!(is_sleep_call(&f_code[18].elem, 0), "{:?}", f_code[18]);
    // Relative-path `sleep .b::C` and parent-call `sleep ..()`.
    let rel_code = tree.expect("/datum/rel_host").get_proc("rel_sleep").unwrap().code.clone().unwrap();
    assert!(is_sleep_call(&rel_code[0].elem, 1), "{:?}", rel_code[0]);
    let child_code = tree.expect("/datum/base/child").get_proc("p").unwrap().code.clone().unwrap();
    assert!(is_sleep_call(&child_code[0].elem, 1), "{:?}", child_code[0]);

    // None of the variable-named-`sleep` statements in `/proc/g` should parse as a `sleep()` call.
    let g_code = tree.root().get_proc("g").unwrap().code.clone().unwrap();
    assert_eq!(
        g_code.iter().filter(|s| is_sleep_call(&s.elem, 0) || is_sleep_call(&s.elem, 1)).count(),
        0,
        "unexpected sleep call in g: {g_code:?}"
    );

    // Rejected bare-sleep forms: label jump, arglist(), tight `:sleep(...)`/`.sleep(...)`,
    // spaced `: sleep`/`. sleep`, inline `lbl: sleep`, and unbraced for-slot bare sleep.
    for bad in [
        "/proc/f()
	sleep
	goto sleep
",
        "/proc/f(list/L)
	sleep arglist(L)
",
        "/proc/f()
	:sleep(1)
",
        "/proc/f()
	.sleep(1)
",
        "/proc/f()
	:sleep (1)
",
        "/proc/f()
	.sleep (1)
",
        "/proc/f()
	:sleep = 5
",
        "/proc/f()
	.sleep = 5
",
        "/proc/f()
	: sleep 1
",
        "/proc/f()
	. sleep 1
",
        "/proc/f()
	if(1): sleep 1
",
        "/proc/f()
	if(1). sleep 1
",
        "/proc/f()
	: sleep
",
        "/proc/f()
	. sleep
",
        "/proc/f()
	lbl: sleep 1
",
        "/proc/f()
	lbl: sleep
",
        "/proc/f()
	for(var/i = 0, i < 1, {: sleep 1; i++})
		continue
",
        "/proc/f()
	for(var/i = 0, i < 1, {. sleep 1; i++})
		continue
",
        "/proc/f()
	for(var/i = 0, i < 1, {lbl: sleep 1; i++})
		continue
",
    ] {
        let (ctx, _, _, _) = compile_files("bare_sleep_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }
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

    for line in [
        ": b\n\tgoto b",
        ":a()",
        "goto :a",
        "goto a()",
        "goto()",
        "goto (a):",
        "goto ((a):)",
        "goto a :",
        "goto (a :)",
        "break :a",
        "continue :a",
        "break(1)",
        "continue(1)",
        "break()",
        "continue()",
        "break a()",
        "continue a()",
        "break (a):",
        "break a :",
        "continue (a):",
        "continue a :",
        ":else\n\t\treturn 1",
        ":if(1) return 1",
        ":for(var/i in 1 to 1) return 1",
        ":while(0) return 1",
        ":do { return 1 } while(0)",
        ":switch(1) { if(1) return 1 }",
        ":try { return 1 } catch {}",
        ":spawn(0) return 1",
        ":del(null)",
        ": /*hi*/b\n\tgoto b",
        ":/*hi*/ b\n\tgoto b",
        ":\tb\n\tgoto b",
        ":\tb:\n\tgoto b",
        ":/*hi*/\tb\n\tgoto b",
        ":\t/*hi*/b\n\tgoto b",
        ": \\\n\tb\n\tgoto b",
        "goto a\t:",
        "goto a/*hi*/ :",
        "goto a/*hi\n*/ :",
        "b :\n\tgoto b",
        "b/*hi*/ :\n\tgoto b",
        "b/*hi\n*/ :\n\tgoto b",
    ] {
        let source = format!("/proc/f()\n\ta:\n\t{line}\n");
        let (ctx, _, _, _) = compile_files("bad_label", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {line}");
    }

    // Macros `#define L : b` and `#define L :\tb` must NOT produce tight leading-colon labels.
    for def in ["#define L : b", "#define L :\tb"] {
        let source = format!("{def}\n/proc/f()\n\tgoto b\n\tL\n");
        let (ctx, _, _, _) = compile_files("bad_macro_space_label", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "{def} must fail");
    }

    // Valid PR #57 forms: `:CRASH`, leading-colon non-block statements, nested parens &
    // trailing colon inside parens, `:/*hi*/b`, backslash-continued colon, `#define L :b`, `#define MARK(x) : ## x`.
    let (ctx, tree, _, _) = compile_files("good_label_extended", &[("main.dme", r#"
#define L :m_lbl
#define MARK2(x) : ## x
/proc/f()
	:CRASH
	:return 1
	:break
	:continue
	:goto end
	:var/x = 5
	:throw 1
	:set name = "hi"
	goto (end:)
	goto ((end))
	goto ((end:))
	goto end/*hi*/:
	goto end/*hi
*/:
	goto end\
	:
	goto end\
	 :
	outer:
		while(1)
			break(outer:)
			continue(outer:)
			break((outer))
			continue((outer))
	goto c_lbl
	:/*hi*/c_lbl
	goto c2_lbl
	c2_lbl/*hi*/:
	goto bs_lbl
	:\
	bs_lbl
	goto bs_cmnt_lbl
	:\
	/*hi*/ bs_cmnt_lbl
	goto bs_cmnt2_lbl
	:/*hi*/\
	 bs_cmnt2_lbl
	goto m_lbl
	L
	goto p_lbl
	MARK2(p_lbl)
	end:
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let f_proc = tree.root().get_proc("f").unwrap();
    let code = f_proc.code.as_ref().unwrap();
    assert!(matches!(code[0].elem, Statement::Crash(None)), "expected Crash, got {:?}", code[0]);
    assert!(matches!(code[1].elem, Statement::Return(Some(_))), "expected Return, got {:?}", code[1]);
    assert!(matches!(code[2].elem, Statement::Break(None)), "expected Break, got {:?}", code[2]);
    assert!(matches!(code[3].elem, Statement::Continue(None)), "expected Continue, got {:?}", code[3]);
    assert!(matches!(&code[4].elem, Statement::Goto(n) if n == "end"), "expected Goto, got {:?}", code[4]);
    assert!(matches!(code[5].elem, Statement::Var(_)), "expected Var, got {:?}", code[5]);
    assert!(matches!(code[6].elem, Statement::Throw(_)), "expected Throw, got {:?}", code[6]);
    assert!(matches!(code[7].elem, Statement::Setting { .. }), "expected Setting, got {:?}", code[7]);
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

    for line in ["var\n\treturn", "var\n\tif(1) return", "var\n\tworld.log << 1", "var", "var/{a, b}", "set name", "set\n\treturn",
        "set {name = \"a\", desc = \"b\"}", "set {name = \"a\",}", "set name = \"a\", 5", "set name = \"a\",\n\treturn 1"] {
        let source = format!("/proc/f()\n\t{line}\n");
        let (ctx, _, _, _) = compile_files("bad_var_set", &[("main.dme", &source)]);
        assert_ne!(error_count(&ctx), 0, "{line}");
    }
}

#[test]
fn definitions_of_a_proc_keep_their_declaration_tree_order() {
    let (ctx, tree, _, _) = compile_files("definition_order", &[("main.dme", r#"/g_before()
    return 1
/proc/g_before()
    return 2
/g_before()
    return 3
/datum/a/f()
    return 1
/datum/a/proc/f()
    return 2
/datum/a/f()
    return 3
/datum/hyp1/proc/other()
/datum/hyp1/f()
    return 1
/datum/hyp1/proc/f()
    return 2
/datum/hyp2/f()
    return 1
/datum/hyp2/proc/other()
/datum/hyp2/f()
    return 2
/datum/hyp2/proc/f()
    return 3
/datum/ord/f()
    return 1
/datum/ord/f()
    return 2
/datum/ord/proc/other()
/datum/ord/f()
    return 3
/datum/ord/proc/f()
    return 4
/datum/ord/f()
    return 5
/datum/hyp6/proc
/datum/hyp6/f()
    return 1
/datum/hyp6/proc/f()
    return 2
/datum/hyp7/verb/other()
/datum/hyp7/v()
    return 1
/datum/hyp7/verb/v()
    return 2
/datum/hyp8/proc/other()
/datum/hyp8/v()
    return 1
/datum/hyp8/verb/v()
    return 2
/datum/r/f()
    return "o1"
/datum/r/proc/f()
    return .helper
/datum/r/proc/helper()
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let slots = |ty: &str, name: &str| -> Vec<(u32, bool)> {
        let t = if ty.is_empty() { tree.root() } else { tree.find(ty).unwrap() };
        t.get().procs[name].value.iter().map(|v| (v.location.line, v.is_declaration)).collect()
    };
    // Global overrides are retained alongside the declared /proc/g_before.
    assert_eq!(slots("", "g_before"), [(1, false), (3, true), (5, false)]);
    // Same-type override before declaration without prior proc group.
    assert_eq!(slots("/datum/a", "f"), [(7, false), (9, true), (11, false)]);
    // Prior proc/other opens /proc first so proc/f precedes the override.
    assert_eq!(slots("/datum/hyp1", "f"), [(16, true), (14, false)]);
    // Interleaved overrides straddle the proc group.
    assert_eq!(slots("/datum/hyp2", "f"), [(18, false), (23, true), (21, false)]);
    assert_eq!(slots("/datum/ord", "f"), [(25, false), (27, false), (32, true), (30, false), (34, false)]);
    // Empty /proc opens the proc group; verb/other opens /verb separately from /proc.
    assert_eq!(slots("/datum/hyp6", "f"), [(39, true), (37, false)]);
    assert_eq!(slots("/datum/hyp7", "v"), [(44, true), (42, false)]);
    assert_eq!(slots("/datum/hyp8", "v"), [(47, false), (49, true)]);

    // Hints are emitted only when an override actually precedes the declaration's tree position.
    let hints: Vec<String> = ctx
        .errors()
        .iter()
        .filter(|e| e.severity() == Severity::Hint && e.description().contains("precedes definition"))
        .map(|e| e.description().to_owned())
        .collect();
    assert!(hints.contains(&"override of /g_before precedes definition".to_owned()), "{hints:?}");
    assert!(hints.contains(&"override of /datum/a/f precedes definition".to_owned()), "{hints:?}");
    assert!(hints.contains(&"override of /datum/hyp2/f precedes definition".to_owned()), "{hints:?}");
    assert!(hints.contains(&"override of /datum/ord/f precedes definition".to_owned()), "{hints:?}");
    assert!(hints.contains(&"override of /datum/hyp8/v precedes definition".to_owned()), "{hints:?}");
    assert!(!hints.iter().any(|h| h.contains("/datum/hyp1/")), "{hints:?}");
    assert!(!hints.iter().any(|h| h.contains("/datum/hyp6/")), "{hints:?}");
    assert!(!hints.iter().any(|h| h.contains("/datum/hyp7/")), "{hints:?}");

    // Compiled image round-trips ProcValue::is_declaration faithfully (serialize before hydrating bodies).
    let image = tree.compiled_image().unwrap();
    let loaded = ObjectTree::from_compiled_image(&image).unwrap();
    let loaded_g: Vec<bool> = loaded.root().get().procs["g_before"].value.iter().map(|v| v.is_declaration).collect();
    assert_eq!(loaded_g, [false, true, false]);

    // Relative .helper resolves inside /datum/r/proc/f() even when preceded by /datum/r/f().
    let r_decl = tree.find("/datum/r").unwrap().get().procs["f"]
        .value
        .iter()
        .find(|v| v.is_declaration)
        .expect("declared proc");
    let Statement::Return(Some(expr)) = &r_decl.code.as_ref().unwrap()[0].elem else { panic!("expected return") };
    let Some(Term::Prefab(prefab)) = expr.as_term() else { panic!("expected prefab") };
    let resolved: String = prefab.path.iter().map(|(_, n)| format!("/{n}")).collect();
    assert_eq!(resolved, "/datum/r/proc/helper");

    // Relative .helper inside the override /datum/r/f() must fail to compile.
    let (bad_ctx, _, _, _) = compile_files("rel_ov_before_decl", &[("main.dme", r#"/datum/r/f()
    return .helper
/datum/r/proc/f()
    return "decl"
/datum/r/proc/helper()
"#)]);
    assert_ne!(error_count(&bad_ctx), 0, "expected error for .helper inside override");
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

#[test]
fn pr59_parameter_forms_parity_and_member_uses() {
    // Typed bracketed parameters get `/list` implied type (`list/...`).
    let (ctx, tree, _, _) = compile_files("pr59_typed_brackets", &[("main.dme", r#"
/datum/box
/proc/f(datum/box/B[2], datum/A[], datum/C[/turf, /area], list/L[3], alist/AL[])
    return list(A, B, C, L, AL)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let f = tree.root().get_proc("f").unwrap();
    let paths: Vec<_> = f.parameters.iter().map(|p| p.var_type.type_path.join("/")).collect();
    assert_eq!(paths, ["list/datum/box", "list/datum", "list/datum", "list", "alist"]);

    // Named call arguments and associative list keys must not trigger false-positive undefined type errors.
    let (ctx, _, _, _) = compile_files("pr59_named_keys_ok", &[("main.dme", r#"
/proc/g(bar)
    return bar
/proc/f1(foo.bar)
    return g(bar = 1)
/proc/f2(foo.bar)
    return list(bar = 1)
/proc/f3(foo.bar)
    return alist(bar = 1)
/world/IsBanned(src:ckey, src:address)
    return list(ckey = 1, address = 2)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    // Actual reads (including RHS of `bar = bar`, `for`, `new`, `list/nosuch.bar`) must still error.
    for bad in [
        "/proc/g(bar)\n\treturn bar\n/proc/f(foo.bar)\n\treturn g(bar = bar)\n",
        "/proc/f(list/nosuch.bar)\n\treturn bar\n",
        "/proc/f(foo.x)\n\tfor(x in list(1))\n\t\treturn 1\n",
        "/proc/f(foo.x)\n\tfor(x = 1 to 3)\n\t\treturn 1\n",
        "/proc/f(foo.x)\n\tvar/y = new x()\n\treturn y\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr59_member_use_err", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }

    // Valid `list/mob.bar` passes.
    let (ctx, _, _, _) = compile_files("pr59_list_mob_ok", &[("main.dme", "/proc/f(list/mob.bar)\n\treturn bar\n")]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    // Broadened `skip_parameter_call`, comma-bracket defaults, and tight member comments/continuations.
    let (ctx, tree, _, _) = compile_files("pr59_call_and_size_ok", &[("main.dme", r#"
var/G = 1
var/const/C = 2
/proc/call_ok(a(src), b(-1), c(-1.5), d(null), e(world), f(args), g(/mob), h(global), i(G), j(C), k(a), l(,1), m()())
    return 1
/proc/size_ok(P[3,] = 99, M[1, 2] = 77, Q[, 3] = 55, A[1, 2] as num, B[1, 2] in world)
    return P
/proc/member_adj(mob./* */a, mob:/* */b, mob/* */.c, mob\
.d)
    return list(a, b, c, d)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let size_ok = tree.root().get_proc("size_ok").unwrap();
    assert!(size_ok.parameters[0].default.is_some(), "P[3,] = 99 keeps default");
    assert!(size_ok.parameters[1].default.is_none(), "M[1, 2] = 77 drops default");
    assert!(size_ok.parameters[2].default.is_none(), "Q[, 3] = 55 drops default");

    // Rejected multi-bracket suffixes, compound prefab sizes, invalid call-form args, and spaced/newline member params.
    for bad in [
        "/proc/f(L[2][4] = 5)\n\treturn 1\n",
        "/proc/f(L[2][4] as num)\n\treturn 1\n",
        "/proc/f(L[2][4] in world)\n\treturn 1\n",
        "/proc/f(L[][] = 5)\n\treturn 1\n",
        "/proc/f(L[1 + /turf] = 5)\n\treturn 1\n",
        "/proc/f(a(1+2))\n\treturn 1\n",
        "/proc/f(a(g()))\n\treturn 1\n",
        "/proc/f(a(x = 1))\n\treturn 1\n",
        "/proc/f(a(src.x))\n\treturn 1\n",
        "/proc/f(mob\n.x)\n\treturn x\n",
        "#define BAD mob: x\n/proc/f(BAD)\n\treturn x\n",
        "/proc/f(mob. /* */x)\n\treturn x\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr59_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }

    // `parse_fragment` without a baseline escalates when member parameters are used.
    let dir = temp_dir("pr59_fragment");
    let dme = dir.join("main.dme");
    fs::write(&dme, "/proc/f(foo.x)\n\treturn x\n").unwrap();
    let ctx = Context::default();
    let mut pp = Preprocessor::new(&ctx, dme).unwrap();
    let tokens: Vec<_> = pp.by_ref().collect();
    let _ = Parser::parse_fragment(&ctx, IndentProcessor::new(&ctx, tokens));
    assert!(ctx.errors().iter().any(|e| e.description() == dm::parser::RELATIVE_PATH_NEEDS_TREE));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pr65_trailing_slash_return_type_member_as_and_rejections() {
    let (ctx, tree, _, _) = compile_files("pr65_ok", &[("main.dme", r#"
#define RET_SL /obj/ return 44
var/G = 0
var/obj/gx/ as obj
/datum/a
    var/obj/mx/ as obj
/proc/f1() as /obj/ return 42
/proc/f2() as /obj/ G = 99
/proc/f3() as RET_SL
/proc/f4() as /obj/{ return 45 }
/proc/f5() as /obj/ { return 46 }
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.root().get_var_declaration("gx").is_some());
    assert!(tree.expect("/datum/a").get_var_declaration("mx").is_some());
    let f1 = tree.root().get_proc("f1").unwrap();
    assert!(matches!(f1.code.as_ref().unwrap()[0].elem, Statement::Return(Some(_))));
    let f3 = tree.root().get_proc("f3").unwrap();
    assert!(matches!(f3.code.as_ref().unwrap()[0].elem, Statement::Return(Some(_))));

    for bad in [
        "/proc/f() as /obj /\n\treturn 1\n",
        "/proc/f()\n\tfor(var/mob/M/ in world)\n\t\treturn 1\n",
        "/proc/f()\n\tvar/M\n\tfor(M/ in world)\n\t\treturn 1\n",
        "/proc/f()\n\tfor(var/i/ = 1 to 3)\n\t\treturn 1\n",
        "/proc/f()\n\tfor(var/i/ = 0, i < 3, i++)\n\t\treturn 1\n",
        "/proc/f()\n\tvar/obj/x / = 1\n",
        "var/obj/x / = 1\n",
        "/proc/f()\n\tvar/x/ - 1\n",
        "/proc/f()\n\tvar/x/ (1)\n",
        "/proc/f()\n\tvar/x/ \"a\"\n",
        "/proc/f()\n\tvar/{a = 1, b = 2}\n",
        "/proc/f()\n\tvar/\n\t\ta = 1, b = 2\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr65_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }
}

#[test]
fn pr67_and_pr74_trailing_dot_and_pick_edge_cases() {
    let (ctx, tree, _, _) = compile_files("pr67_pr74_ok", &[("main.dme", r#"
#define T1(a) (a. ? 5 : 6)
#define T2(a) (a ? a. : 6)
/datum/a
    proc/final/
        fp()
            return 1
    verb/final/
        fv()
            return 2
/proc/id(x)
    return x
/proc/test(x, list/L, pick)
    var/a = T1(x) + T2(x)
    for(var/i = x. to 5)
        a += i
    for(var/i = x.to 5)
        a += i
    for(var/i = 1 to x. step 2)
        a += i
    var/b = x. as num
    var/c = x.as num
    var/d = L.?[2]
    var/e = (x\
. + 1)
    var/f = pick(
        x.
            "yes",
        0; "no")
    var/g = pick(L[
        1], L[1
        ], L?[
        1
        ], L[
        1]
        "ok", 0; "no")
    var/h = pick(0 ? (x)://comment
        "no", 0 ? L[1]://comment
        "no", "ok")
    var/j = pick("a [L[
        1]]", "b")
    var/k = x ? "a" : pick(
        100
            "yes",
        0; "no")
    var/m = 1 / pick(
        100
            2,
        0; 1)
    if(0) return pick
    var/n = (L[
        1] + 5)
    var/p = /datum/a
    var/datum/a/o = new p.()
    return list(a, b, c, d, e, f, g, h, j, k, m, n, o, /datum/a. == /datum/a)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.expect("/datum/a").get_proc_declaration("fp").unwrap().flags.is_final());
    assert!(tree.expect("/datum/a").get_proc_declaration("fv").unwrap().flags.is_final());

    for bad in [
        "/proc/f(x)\n\treturn x. :y\n",
        "/proc/f(x)\n\treturn x. : y\n",
        "/proc/f(x)\n\treturn 1 ? (x. :y) : 2\n",
        "#define BAD(a) (a.?5:6)\n/proc/f(x)\n\treturn BAD(x)\n",
        "/proc/f(x)\n\tfor(var/i = 1 to x.step 2)\n\t\t. += i\n",
        "/proc/f(list/L)\n\treturn L. ?[2]\n",
        "/proc/f(x)\n\treturn (x\n\t\t. + 1)\n",
        "/proc/f()\n\treturn pick(prob(50); 1)\n",
        "/proc/f()\n\treturn pick(100; \"a\")\n",
        "/proc/f()\n\treturn pick(100; \"a\",)\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr67_pr74_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }
}

#[test]
fn pr70_inline_switch_multiline_else_and_bare_bounds() {
    let (ctx, tree, _, _) = compile_files("pr70_multiline", &[("main.dme", r#"
/proc/s_bind_switch(a, n)
    if(a) switch(
        n
    ) if(1) . += "1"; else . += "e"
/proc/s_bind_outer(a, n)
    if(a) switch(
        n
    ) if(1) . += "1"
    else . += "e"
/proc/s_cont_switch(a, n)
    if(a) switch(n) \
        if(1) . += "1"; else . += "e"
/proc/s_cont_outer(a, n)
    if(a) switch(n) \
        if(1) . += "1"
    else . += "e"
/proc/s_ok_bare(n)
    switch(n);
    if(1) { switch(n); }
    switch(n) .
    switch(n) :
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let has_outer_else = |name: &str| {
        let proc_ref = tree.root().get_proc(name).unwrap();
        let code = proc_ref.code.as_ref().unwrap();
        matches!(&code[0].elem, Statement::If { else_arm: Some(_), .. })
    };
    assert!(!has_outer_else("s_bind_switch"));
    assert!(has_outer_else("s_bind_outer"));
    assert!(!has_outer_else("s_cont_switch"));
    assert!(has_outer_else("s_cont_outer"));

    for bad in [
        "/proc/f(n)\n\tswitch(n)\n",
        "/proc/f(n)\n\t. = \"0\"\n\tswitch(n)\n/proc/g()\n",
        "/proc/f(n)\n\tif(1) { switch(n) }\n",
        "/proc/f(n)\n\tif(1)\n\t\tswitch(n)\n\treturn 1\n",
        "/proc/f(n)\n\tswitch(n) . else . = \"e\"\n",
        "/proc/f(n)\n\tswitch(n) : else . = \"e\"\n",
        "/proc/f(a)\n\tif(a) . else . = \"e\"\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr70_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }
}

#[test]
fn pr71_var_and_set_forms_and_member_guards() {
    let (ctx, tree, _, _) = compile_files("pr71_ok", &[("main.dme", r#"
/obj/item
/mob/m
    var/
    f = 6
    var/
    a = 1, b = 2
    var/{ var/obj/item/mi = new; mb = 2 }
/mob/verb/v1()
    set/name = "s1"
/mob/verb/v2()
    set/{ name = "s2"; desc = "d2" }
/mob/verb/v3()
    set/
        name = "s3"
        desc = "d3"
/mob/verb/v4()
    set/
    name = "s4"
/mob/verb/v5()
    set; { name = "s5"; desc = "d5" }
/mob/verb/v6()
    set name = "s6",
    desc = "d6"
/mob/verb/v7()
    set name = "s7",
/mob/verb/v8()
    set
/mob/verb/v9()
    set;
/proc/local_vars()
    var
    var
    b = 3
    var
    var/obj/item/a = new
    var/{ var/obj/item/d = new }
    var/var/obj/item/c = new
    var/
    f = 6
    var/
    p = 1, q = 2
    var
    /obj/item/e = new
    var
    /{ g = 7; h = 8 }
    var; { i = 9; j = 10 }
    if(0) set
    else return b
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let m = tree.expect("/mob/m");
    assert_eq!(m.get_var_declaration("mi").unwrap().var_type.type_path.join("/"), "obj/item");
    assert!(m.get_var_declaration("f").is_some());
    assert!(m.get_var_declaration("a").is_some());
    assert!(m.get_var_declaration("b").is_some());
    let local = tree.root().get_proc("local_vars").unwrap();
    let code = local.code.as_ref().unwrap();
    match &code[0].elem {
        Statement::Var(v) => assert_eq!(v.name.as_str(), "b"),
        other => panic!("expected var b, got {other:?}"),
    }
    match &code[1].elem {
        Statement::Var(v) => {
            assert_eq!(v.name.as_str(), "a");
            assert_eq!(v.var_type.type_path.join("/"), "obj/item");
        }
        other => panic!("expected var/obj/item/a, got {other:?}"),
    }
    match &code[2].elem {
        Statement::Var(v) => assert_eq!(v.var_type.type_path.join("/"), "obj/item"),
        other => panic!("expected var/obj/item/d, got {other:?}"),
    }
    match &code[3].elem {
        Statement::Var(v) => assert_eq!(v.var_type.type_path.join("/"), "obj/item"),
        other => panic!("expected var/obj/item/c, got {other:?}"),
    }

    for bad in [
        "/mob\n\tvar/{}\n",
        "/mob\n\tvar {}\n",
        "/mob\n\tvar/{ a = 1, b = 2 }\n",
        "/mob/var/{ a = 1, b = 2 }\n",
        "/proc/f()\n\tvar/list\n\t\ta = 1, b = 2\n",
        "/proc/f()\n\tvar/list { a = 1, b = 2 }\n",
        "/proc/f()\n\tset\n\tvar/x = 1\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr71_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }

    // Bare member `var` before `proc/f()` must error and not pollute `/mob` with a bogus var.
    let (ctx, tree, _, _) = compile_files("pr71_mem_var_proc", &[("main.dme", "/mob\n\tvar\n\tproc/f()\n\t\treturn 1\n")]);
    assert_ne!(error_count(&ctx), 0);
    assert!(tree.expect("/mob").get_var_declaration("f").is_none());
    assert!(tree.expect("/mob").get_proc("f").is_some());
}

#[test]
fn pr72_lexical_scope_backtracking_colon_and_fragment_resolution() {
    let (ctx, tree, _, _) = compile_files("pr72_full", &[("main.dme", r#"
/proc/g()
    return 1
/g()
    return 2
/verb/gv1()
    return 1
/verb/gv2()
    return .gv1
/mob/frozen
    var/static/shared = 1
/obj/mob
/obj/proc/bt_mob()
    return list(.mob, .mob/frozen)
/datum/a/sub
/datum/x/a
/datum/x/proc/bt_a()
    return .a/sub
/datum/a/b/sub/x
/datum/a/b/proc/sub()
    return 1
/datum/a/b/proc/bt_sub()
    return list(.sub, .sub/x)
/datum/r/x/a
/datum/r/y/a/sub
/datum/r1/z/deep/target
/datum/r1/a/target
/datum/r5/sub/proc/p()
    return 1
/datum/c/sub/verb/sv()
    return 1
/datum/c/verb/ownv()
    return 1
/datum/c/proc/both()
    return 1
/datum/c/both()
    return 2
/datum/c/sub/clash
/datum/c/proc/clash()
    return 1
/datum/st/proc/f()
    return list(.f, .st/f, .proc/f)
/datum/st/f()
    return list(.f, .st/f, .proc/f)
/datum/st/verb/v()
    return list(.v, .st/v, .verb/v)
/datum/st/v()
    return list(.v, .st/v, .verb/v)
/datum/kw/step/sub
/datum/kw/else
/datum/kw/proc/test_kw()
    if(1) .mob/frozen::shared = 5
    var/x = new . as mob
    return list(.step, .step/sub, .else, .\
        mob/frozen, .mob/.frozen, /datum/r:a/sub, /datum/r1:target, /datum/r5:proc/p, /datum/c:verb/sv, /datum/c:ownv, /datum/c:sv, /datum/c:both, /datum/c:clash, x)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    let extract_list_paths = |ty_path: &str, proc_name: &str, def_idx: usize| -> Vec<String> {
        let ty = tree.expect(ty_path);
        let code = ty.procs.get(proc_name).unwrap().value[def_idx].code.as_ref().unwrap();
        let Statement::Return(Some(expr)) = &code.last().unwrap().elem else { panic!("expected return") };
        let Some(Term::List(items)) = expr.as_term() else { panic!("expected list") };
        items.iter().filter_map(|e| match e.as_term() {
            Some(Term::Prefab(p)) => Some(p.path.iter().map(|(_, n)| format!("/{n}")).collect()),
            _ => None,
        }).collect()
    };
    assert_eq!(extract_list_paths("/obj", "bt_mob", 0), ["/obj/mob", "/mob/frozen"]);
    assert_eq!(extract_list_paths("/datum/a/b", "bt_sub", 0), ["/datum/a/b/proc/sub", "/datum/a/b/sub/x"]);
    assert_eq!(extract_list_paths("/datum/st", "f", 0), ["/datum/st/proc/f", "/datum/st/f", "/datum/st/proc/f"]);
    assert_eq!(extract_list_paths("/datum/st", "f", 1), ["/datum/st/f", "/datum/st/f", "/datum/st/proc/f"]);
    assert_eq!(extract_list_paths("/datum/st", "v", 0), ["/datum/st/verb/v", "/datum/st/v", "/datum/st/verb/v"]);
    assert_eq!(extract_list_paths("/datum/st", "v", 1), ["/datum/st/v", "/datum/st/v", "/datum/st/verb/v"]);
    assert_eq!(
        extract_list_paths("/datum/kw", "test_kw", 0),
        [
            "/datum/kw/step",
            "/datum/kw/step/sub",
            "/datum/kw/else",
            "/mob/frozen",
            "/mob/frozen",
            "/datum/r/y/a/sub",
            "/datum/r1/z/deep/target",
            "/datum/r5/sub/proc/p",
            "/datum/c/sub/verb/sv",
            "/datum/c/verb/ownv",
            "/datum/c/sub/verb/sv",
            "/datum/c/both",
            "/datum/c/sub/clash",
        ]
    );

    // Lexical scope & validation errors matching BYOND 516.1689.
    for bad in [
        "/datum/a/proc/my_p()\n/datum/a/verb/v()\n\treturn .my_p\n",
        "/datum/a/verb/my_v()\n/datum/a/proc/p()\n\treturn .my_v\n",
        "/datum/a/proc/my_p()\n/datum/a/proc/o()\n/datum/a/b/proc/my_p2()\n/datum/a/b/o()\n\treturn .my_p2\n",
        "/proc/gproc()\nvar/x = .gproc\n",
        "/datum/a/proc/my_p()\n/datum/a/var/x = .my_p\n",
        "/proc/gproc()\n/verb/gv()\n\treturn .gproc\n",
        "/proc/f()\n\treturn nameof(.nosuch)\n",
        "/proc/f()\n\treturn nameof(.proc/nosuch)\n",
        "/proc/f()\n\treturn nameof(.proc/Click)\n",
        "/proc/f()\n\treturn nameof(.proc/New)\n",
        "var/x = nameof(.proc/nosuch)\n",
        "/proc/f()\n\treturn :nosuch\n",
        "/proc/f()\n\treturn /datum:nosuch\n",
        "/datum/a\n/proc/f()\n\treturn /datum/a.nosuch\n",
        "/proc/f()\n\t. foo\n\tgoto foo\n",
        "/proc/f()\n\t. foo:\n\tgoto foo\n",
        "/proc/f()\n\t. :foo\n\tgoto foo\n",
        "/proc/f()\n\t.var\n\tx = 1\n",
        "/proc/f()\n\t.set\n\tname = \"a\"\n",
        "/proc/bar()\n/proc/f()\n\treturn . bar()\n",
        "/proc/f()\n\tvar/x = new . mob()\n",
        "/proc/f()\n\tvar/x = new . step()\n",
        "#define M . mob\n/proc/f()\n\treturn M\n",
        "/datum/a/step\n/datum/a/proc/f()\n\tfor(var/i in 1 to .step 2)\n\t\t. += i\n",
        "/mob/frozen\n/proc/f()\n\treturn /mob. frozen\n",
        "/mob/frozen\n/proc/f()\n\treturn .mob .frozen\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr72_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad}");
    }

    // Fragment parsing against a baseline resolves `.proc/...` cleanly without escalating.
    let dir = temp_dir("pr72_fragment_fast");
    let dme = dir.join("main.dme");
    fs::write(&dme, "/datum/a/proc/target()\n\treturn 1\n/datum/a/proc/caller()\n\treturn .proc/target\n").unwrap();
    let base_ctx = Context::default();
    let mut pp = Preprocessor::new(&base_ctx, dme.clone()).unwrap();
    let baseline = Parser::new(&base_ctx, IndentProcessor::new(&base_ctx, pp.by_ref())).parse_object_tree();
    assert_eq!(error_count(&base_ctx), 0);

    let frag_ctx = Context::default();
    let mut pp = Preprocessor::new(&frag_ctx, dme.clone()).unwrap();
    let frag = Parser::parse_fragment_against(&frag_ctx, IndentProcessor::new(&frag_ctx, pp.by_ref()), Some(&baseline));
    assert_eq!(error_count(&frag_ctx), 0, "fragment should resolve against baseline: {:?}", &*frag_ctx.errors());
    let caller = frag.expect("/datum/a").get_proc("caller").unwrap();
    let Statement::Return(Some(expr)) = &caller.code.as_ref().unwrap()[0].elem else { panic!("expected return") };
    let Some(Term::Prefab(prefab)) = expr.as_term() else { panic!("expected prefab") };
    let resolved: String = prefab.path.iter().map(|(_, n)| format!("/{n}")).collect();
    assert_eq!(resolved, "/datum/a/proc/target");

    // Unresolvable `.proc/nosuch` in a fragment escalates via RELATIVE_PATH_NEEDS_TREE.
    fs::write(&dme, "/datum/a/proc/caller()\n\treturn .proc/nosuch\n").unwrap();
    let frag_ctx2 = Context::default();
    let mut pp2 = Preprocessor::new(&frag_ctx2, dme.clone()).unwrap();
    let _ = Parser::parse_fragment_against(&frag_ctx2, IndentProcessor::new(&frag_ctx2, pp2.by_ref()), Some(&baseline));
    assert!(frag_ctx2.errors().iter().any(|e| e.description() == dm::parser::RELATIVE_PATH_NEEDS_TREE));
    let _ = fs::remove_dir_all(&dir);
}


#[test]
fn pr76_escaped_names_operators_paste_params_stringify_and_latin1() {
    // Leading escaped whitespace, lone escaped non-operators, EOL escaped space/tab,
    // multi-char escaped operators, `\.\.` as ident, `\#define` / `a\#endif` / `a\\`,
    // `PASTE`, `#x` backslash preservation, and Latin-1 escaped byte.
    let (ctx, tree, _, _) = compile_files("pr76_ok", &[("main.dme", r#"
#define PASTE(a, b) a##b
#define STR(x) #x
#define S(x) #x
#define RAW\+NAME 1
#if 1 #define COND_RAW\+NAME 1
#endif
#ifdef COND_RAW\+NAME
/datum/cond_raw_ok
#endif
/datum/a
	var/\ x = 1
	var/\  = 2
/proc/f()
	var/datum/a/o = new
	var/\ a = 5
	var/\	a = 6
	var/\( = 7
	var/\" = 8
	var/\  = 9
	var/\	 = 10
	var/a\  = 11
	var/\.\. = 12
	var/\#define = 13
	var/a\#endif = 14
	var/a\\ = 15
	var/op = 1
	op \+\= 2
	var/c1 = (1 \=\= 1) && (1 \&\& 2) && (1 \in list(1, 2))
	var/c2 = (1 \<\=\> 2) + (1 \~\= 1) + (1 \~\! 2)
	var/e1 = a\ 
	var/e2 = a\  
	var/e3 = o.\ 
	var/e4 = o:\ 
	var/e5 = o.\ x + o:\ x
	var/\12 = 99
	var/\1a = 77
	var/a\+ = 78
	var/\+a = 66
	var/a\# = 67
	var/a\\p = 68
	var/p = PASTE(1, 2) + PASTE(\1, 2) + PASTE(\1, a) + PASTE(a, \+) + PASTE(\+, a) + PASTE(a, \#) + PASTE(\., \.) + (1 PASTE(i, n) list(1, 2)) + (1 PASTE(\=, \=) 1)
	return list(\ a, \	a, \(, \", \ , \	, \.\., \#define, a\#endif, a\\, op, c1, c2, e1, e2, e3, e4, e5, p, a\\p)
var/const/s1 = STR(a\\b)
var/const/s2 = STR(1 \\+ 2)
var/const/s3 = STR(1 \\ + 2)
var/const/s4 = S(\\+)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.find("/datum/cond_raw_ok").is_some());
    assert_eq!(tree.root().get_value("s1").unwrap().constant, Some(Constant::String(r"a\\b".into())));
    assert_eq!(tree.root().get_value("s2").unwrap().constant, Some(Constant::String(r"1 \\+ 2".into())));
    assert_eq!(tree.root().get_value("s3").unwrap().constant, Some(Constant::String(r"1 \\ + 2".into())));
    assert_eq!(tree.root().get_value("s4").unwrap().constant, Some(Constant::String(r"\\+".into())));

    // Exhaustive ASCII 0x20..=0x7E + tab sweep for lone `var/\X = 5`:
    // only the 17 operator/path/directive bytes fail in BYOND 516.1689.
    let forbidden = b"!#%&*+-./:<=>\\^|~";
    for ch in std::iter::once(b'\t').chain(0x20u8..=0x7Eu8) {
        let mut src = Vec::from(&b"/proc/f()\n\tvar/\\"[..]);
        src.push(ch);
        src.extend_from_slice(b" = 5\n\treturn \\");
        src.push(ch);
        src.push(b'\n');
        let dir = temp_dir(&format!("pr76_lone_{ch:02x}"));
        let dme = dir.join("main.dme");
        fs::write(&dme, &src).unwrap();
        let ctx = Context::default();
        let mut pp = Preprocessor::new(&ctx, dme).unwrap();
        let _ = Parser::new(&ctx, IndentProcessor::new(&ctx, pp.by_ref())).parse_object_tree();
        let _ = fs::remove_dir_all(&dir);
        let should_fail = forbidden.contains(&ch);
        assert_eq!(
            error_count(&ctx) != 0,
            should_fail,
            "byte 0x{ch:02x} ({:?}) errors={:?}",
            ch as char,
            &*ctx.errors()
        );
    }

    // Latin-1 escaped high byte `var/a\xE9 = 7` succeeds and decodes as U+00E9.
    let dir = temp_dir("pr76_latin1");
    let dme = dir.join("main.dme");
    fs::write(&dme, b"/datum/lat\n\tvar/a\\\xe9 = 7\n").unwrap();
    let ctx = Context::default();
    let mut pp = Preprocessor::new(&ctx, dme).unwrap();
    let tree = Parser::new(&ctx, IndentProcessor::new(&ctx, pp.by_ref())).parse_object_tree();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(
        tree.expect("/datum/lat").get_value("a\u{00e9}").and_then(|v| v.constant.clone()),
        Some(Constant::Float(7.0))
    );

    // Invalid escaped forms that BYOND 516.1689 rejects (including lone `\#` not triggering directives,
    // trailing `\ \n` not continuing lines, invalid pastes, and escapes in macro parameter names).
    for bad in [
        "/proc/f()\n\treturn 1 \\== 1\n",
        "/proc/f()\n\treturn \\( 1 + 2 )\n",
        "/proc/f()\n\treturn \\\" hi\"\n",
        "/proc/f(x)\n\t\\++x\n",
        "/proc/f()\n\treturn 1 \\/* hi */ + 2\n",
        "#if 1\n/proc/f()\n\tvar/x = 1 \\# endif\n#endif\n",
        "\\# define X 1\n/var/y = X\n",
        "/proc/f()\n\tvar/\\+\\+ = 5\n",
        "/proc/f()\n\tvar/x = 1 + \\ \n\t\t2\n",
        "/proc/f()\n\tvar/x = 1 + \\\t\n\t\t2\n",
        "#if 0\n#elif \\  \n\t1\n#endif\n",
        "#define PASTE(a, b) a##b\n/proc/f()\n\treturn (PASTE(1, \\2))\n",
        "#define PASTE(a, b) a##b\n/proc/f()\n\tvar/a\\+ = 1\n\treturn PASTE(a, +)\n",
        "#define M(a\\+b) (a\\+b + 1)\n/var/x = M(1)\n",
        "#define M(a\\b) (a\\b + 1)\n/var/x = M(1)\n",
        "#define M(\\a) (\\a + 1)\n/var/x = M(1)\n",
    ] {
        let (ctx, _, _, _) = compile_files("pr76_bad", &[("main.dme", bad)]);
        assert_ne!(error_count(&ctx), 0, "expected error for: {bad:?}");
    }

    // `\# define X 1` must NOT define `X` even when parsed with errors.
    let (ctx, tree, _, _) = compile_files("pr76_no_dir", &[("main.dme", "\\# define X 1\n#ifdef X\n/datum/should_not_exist\n#endif\n")]);
    assert_ne!(error_count(&ctx), 0);
    assert!(tree.find("/datum/should_not_exist").is_none());
}

#[test]
fn pr83_mid_line_include_macro_pick_raw_skip_and_condition_directives() {
    use dm::lexer::Token;
    // Mid-line `#include` joins same-indent expressions without inserting a semicolon,
    // and omits the statement separator when no `;` precedes `#include`.
    let (ctx, tree, _, _) = compile_files("pr83_mid_inc_ok", &[
        ("main.dme", "var/const/sum = 1 + #include \"two_top.dm\"\n/proc/f()\n\tvar/x = 1 + #include \"two.dm\"\n\tvar/y = 1; #include \"stmt.dm\"\n\treturn x + y + z\n"),
        ("two_top.dm", "2\n"),
        ("two.dm", "\t2\n"),
        ("stmt.dm", "\tvar/z = 3\n"),
    ]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("sum").unwrap().constant, Some(Constant::Float(3.0)));
    assert!(tree.root().get_proc("f").is_some());

    {
        let dir = temp_dir("pr83_mid_inc_join_tokens");
        let dme = dir.join("main.dme");
        fs::write(&dme, "/proc/f()\n\tvar/x = 1 #include \"stmt.dm\"\n").unwrap();
        fs::write(dir.join("stmt.dm"), "\tvar/y = 2\n").unwrap();
        let ctx = Context::default();
        let mut pp = Preprocessor::new(&ctx, dme).unwrap();
        let tokens: Vec<_> = IndentProcessor::new(&ctx, pp.by_ref()).map(|t| t.token).collect();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(error_count(&ctx), 0);
        // `1` is followed directly by `var` with no `Semicolon` because mid-line `#include` emits a single `LineJoin`.
        let one_pos = tokens.iter().position(|t| *t == Token::Int(1)).unwrap();
        assert_eq!(tokens[one_pos + 1], Token::Ident("var".into(), false), "tokens={tokens:?}");
    }

    // Macro-expanded mid-line directives emit `LineJoin`, while line-start ones end the line.
    let (ctx, tree, _, _) = compile_files("pr83_macro_end", &[("main.dme", r#"
#define END #endif
#if 1
var/const/top_joined = 1 + END
2
/proc/f()
#if 1
	var/x = 1 + END
	2
#if 1
	var/y = 3
	END
	return x + y
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("top_joined").unwrap().constant, Some(Constant::Float(3.0)));

    {
        let dir = temp_dir("pr83_macro_def_join_tokens");
        let dme = dir.join("main.dme");
        fs::write(&dme, "#define A 1 #define B 2\n/proc/f()\n\tvar/x = A\n\treturn B\n").unwrap();
        let ctx = Context::default();
        let mut pp = Preprocessor::new(&ctx, dme).unwrap();
        let tokens: Vec<_> = IndentProcessor::new(&ctx, pp.by_ref()).map(|t| t.token).collect();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(error_count(&ctx), 0);
        let one_pos = tokens.iter().position(|t| *t == Token::Int(1)).unwrap();
        assert_eq!(tokens[one_pos + 1], Token::Ident("return".into(), true), "tokens={tokens:?}");
    }

    // `pick #if 1\n\t(...)` preserves `Previous::Pick`; blank line after mid-line directive
    // inside `pick()` suppresses the weight newline separator.
    let (ctx, _, _, _) = compile_files("pr83_pick_ok", &[("main.dme", r#"
/proc/f()
	var/a = pick #if 1
	(100
	"a",
	0
	"b")
	#endif
	var/b = pick(
		100

		"a",
		0
		"b")
	return "[a][b]"
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    let (ctx, _, _, _) = compile_files("pr83_pick_blank_after_mid_bad", &[("main.dme", r#"
/proc/f()
	return pick(
		100 #if 1

		"a",
		#endif
		0
		"b")
"#)]);
    assert_ne!(error_count(&ctx), 0, "blank line after mid-line directive inside pick() must fail");

    // `skip_inactive()` hides `#endif` inside `@!...!`, `@#...#`, `@|...|`, `@{"..."}`, and `@(DELIM)...DELIM`.
    let (ctx, tree, _, _) = compile_files("pr83_skip_raw", &[("main.dme", r#"
#if 0
var/a = @! #endif !
var/b = @# #endif #
var/c = @| #endif |
var/d = @{" #endif "}
var/e = @(END)
#endif
END
@(unclosed_on_line
#endif
/datum/after_raw_skip
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.find("/datum/after_raw_skip").is_some());

    // Mid-line directives on `#if` / `#elif` condition lines execute cleanly, and `#elif`
    // never panics if a condition triggers `#endif`.
    let (ctx, tree, _, _) = compile_files("pr83_cond_mid_dir", &[("main.dme", r#"
#if 1 #warn from_if1
/datum/a
#endif
#if 1 #define IF1_A 2
#endif
#if 0 #define IF0_A 3
#else
/datum/b
#endif
#if 0
#elif 1 #warn from_elif1
/datum/c
#endif
#if 0
#elif 1 #define ELIF1_A 4
#endif
var/const/sum = IF1_A + IF0_A + ELIF1_A
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert!(tree.find("/datum/a").is_some() && tree.find("/datum/b").is_some() && tree.find("/datum/c").is_some());
    assert_eq!(tree.root().get_value("sum").unwrap().constant, Some(Constant::Float(9.0)));
    assert!(ctx.errors().iter().any(|e| e.description().contains("#warn from_if1")));
    assert!(ctx.errors().iter().any(|e| e.description().contains("#warn from_elif1")));

    // `#elif 1 #endif` reports an error without panicking.
    let (ctx, _, _, _) = compile_files("pr83_elif_mid_endif", &[("main.dme", "#if 0\n#elif 1 #endif\n")]);
    assert_ne!(error_count(&ctx), 0);

    // Mid-line directives inside `macro_arguments` execute symmetrically without requiring a newline.
    let (ctx, tree, _, _) = compile_files("pr83_macro_args_mid", &[("main.dme", r#"
#define F(x) x
var/const/v1 = F(1 #define Z 9
)
var/const/vz = Z
var/const/v2 = F(
	1 #if 0
	+ 2
	#endif
)
var/const/v3 = F(1 #if 1
	+ 2 #endif
)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("v1").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.root().get_value("vz").unwrap().constant, Some(Constant::Float(9.0)));
    assert_eq!(tree.root().get_value("v2").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.root().get_value("v3").unwrap().constant, Some(Constant::Float(3.0)));
}


#[test]
fn builtin_stdlib_proc_paths_regex_quote_and_defaults() {
    let (ctx, tree, _, _) = compile_files("stdlib_proc_paths", &[("main.dme", r#"
#if defined(REGEX_QUOTE) && defined(REGEX_QUOTE_REPLACEMENT)
var/const/HAS_DEFINED = 1
#else
var/const/HAS_DEFINED = 0
#endif
#ifdef REGEX_QUOTE
var/const/HAS_IFDEF = 1
#else
var/const/HAS_IFDEF = 0
#endif
/proc/check_refs()
    var/list/refs = list(
        /regex.proc/Replace,
        /regex.proc/Find,
        /regex.proc/Find_char,
        /regex.proc/Replace_char,
        /icon.proc/Blend,
        /icon.proc/Crop,
        /icon.proc/Turn,
        /matrix.proc/Multiply,
        /matrix.proc/Interpolate,
        /generator.proc/Rand,
        /generator.proc/Turn,
        /database.proc/Open,
        /database.proc/Close,
        /database/query.proc/Add,
        /database/query.proc/Clear,
        /database/query.proc/Execute,
        /database/query.proc/Close,
    )
    var/q1 = REGEX_QUOTE("a+b")
    var/q2 = REGEX_QUOTE_REPLACEMENT("$1")
    return list(refs, q1, q2)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("HAS_DEFINED").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.root().get_value("HAS_IFDEF").unwrap().constant, Some(Constant::Float(1.0)));
    assert!(tree.expect("/database/query").get_proc("Clear").is_some());

    // Intrinsic hooks and global builtins must still reject `.proc/` paths.
    for bad in [
        "/datum.proc/New",
        "/atom.proc/Click",
        "/list.proc/Add",
        ".proc/abs",
        "/icon.proc/New",
        "/vector.proc/Dot",
        "/world.proc/New",
        "/client.proc/Click",
    ] {
        let src = format!("/proc/p()\n\treturn {bad}\n");
        let (ctx, _, _, _) = compile_files("stdlib_reject_hook", &[("main.dme", &src)]);
        assert_ne!(error_count(&ctx), 0, "expected error for {bad}");
    }

    // Re-declaring builtin hooks as user procs must still error.
    for dup in ["/datum/proc/New()\n\treturn\n", "/proc/abs(x)\n\treturn x\n"] {
        let (ctx, _, _, _) = compile_files("stdlib_dup_hook", &[("main.dme", dup)]);
        assert_ne!(error_count(&ctx), 0, "expected duplicate error for {dup}");
    }

    // Verify safe BYOND 516.1689 builtin defaults.
    assert_eq!(tree.expect("/atom").get_value("layer").unwrap().constant, Some(Constant::Float(2.0)));
    assert_eq!(tree.expect("/atom/movable").get_value("layer").unwrap().constant, Some(Constant::Float(3.0)));
    assert_eq!(tree.expect("/client").get_value("dir").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.expect("/sound").get_value("offset").unwrap().constant, Some(Constant::Null(None)));
    assert_eq!(tree.expect("/matrix").get_value("a").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.expect("/matrix").get_value("b").unwrap().constant, Some(Constant::Float(0.0)));
    assert_eq!(tree.expect("/matrix").get_value("e").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.expect("/particles").get_value("width").unwrap().constant, Some(Constant::Float(100.0)));
    assert_eq!(tree.expect("/particles").get_value("height").unwrap().constant, Some(Constant::Float(100.0)));
    assert_eq!(tree.expect("/particles").get_value("spawning").unwrap().constant, Some(Constant::Float(1.0)));
    assert_eq!(tree.expect("/particles").get_value("count").unwrap().constant, Some(Constant::Float(100.0)));
    assert_eq!(tree.expect("/particles").get_value("bound1").unwrap().constant, Some(Constant::Float(-1000.0)));
    assert_eq!(tree.expect("/particles").get_value("bound2").unwrap().constant, Some(Constant::Float(1000.0)));
}

#[test]
fn var_path_separators_params_upward_ternary_and_in_precedence() {
    let (ctx, tree, _, _) = compile_files("grammar_parity", &[("main.dme", r#"
#define D1 1;
/obj/item/weapon/grab
/datum/sub
/datum/a
    proc/f()
        return new /datum/b()
/datum/a/b
/datum/b
    proc/f()
        return null
/atom/proc/ap()
    return 1
/atom/movable/proc/mp()
    return 2
/proc/f()
    return new /datum/b()
/proc/p_semi(a = D1, b = 2)
    return a + b
/proc/p_varargs(a = 1, ..., b = 9)
    return a + b
/proc/check_all()
    var/obj/item/weapon.grab/G = new()
    var/obj/item:weapon.grab/H = new()
    var/datum/sub.x = 7
    var/u1 = /atom./proc/ap
    var/u2 = /atom/movable./proc/mp
    var/u3 = /datum/a./b
    var/datum/a/D = new()
    var/t1 = TRUE?D:f():f():f()
    var/vi = 3 in 2 to 5
    var/ei = 0
    var/er = (ei = 3 in 2 to 5)
    return list(G, H, x, u1, u2, u3, t1, vi, ei, er)
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    // Parameters after `...` are placed before `...` so positional args bind them.
    let pv = tree.root().get_proc("p_varargs").unwrap();
    let pnames: Vec<&str> = pv.parameters.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(pnames, vec!["a", "b", "..."]);

    // Verify AST shapes in check_all().
    let check_all = tree.root().get_proc("check_all").unwrap();
    let code = check_all.code.as_ref().unwrap();
    let Statement::Var(vg) = &code[0].elem else { panic!("expected var G") };
    assert_eq!(vg.name, "G");
    assert_eq!(vg.var_type.type_path.as_ref(), &["obj", "item", "weapon", "grab"]);
    let Statement::Var(vh) = &code[1].elem else { panic!("expected var H") };
    assert_eq!(vh.name, "H");
    assert_eq!(vh.var_type.type_path.as_ref(), &["obj", "item", "weapon", "grab"]);
    let Statement::Var(vx) = &code[2].elem else { panic!("expected var x") };
    assert_eq!(vx.name, "x");
    assert_eq!(vx.var_type.type_path.as_ref(), &["datum", "sub"]);

    // `TRUE?D:f():f():f()` => `TRUE ? (D:f()) : (f():f())`.
    let Statement::Var(vt1) = &code[7].elem else { panic!("expected var t1") };
    let Some(Expression::TernaryOp { if_, else_, .. }) = vt1.value.as_ref() else {
        panic!("expected ternary for t1, got {:?}", vt1.value);
    };
    assert!(matches!(if_.as_ref(), Expression::Base { follow, .. } if follow.len() == 1));
    assert!(matches!(else_.as_ref(), Expression::Base { follow, .. } if follow.len() == 1));

    // `var/vi = 3 in 2 to 5` initializes `vi = 3`.
    let Statement::Var(vvi) = &code[8].elem else { panic!("expected var vi") };
    assert!(matches!(vvi.value.as_ref().and_then(Expression::as_term), Some(Term::Int(3))));

    // `var/er = (ei = 3 in 2 to 5)` parses as `(ei = 3) in (2 to 5)`.
    let Statement::Var(ver) = &code[10].elem else { panic!("expected var er") };
    let Some(Term::Expr(inner)) = ver.value.as_ref().and_then(Expression::as_term) else {
        panic!("expected parenthesized expr for er, got {:?}", ver.value);
    };
    assert!(matches!(
        inner.as_ref(),
        Expression::BinaryOp {
            op: BinaryOp::In,
            lhs,
            rhs,
        } if matches!(lhs.as_ref(), Expression::AssignOp { op: dm::ast::AssignOp::Assign, .. })
          && matches!(rhs.as_ref(), Expression::BinaryOp { op: BinaryOp::To, .. })
    ));

    // `./` is a direct-child separator (unlike upward `.proc/`), so `/atom/movable./proc/ap`
    // stays `/atom/movable/proc/ap` while `/atom/movable.proc/ap` resolves upward to `/atom/proc/ap`.
    let (up_ctx, up_tree, _, _) = compile_files("dot_slash_vs_dot_proc", &[("main.dme", r#"
/atom/proc/ap()
    return 1
/proc/check_dot_slash()
    var/direct = /atom/movable./proc/ap
    var/upward = /atom/movable.proc/ap
    return list(direct, upward)
"#)]);
    assert_eq!(error_count(&up_ctx), 0, "{:?}", &*up_ctx.errors());
    let up_proc = up_tree.root().get_proc("check_dot_slash").unwrap();
    let up_code = up_proc.code.as_ref().unwrap();
    let Statement::Var(vdirect) = &up_code[0].elem else { panic!("expected direct") };
    let Some(Term::Prefab(pdirect)) = vdirect.value.as_ref().and_then(Expression::as_term) else { panic!("expected prefab") };
    assert_eq!(
        pdirect.path.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["atom", "movable", "proc", "ap"]
    );
    let Statement::Var(vup) = &up_code[1].elem else { panic!("expected upward") };
    let Some(Term::Prefab(pup)) = vup.value.as_ref().and_then(Expression::as_term) else { panic!("expected prefab") };
    assert_eq!(
        pup.path.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["atom", "proc", "ap"]
    );
}

#[test]
fn for_loop_header_variants_and_bare_for() {
    let (ctx, tree, _, _) = compile_files("for_variants", &[("main.dme", r#"
/proc/check_loops(list/m)
    for(var/k as num, v in m)
        world.log << "[k]=[v]"
    for(var/a = 1 in 2 to 8 step 3)
        world.log << a
    for(var/x = 2 in 1 to 10; x < 4; x++)
        world.log << x
    for(var/y in 1 to 5;;)
        break
    var/z = 0
    for(z += 1)
        z += 100
"#)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    let check_loops = tree.root().get_proc("check_loops").unwrap();
    let code = check_loops.code.as_ref().unwrap();

    // 1. `for(var/k as num, v in m)` -> ForKeyValue with input_type = NUM and prepended guard.
    let Statement::ForKeyValue(fkv) = &code[0].elem else { panic!("expected ForKeyValue, got {:?}", code[0].elem) };
    assert_eq!(fkv.key, "k");
    assert_eq!(fkv.value, "v");
    assert_eq!(fkv.var_type.as_ref().unwrap().input_type, dm::ast::InputType::NUM);
    assert!(matches!(fkv.block[0].elem, Statement::If { .. }));

    // 2. `for(var/a = 1 in 2 to 8 step 3)` -> ForRange(2..=8 step 3).
    let Statement::ForRange(fr) = &code[1].elem else { panic!("expected ForRange, got {:?}", code[1].elem) };
    assert_eq!(fr.name, "a");
    assert!(matches!(fr.start.as_term(), Some(Term::Int(2))));
    assert!(matches!(fr.end.as_term(), Some(Term::Int(8))));
    assert!(matches!(fr.step.as_ref().and_then(|s| s.as_term()), Some(Term::Int(3))));

    // 3. `for(var/x = 2 in 1 to 10; x < 4; x++)` -> ForLoop with var x = 2.
    let Statement::ForLoop { init: init1, test: test1, inc: inc1, .. } = &code[2].elem else { panic!("expected ForLoop, got {:?}", code[2].elem) };
    let Some(Statement::Var(vx)) = init1.as_deref() else { panic!("expected var init") };
    assert_eq!(vx.name, "x");
    assert!(matches!(vx.value.as_ref().and_then(Expression::as_term), Some(Term::Int(2))));
    assert!(test1.is_some());
    assert!(inc1.is_some());

    // 4. `for(var/y in 1 to 5;;)` -> ForLoop with var y = null.
    let Statement::ForLoop { init: init2, .. } = &code[3].elem else { panic!("expected ForLoop, got {:?}", code[3].elem) };
    let Some(Statement::Var(vy)) = init2.as_deref() else { panic!("expected var init") };
    assert_eq!(vy.name, "y");
    assert!(vy.value.is_none());

    // 5. Bare `for(z += 1)` -> zero-iteration ForLoop (`test = Int(0)`).
    let Statement::ForLoop { init: init3, test: test3, .. } = &code[5].elem else { panic!("expected ForLoop, got {:?}", code[5].elem) };
    assert!(init3.is_none());
    assert!(matches!(test3.as_deref().and_then(Expression::as_term), Some(Term::Int(0))));
}

#[test]
fn multiline_strings_collapsed_slashes_const_rgb_and_type_macros() {
    let source = "#define SEG /datum/a\n#define SUB /b\n/datum/a\n\tvar/const/C = 111\n\tvar/K = 222\n\tvar/const/OWN = nameof(__TYPE__)\n\tproc/p_name()\n\t\treturn nameof(__TYPE__)\n/datum/a/b\nvar/datum/a/GA = null\nvar/const/RGB1 = rgb(h=0, s=0, v=100, 50)\nvar/const/RGB2 = rgb(red_x=1, green_x=2, blue_x=3)\nvar/const/RGB3 = rgb(r=10, 20, 30, 40)\nvar/const/RGB4 = rgb(h=120, s=100, l=50, space=COLORSPACE_HSL)\nvar/const/RGB5 = rgb(h=240, c=100, y=50, space=COLORSPACE_HCY)\nvar/const/ML = \"a\\\n   \n\t\n  b\"\n/proc/check_macros()\n\tvar/p1 = /SEG\n\tvar/p2 = /datum/a/SUB\n\tvar/datum/a/D = new()\n\tvar/ok = istype(D, __IMPLIED_TYPE__)\n\tvar/c1 = GA::C\n\tvar/k1 = GA::K\n\tvar/list/L = list()\n\tL[new()] = new()\n\tvar/alist/AL = alist()\n\tAL[new()] = new()\n\treturn list(p1, p2, ok, c1, k1, L, AL)\n";
    let (ctx, tree, _, _) = compile_files("macros_rgb_and_types", &[("main.dme", source)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());

    assert_eq!(tree.root().get_value("RGB1").unwrap().constant, Some(Constant::String("#ffffff32".into())));
    assert_eq!(tree.root().get_value("RGB2").unwrap().constant, Some(Constant::String("#010203".into())));
    assert_eq!(tree.root().get_value("RGB3").unwrap().constant, Some(Constant::String("#0a141e28".into())));
    assert_eq!(tree.root().get_value("RGB4").unwrap().constant, Some(Constant::String("#00ff00".into())));
    assert_eq!(tree.root().get_value("RGB5").unwrap().constant, Some(Constant::String("#6f6fff".into())));
    assert_eq!(tree.root().get_value("ML").unwrap().constant, Some(Constant::String("ab".into())));
    assert_eq!(tree.expect("/datum/a").get_value("OWN").unwrap().constant, Some(Constant::String("a".into())));

    // Parallel compiled_image() roundtrip must remain bit-for-bit deterministic
    // (must run before hydrating BodyExprs in proc bodies).
    let img1 = tree.compiled_image().unwrap();
    let restored = ObjectTree::from_compiled_image(&img1).unwrap();
    let img2 = restored.compiled_image().unwrap();
    assert_eq!(img1, img2);

    let check_macros = restored.root().get_proc("check_macros").unwrap();
    let code = check_macros.code.as_ref().unwrap();
    // `istype(D, __IMPLIED_TYPE__)` lowers to 1-arg `istype(D)`.
    let Statement::Var(vok) = &code[3].elem else { panic!("expected var ok") };
    assert!(matches!(vok.value.as_ref().and_then(Expression::as_term), Some(Term::Call(name, args)) if name == "istype" && args.len() == 1));
    // `GA::C` (const) resolves to `/datum/a::C`, while `GA::K` (non-const) stays `GA::K`.
    let Statement::Var(vc1) = &code[4].elem else { panic!("expected var c1") };
    assert!(matches!(
        vc1.value.as_ref(),
        Some(Expression::Base { term, follow })
            if matches!(&term.elem, Term::Prefab(p) if p.path.len() == 2 && p.path[1].1 == "a")
            && matches!(follow.first().map(|f| &f.elem), Some(Follow::StaticField(f)) if f == "C")
    ));
    let Statement::Var(vk1) = &code[5].elem else { panic!("expected var k1") };
    assert!(matches!(
        vk1.value.as_ref(),
        Some(Expression::Base { term, follow })
            if matches!(&term.elem, Term::Ident(id) if id == "GA")
            && matches!(follow.first().map(|f| &f.elem), Some(Follow::StaticField(f)) if f == "K")
    ));
    // `L[new()] = new()` infers `/list`, `AL[new()] = new()` infers `/alist`.
    let Statement::Expr(e_l) = &code[7].elem else { panic!("expected L[new()] = new()") };
    let Expression::AssignOp { rhs, .. } = &**e_l else { panic!("expected assign") };
    assert!(matches!(rhs.as_term(), Some(Term::NewPrefab { prefab, .. }) if prefab.path.as_ref() == [(PathOp::Slash, "list".to_owned())]));
    let Statement::Expr(e_al) = &code[9].elem else { panic!("expected AL[new()] = new()") };
    let Expression::AssignOp { rhs, .. } = &**e_al else { panic!("expected assign") };
    assert!(matches!(rhs.as_term(), Some(Term::NewPrefab { prefab, .. }) if prefab.path.as_ref() == [(PathOp::Slash, "alist".to_owned())]));
}

#[test]
fn byond_516_1690_to_1694_pragma_optimize_const_rgb_null_icon_size_and_div() {
    let source = r#"
var/const/BUILD = DM_BUILD
var/const/RGB_NULL_POS = rgb(10, 20, 30, null)
var/const/RGB_NULL_NAMED = rgb(10, 20, 30, alpha = null)
var/const/RGB_ZERO = rgb(10, 20, 30, 0)
var/G = 50
var/GLOBAL_DIV = G/10
/proc/div_default(x = G/10)
    return x

#pragma push
#pragma optimize ** off
#pragma pop
#pragma optimize ** off
"#;
    let (ctx, tree, _, _) = compile_files("byond_516_1694", &[("main.dme", source)]);
    assert_eq!(error_count(&ctx), 0, "errors: {:?}", &*ctx.errors());
    assert_eq!(tree.root().get_value("BUILD").unwrap().constant, Some(Constant::Float(1694.0)));
    assert_eq!(tree.root().get_value("RGB_NULL_POS").unwrap().constant, Some(Constant::String("#0a141e".into())));
    assert_eq!(tree.root().get_value("RGB_NULL_NAMED").unwrap().constant, Some(Constant::String("#0a141e".into())));
    assert_eq!(tree.root().get_value("RGB_ZERO").unwrap().constant, Some(Constant::String("#0a141e00".into())));
    assert!(!tree.pragmas().optimize_pow, "final #pragma optimize ** off must persist");
    assert!(tree.expect("/icon").get_proc("Size").is_some(), "/icon/proc/Size must be registered");

    // `#pragma push` / `#pragma pop` restores optimize_pow back to true, and implied `on` works.
    let restore_src = "#pragma push\n#pragma optimize ** off\n#pragma pop\n";
    let (ctx2, tree2, _, _) = compile_files("pragma_opt_restore", &[("main.dme", restore_src)]);
    assert_eq!(error_count(&ctx2), 0, "errors: {:?}", &*ctx2.errors());
    assert!(tree2.pragmas().optimize_pow);

    let implied_on_src = "#pragma optimize ** off\n#pragma optimize **\n";
    let (ctx3, tree3, _, _) = compile_files("pragma_opt_on", &[("main.dme", implied_on_src)]);
    assert_eq!(error_count(&ctx3), 0, "errors: {:?}", &*ctx3.errors());
    assert!(tree3.pragmas().optimize_pow);

    // Invalid `#pragma optimize` reports diagnostic errors cleanly.
    let (ctx4, _, _, _) = compile_files("pragma_opt_bad", &[("main.dme", "#pragma optimize +\n")]);
    assert!(error_count(&ctx4) > 0, "unsupported optimize op should error");
}
