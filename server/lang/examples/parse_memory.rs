//! Measure an isolated frontend load with the system allocator.
//! Run with `cargo run --release -p dmrun-lang --example parse_memory -- GAME.dme -D NAME`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use dm::ast::{Expression, Follow, Parameter, Spanned, Statement, Term};
use dm::lexer::LocatedToken;
use dm::objtree::{NodeIndex, ObjectTree, ProcValue, Type, TypeProc, TypeVar, VarValue};

struct CountingSystem;

#[global_allocator]
static ALLOCATOR: CountingSystem = CountingSystem;
static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Forward each allocation unchanged to System. The counters perform no
// allocations and account for a resize only when the underlying realloc succeeds.
unsafe impl GlobalAlloc for CountingSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, size) };
        if !new_ptr.is_null() {
            LIVE.fetch_add(size, Relaxed);
            LIVE.fetch_sub(layout.size(), Relaxed);
        }
        new_ptr
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    macro_rules! sizes {
        ($($ty:ty),*) => { $(println!("{}: {} B", stringify!($ty), size_of::<$ty>());)* }
    }
    sizes!(
        Type,
        VarValue,
        TypeVar,
        ProcValue,
        TypeProc,
        Parameter,
        Statement,
        Spanned<Statement>,
        Expression,
        Term,
        Spanned<Term>,
        Follow,
        Spanned<Follow>,
        NodeIndex,
        LocatedToken,
        dm::Context,
        ObjectTree
    );

    let mut args = std::env::args().skip(1);
    let dme = PathBuf::from(args.next().ok_or("expected a .dme path")?);
    let ctx = dm::Context::default();
    let start = Instant::now();
    let mut pp = dm::preprocessor::Preprocessor::new(&ctx, dme)?;
    let mut hydrate_all = false;
    while let Some(arg) = args.next() {
        if arg == "--hydrate-all" {
            hydrate_all = true;
            continue;
        }
        let define = if arg == "-D" {
            args.next().ok_or("expected a macro after -D")?
        } else {
            arg.strip_prefix("-D")
                .ok_or("expected -D NAME[=VALUE]")?
                .to_owned()
        };
        let (name, value) = define.split_once('=').unwrap_or((&define, ""));
        pp.define(name, value);
    }
    // Match dmrun::load, including the complete preprocessed token vector.
    let tokens: Vec<_> = pp.by_ref().collect();
    let outputs = pp.take_outputs();
    let layout = dm::indents::IndentProcessor::new(&ctx, tokens);
    let tree = dm::parser::Parser::new(&ctx, layout).parse_object_tree();

    println!(
        "parse: {:.3?}, {} types, {} diagnostics",
        start.elapsed(),
        tree.type_count(),
        ctx.errors().len()
    );
    if hydrate_all {
        // Debug traverses every statement and expression, including nested
        // blocks. Discard the rendering without allocating output strings.
        struct Discard;
        impl Write for Discard {
            fn write_str(&mut self, _: &str) -> std::fmt::Result {
                Ok(())
            }
        }
        for ty in tree.iter_types() {
            for proc in ty.procs.values() {
                for definition in &proc.value {
                    write!(Discard, "{:?}", definition.code)?;
                }
            }
        }
        println!("Hydrated all proc bodies.");
    }
    #[cfg(target_os = "linux")]
    for line in std::fs::read_to_string("/proc/self/smaps_rollup")?.lines() {
        if line.starts_with("Rss:") || line.starts_with("Anonymous:") {
            println!("{line}");
        }
    }

    // Differences measure actual live allocation requests. They exclude
    // allocator slack, stacks, executable pages and the independent Outputs.
    let before = LIVE.load(Relaxed);
    drop(tree);
    let after_tree = LIVE.load(Relaxed);
    drop(ctx);
    let after_context = LIVE.load(Relaxed);
    println!("ObjectTree: {} allocated bytes", before - after_tree);
    println!("Context: {} allocated bytes", after_tree - after_context);
    drop(outputs);
    Ok(())
}
