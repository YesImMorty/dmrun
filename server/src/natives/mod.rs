//! Built-in procs. `GLOBAL_NATIVES` / `METHOD_NATIVES` are also what the
//! coverage report compares against.
//!
//! Time, files, json, hashing, regex, colours, geometry helpers, appearance
//! placeholders, and an in-process subset of rust_g (`call_ext`) live here too.
//! tg's natives are 32-bit BYOND plugins; a separate engine implements them
//! directly instead of loading them.

pub(crate) mod appearance;
mod chains;
mod client;
mod color;
mod dispatch_ext;
mod dispatch_global;
mod dispatch_method;
pub(crate) mod encoding;
mod http;
mod io;
mod json;
mod lists;
pub(crate) mod math;
pub(crate) mod matrix;
mod messaging;
mod method_ext;
mod movement;
mod net;
pub(crate) mod pixel_ops;
mod rand;
mod regex;
pub(crate) mod rust_g;
mod rustg_ext;
mod sound;
mod state;
mod sticky_bans;
mod world_bans;
mod system;
mod tables;
mod text;
mod time;
mod types;
mod util;
mod vector;

pub(crate) use client::{input_prompt_kind, normalize_prompt_hex_color};
pub(crate) use chains::sweep_chains;
pub use encoding::*;
pub use rand::*;
pub use state::*;
pub use tables::*;
pub use time::*;
