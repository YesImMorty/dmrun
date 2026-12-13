use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use dm::ast::{BinaryOp, Expression, Follow, PathOp, Statement, Term};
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
