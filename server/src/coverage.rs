//! `dmrun coverage <dme>`: walk every proc body of a real codebase and measure
//! which language/engine features it uses versus what the prototype runs.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Instant;

use dm::ast::*;

use crate::interp::term_name;
use crate::natives::{GLOBAL_NATIVES, METHOD_NATIVES};

/// Built-in vars that only matter to a renderer/appearance system.
const RENDER_VARS: &[&str] = &[
    "overlays", "underlays", "vis_contents", "vis_flags", "filters", "transform", "appearance", "appearance_flags",
    "alpha", "color", "pixel_x", "pixel_y", "pixel_w", "pixel_z", "plane", "render_target", "render_source",
    "blend_mode", "maptext", "maptext_width", "maptext_height", "maptext_x", "maptext_y", "mouse_opacity",
    "invisibility", "luminosity", "screen_loc", "glide_size", "step_x", "step_y", "bound_width", "bound_height",
    "particles", "icon_w", "icon_z", "see_invisible", "sight", "lighting_alpha", "screen", "images", "eye",
    "perspective", "pixel_step_size", "animate_movement",
];


#[derive(Default)]
struct Stats {
    procs: usize,
    statements: usize,
    terms: BTreeMap<&'static str, usize>,
    stmts: BTreeMap<&'static str, usize>,
    global_calls: BTreeMap<String, usize>,
    method_calls: BTreeMap<String, usize>,
    render_vars: BTreeMap<&'static str, usize>,
    new_builtin: BTreeMap<String, usize>,
    sleeps: usize,
    waitfor: usize,
    call_ext: BTreeMap<String, usize>,
    pointer_ops: usize,
    static_field: usize,
    proc_refs: usize,
    /// proc name -> names it calls (coarse, name-based call graph)
    calls: std::collections::HashMap<String, HashSet<String>>,
    current: String,
    sleepers: HashSet<String>,
    no_wait: HashSet<String>,
    type_render_overrides: BTreeMap<&'static str, usize>,
}

struct Ctx<'a> {
    user_procs: &'a HashSet<String>,
    builtin_globals: &'a HashSet<String>,
    builtin_methods: &'a HashSet<String>,
    builtin_types: &'a HashSet<String>,
}

pub fn run(dme: &Path) -> anyhow::Result<()> {
    let t0 = Instant::now();
    let (_ctx, tree, _) = crate::load(dme, true, None)?;
    let parse_time = t0.elapsed();

    let mut user_procs = HashSet::new();
    let mut builtin_globals = HashSet::new();
    let mut builtin_methods = HashSet::new();
    let mut builtin_types = HashSet::new();
    let mut types = 0usize;
    let mut user_types = 0usize;
    for ty in tree.iter_types() {
        types += 1;
        let t = ty.get();
        let is_builtin_type = t.location.is_builtins();
        if is_builtin_type {
            builtin_types.insert(t.path.clone());
        } else {
            user_types += 1;
        }
        for (name, p) in &t.procs {
            let has_code = p.value.iter().any(|v| v.code.is_some());
            let builtin_decl = p.value.iter().any(|v| v.location.is_builtins());
            if has_code {
                user_procs.insert(name.clone());
            }
            if builtin_decl {
                if ty.is_root() {
                    builtin_globals.insert(name.clone());
                } else {
                    builtin_methods.insert(name.clone());
                }
            }
        }
    }

    let cx = Ctx { user_procs: &user_procs, builtin_globals: &builtin_globals, builtin_methods: &builtin_methods, builtin_types: &builtin_types };
    let mut st = Stats::default();
    for ty in tree.iter_types() {
        for (var, _) in ty.get().vars.iter() {
            if ty.get().location.is_builtins() {
                break;
            }
            if let Some(v) = RENDER_VARS.iter().find(|v| **v == var.as_str()) {
                *st.type_render_overrides.entry(v).or_default() += 1;
            }
        }
        for (name, p) in ty.get().procs.iter() {
            for v in &p.value {
                if let Some(code) = &v.code {
                    st.procs += 1;
                    st.current = name.clone();
                    st.calls.entry(name.clone()).or_default();
                    walk_block(&cx, &mut st, code);
                }
            }
        }
    }
    report(dme, &st, types, user_types, parse_time);
    Ok(())
}

fn walk_block(cx: &Ctx, st: &mut Stats, b: &Block) {
    for s in b.iter() {
        walk_stmt(cx, st, &s.elem);
    }
}

fn stmt_name(s: &Statement) -> &'static str {
    match s {
        Statement::Expr(_) => "expr",
        Statement::Return(_) => "return",
        Statement::Throw(_) => "throw",
        Statement::While { .. } => "while",
        Statement::DoWhile { .. } => "do-while",
        Statement::If { .. } => "if",
        Statement::ForInfinite { .. } => "for(;;)",
        Statement::ForLoop { .. } => "for(a;b;c)",
        Statement::ForList(_) => "for(x in L)",
        Statement::ForKeyValue(_) => "for(k,v in L)",
        Statement::ForRange(_) => "for(x = a to b)",
        Statement::Var(_) | Statement::Vars(_) => "var",
        Statement::Setting { .. } => "set",
        Statement::Spawn { .. } => "spawn",
        Statement::Switch { .. } => "switch",
        Statement::TryCatch { .. } => "try/catch",
        Statement::Continue(_) => "continue",
        Statement::Break(_) => "break",
        Statement::Goto(_) => "goto",
        Statement::Label { .. } => "label",
        Statement::Block(_) => "block",
        Statement::Del(_) => "del",
        Statement::Crash(_) => "CRASH",
    }
}

fn walk_stmt(cx: &Ctx, st: &mut Stats, s: &Statement) {
    st.statements += 1;
    *st.stmts.entry(stmt_name(s)).or_default() += 1;
    match s {
        Statement::Expr(e) | Statement::Throw(e) | Statement::Del(e) => walk_expr(cx, st, e),
        Statement::Return(e) | Statement::Crash(e) => {
            if let Some(e) = e {
                walk_expr(cx, st, e)
            }
        }
        Statement::While { condition, block } => {
            walk_expr(cx, st, condition);
            walk_block(cx, st, block);
        }
        Statement::DoWhile { block, condition } => {
            walk_block(cx, st, block);
            walk_expr(cx, st, &condition.elem);
        }
        Statement::If { arms, else_arm } => {
            for (c, b) in arms {
                walk_expr(cx, st, &c.elem);
                walk_block(cx, st, b);
            }
            if let Some(b) = else_arm {
                walk_block(cx, st, b);
            }
        }
        Statement::ForInfinite { block } | Statement::Label { block, .. } | Statement::Block(block) => walk_block(cx, st, block),
        Statement::ForLoop { init, test, inc, block } => {
            if let Some(i) = init {
                walk_stmt(cx, st, i);
            }
            if let Some(t) = test {
                walk_expr(cx, st, t);
            }
            if let Some(i) = inc {
                walk_stmt(cx, st, i);
            }
            walk_block(cx, st, block);
        }
        Statement::ForList(f) => {
            if let Some(e) = &f.in_list {
                walk_expr(cx, st, e);
            }
            for e in &f.reset { walk_expr(cx, st, e); }
            walk_block(cx, st, &f.block);
        }
        Statement::ForKeyValue(f) => {
            if let Some(e) = &f.in_list {
                walk_expr(cx, st, e);
            }
            for e in &f.reset { walk_expr(cx, st, e); }
            walk_block(cx, st, &f.block);
        }
        Statement::ForRange(f) => {
            walk_expr(cx, st, &f.start);
            walk_expr(cx, st, &f.end);
            if let Some(s) = &f.step {
                walk_expr(cx, st, s);
            }
            walk_block(cx, st, &f.block);
        }
        Statement::Var(v) => {
            if let Some(e) = &v.value {
                walk_expr(cx, st, e);
            }
        }
        Statement::Vars(vs) => {
            for v in vs {
                if let Some(e) = &v.value {
                    walk_expr(cx, st, e);
                }
            }
        }
        Statement::Setting { name, value, .. } => {
            if name.as_str() == "waitfor" {
                st.waitfor += 1;
                st.no_wait.insert(st.current.clone());
            }
            walk_expr(cx, st, value);
        }
        Statement::Spawn { delay, block } => {
            if let Some(d) = delay {
                walk_expr(cx, st, d);
            }
            walk_block(cx, st, block);
        }
        Statement::Switch { input, cases, default } => {
            walk_expr(cx, st, input);
            for (cs, b) in cases.iter() {
                for c in &cs.elem {
                    match c {
                        Case::Exact(e) => walk_expr(cx, st, e),
                        Case::Range(a, b) => {
                            walk_expr(cx, st, a);
                            walk_expr(cx, st, b);
                        }
                    }
                }
                walk_block(cx, st, b);
            }
            if let Some(d) = default {
                walk_block(cx, st, d);
            }
        }
        Statement::TryCatch { try_block, catch_block, .. } => {
            walk_block(cx, st, try_block);
            walk_block(cx, st, catch_block);
        }
        Statement::Continue(_) | Statement::Break(_) | Statement::Goto(_) => {}
    }
}

fn walk_expr(cx: &Ctx, st: &mut Stats, e: &Expression) {
    match e {
        Expression::Base { term, follow } => {
            walk_term(cx, st, &term.elem);
            for f in follow.iter() {
                match &f.elem {
                    Follow::Index(_, e) => walk_expr(cx, st, e),
                    Follow::Field(_, name) => {
                        if let Some(v) = RENDER_VARS.iter().find(|v| **v == name.as_str()) {
                            *st.render_vars.entry(v).or_default() += 1;
                        }
                    }
                    Follow::Call(_, name, args) => {
                        let cur = st.current.clone();
                        st.calls.entry(cur).or_default().insert(name.to_string());
                        if cx.builtin_methods.contains(name.as_str()) {
                            *st.method_calls.entry(name.to_string()).or_default() += 1;
                        }
                        for a in args.iter() {
                            walk_expr(cx, st, a);
                        }
                    }
                    Follow::Unary(op) => {
                        if matches!(op, UnaryOp::Reference | UnaryOp::Dereference) {
                            st.pointer_ops += 1;
                        }
                    }
                    Follow::StaticField(_) => st.static_field += 1,
                    Follow::ProcReference(_) => st.proc_refs += 1,
                }
            }
        }
        Expression::BinaryOp { lhs, rhs, .. } | Expression::AssignOp { lhs, rhs, .. } => {
            walk_expr(cx, st, lhs);
            walk_expr(cx, st, rhs);
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            walk_expr(cx, st, cond);
            walk_expr(cx, st, if_);
            walk_expr(cx, st, else_);
        }
    }
}

fn walk_term(cx: &Ctx, st: &mut Stats, t: &Term) {
    *st.terms.entry(term_name(t)).or_default() += 1;
    let walk_all = |st: &mut Stats, args: &[Expression]| {
        for a in args {
            walk_expr(cx, st, a);
        }
    };
    match t {
        Term::Ident(name) => {
            if let Some(v) = RENDER_VARS.iter().find(|v| **v == name.as_str()) {
                *st.render_vars.entry(v).or_default() += 1;
            }
        }
        Term::Expr(e) => walk_expr(cx, st, e),
        Term::InterpString(_, parts) => {
            for (e, _) in parts.iter() {
                if let Some(e) = e {
                    walk_expr(cx, st, e);
                }
            }
        }
        Term::Call(name, args) | Term::GlobalCall(name, args) => {
            if matches!(name.as_str(), "sleep" | "alert" | "shell" | "winget" | "browse_rsc") {
                if name.as_str() == "sleep" {
                    st.sleeps += 1;
                }
                st.sleepers.insert(st.current.clone());
            }
            let cur = st.current.clone();
            st.calls.entry(cur).or_default().insert(name.to_string());
            // A call resolves to a builtin only if no user code defines it.
            if cx.builtin_globals.contains(name.as_str()) && !cx.user_procs.contains(name.as_str()) {
                *st.global_calls.entry(name.to_string()).or_default() += 1;
            }
            walk_all(st, args);
        }
        Term::SelfCall(args) | Term::ParentCall(args) | Term::List(args) => walk_all(st, args),
        Term::NewImplicit { args } => {
            if let Some(a) = args {
                walk_all(st, a);
            }
        }
        Term::NewPrefab { prefab, args } => {
            let path: String = prefab.path.iter().map(|(_, n)| format!("/{n}")).collect();
            if cx.builtin_types.contains(&path) && !path.starts_with("/obj") && !path.starts_with("/mob") && !path.starts_with("/turf") {
                *st.new_builtin.entry(path).or_default() += 1;
            }
            if let Some(a) = args {
                walk_all(st, a);
            }
        }
        Term::NewMiniExpr { args, .. } => {
            if let Some(a) = args {
                walk_all(st, a);
            }
        }
        Term::Input { args, in_list, .. } | Term::Locate { args, in_list } => {
            if matches!(t, Term::Input { .. }) {
                st.sleepers.insert(st.current.clone());
            }
            walk_all(st, args);
            if let Some(e) = in_list {
                walk_expr(cx, st, e);
            }
        }
        Term::Pick(p) => {
            for (w, e) in p.iter() {
                if let Some(w) = w {
                    walk_expr(cx, st, w);
                }
                walk_expr(cx, st, e);
            }
        }
        Term::DynamicCall(a, b) => {
            walk_all(st, a);
            walk_all(st, b);
        }
        Term::ExternalCall { function, args, .. } => {
            let f = match function.as_term() {
                Some(Term::String(s)) => s.as_str().to_owned(),
                _ => "<dynamic>".to_string(),
            };
            *st.call_ext.entry(f).or_default() += 1;
            walk_all(st, args);
        }
        _ => {}
    }
}

fn pct(a: usize, b: usize) -> f64 {
    if b == 0 {
        100.0
    } else {
        a as f64 * 100.0 / b as f64
    }
}

fn table(title: &str, m: &BTreeMap<String, usize>, implemented: &[&str], top: usize) {
    let total: usize = m.values().sum();
    let covered: usize = m.iter().filter(|(k, _)| implemented.contains(&k.as_str())).map(|(_, v)| v).sum();
    let names_covered = m.keys().filter(|k| implemented.contains(&k.as_str())).count();
    println!("\n## {title}\n");
    println!(
        "{} distinct, {} call sites; prototype implements {} of them = {:.1}% of call sites\n",
        m.len(),
        total,
        names_covered,
        pct(covered, total)
    );
    let mut v: Vec<_> = m.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1));
    println!("| name | sites | in prototype |\n|---|---:|:---:|");
    for (k, n) in v.iter().take(top) {
        println!("| `{k}` | {n} | {} |", if implemented.contains(&k.as_str()) { "yes" } else { "—" });
    }
    let missing: Vec<&str> = v.iter().filter(|(k, _)| !implemented.contains(&k.as_str())).map(|(k, _)| k.as_str()).collect();
    println!("\nNot implemented ({}): {}", missing.len(), missing.join(", "));
}

fn report(dme: &Path, st: &Stats, types: usize, user_types: usize, parse_time: std::time::Duration) {
    println!("# Coverage report: {}\n", dme.display());
    println!("- parse: {parse_time:.2?}");
    println!("- types: {types} ({user_types} user-defined)");
    println!("- procs with code: {}", st.procs);
    println!("- statements: {}", st.statements);
    println!("- `sleep()` call sites: {} (tasks are stackful coroutines, see tasks.rs)", st.sleeps);
    println!("- `set waitfor` sites: {}", st.waitfor);
    println!("- `call_ext()` sites: {} ({} distinct functions)", st.call_ext.values().sum::<usize>(), st.call_ext.len());
    // Propagate "may suspend" backwards over the name-based call graph; a
    // callee with `set waitfor = FALSE` returns to its caller when it sleeps.
    let mut may_sleep: HashSet<String> = st.sleepers.clone();
    loop {
        let before = may_sleep.len();
        for (caller, callees) in &st.calls {
            if !may_sleep.contains(caller) && callees.iter().any(|c| may_sleep.contains(c) && !st.no_wait.contains(c)) {
                may_sleep.insert(caller.clone());
            }
        }
        if may_sleep.len() == before {
            break;
        }
    }
    println!(
        "- proc names that may suspend (sleep/input/alert, transitively, name-based): {} of {} = {:.1}%",
        may_sleep.len(),
        st.calls.len(),
        pct(may_sleep.len(), st.calls.len())
    );
    println!("- pointer ops `&x` / `*x`: {}, `::static` fields: {}, `proc_ref` follows: {}", st.pointer_ops, st.static_field, st.proc_refs);

    println!("\n## Expression terms\n\n| term | count | in prototype |\n|---|---:|:---:|");
    let mut terms: Vec<_> = st.terms.iter().collect();
    terms.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in terms {
        println!("| {k} | {n} | yes |");
    }
    println!("\n## Statements\n\n| statement | count | in prototype |\n|---|---:|:---:|");
    let mut stmts: Vec<_> = st.stmts.iter().collect();
    stmts.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in stmts {
        println!("| {k} | {n} | yes |");
    }
    // arglist(), alist() and issaved() are handled where calls are evaluated.
    let globals: Vec<&str> = GLOBAL_NATIVES.iter().chain(crate::natives::EXT_GLOBALS).chain(&["arglist", "alist", "issaved"]).copied().collect();
    table("Built-in global procs", &st.global_calls, &globals, 60);
    // Methods of built-in datums, served by natives/ (world, regex,
    // savefile, matrix) and icons.rs (/icon).
    let methods: Vec<&str> = METHOD_NATIVES.iter().chain(&[
        "RemoveAll", "Find", "Replace", "Replace_char", "GetConfig", "SetConfig", "Profile", "Export", "Reboot", "OpenPort",
        "IsBanned", "IsSubscribed", "IconStates", "Width", "Height", "Size", "Scale", "Turn", "Blend", "Translate", "Crop", "DrawBox",
        "Shift", "MapColors", "GetPixel", "Flip", "SwapColor", "Multiply", "Interpolate", "SetIntensity", "ExportText",
        "Invert", "Subtract", "Splice", "Dot", "Cross", "Normalize", "Turn", "MeasureText", "Flush", "Lock", "Unlock",
        "IsByondMember", "CheckPassport", "GetScores", "SetScores", "GetMedal", "SetMedal", "ClearMedal", "Tick", "Uncross",
        "MouseEntered", "MouseExited", "MouseMove", "MouseWheel", "Center", "Import", "Repop", "AllowUpload", "SendPage",
        // database.rs, generator.rs, savefile.rs
        "Open", "Close", "Error", "ErrorMsg", "Execute", "NextRow", "Reset", "RowsAffected", "Columns", "GetColumn",
        "GetRowData", "Clear", "Rand", "ImportText", "Read", "Write", "SoundQuery", "RenderIcon", "Command",
    ]).copied().collect();
    table("Built-in methods (datum/atom/list/icon/regex/...)", &st.method_calls, &methods, 50);

    println!("\n## Built-in types created with `new`\n\n| type | sites |\n|---|---:|");
    let mut nb: Vec<_> = st.new_builtin.iter().collect();
    nb.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in nb {
        println!("| `{k}` | {n} |");
    }
    println!("\n## Renderer-facing built-in vars\n\n| var | references |\n|---|---:|");
    let mut rv: Vec<_> = st.render_vars.iter().collect();
    rv.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in rv {
        println!("| `{k}` | {n} |");
    }
    println!("\n## Renderer vars set in type definitions\n\n| var | types overriding |\n|---|---:|");
    let mut tv: Vec<_> = st.type_render_overrides.iter().collect();
    tv.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in tv.iter().take(20) {
        println!("| `{k}` | {n} |");
    }
    println!("\n## call_ext() functions (native libraries: rust_g, auxtools...)\n");
    let mut ce: Vec<_> = st.call_ext.iter().collect();
    ce.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in ce.iter().take(25) {
        println!("- `{k}`: {n}");
    }
}
