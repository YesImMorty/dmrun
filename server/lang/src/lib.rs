//! DreamMaker language frontend written for dmrun's runtime.
//!
//! The crate owns lexical analysis, preprocessing, parsing and construction of
//! the typed object tree. It intentionally contains no editor, linter or DMI
//! tooling; those belong to other components.
#![forbid(unsafe_code)]

pub mod ast;
pub mod bits;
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

mod paths;
pub use paths::fix_case;

pub const COMPILER_SCHEMA: &str = env!("DMRUN_COMPILER_SCHEMA");

pub(crate) type FastMap<K, V> = std::collections::HashMap<K, V, foldhash::fast::RandomState>;
pub(crate) type FastSet<T> = std::collections::HashSet<T, foldhash::fast::RandomState>;
