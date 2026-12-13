//! DreamMaker language frontend written for dmrun's runtime.
//!
//! The crate owns lexical analysis, preprocessing, parsing and construction of
//! the typed object tree. It intentionally contains no editor, linter or DMI
//! tooling; those belong to other components.
#![forbid(unsafe_code)]

pub mod ast;
pub mod body_store;
pub mod builtins;
pub mod constants;
pub mod context;
pub mod dmi;
pub mod dependencies;
pub mod indents;
pub mod lexer;
pub mod objtree;
pub mod parser;
pub mod preprocessor;

pub use context::*;

/// Correct unambiguous path components to their on-disk spelling on case-sensitive
/// systems. Windows performs the equivalent lookup through its filesystem.
#[cfg(not(windows))]
pub fn fix_case(path: &std::path::Path) -> std::borrow::Cow<'_, std::path::Path> {
    if path.exists() {
        return std::borrow::Cow::Borrowed(path);
    }
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return path.into() };
    let parent = fix_case(parent);
    let exact = parent.join(name);
    if exact.exists() { return exact.into(); }
    let directory = if parent.as_os_str().is_empty() { std::path::Path::new(".") } else { &parent };
    let Ok(entries) = directory.read_dir() else { return path.into() };
    let mut matches = entries.flatten().filter(|e| e.file_name().eq_ignore_ascii_case(name));
    match (matches.next(), matches.next()) {
        (Some(entry), None) => parent.join(entry.file_name()).into(),
        _ => path.into(),
    }
}

#[cfg(windows)]
pub fn fix_case(path: &std::path::Path) -> std::borrow::Cow<'_, std::path::Path> {
    std::borrow::Cow::Borrowed(path)
}

pub const COMPILER_SCHEMA: &str = env!("DMRUN_COMPILER_SCHEMA");
