//! Compatibility layer.
//!
//! DM source runs unchanged. Behaviour falls into three groups:
//! - fixes DM code cannot observe (rich text, per-client locale): always on;
//! - BYOND quirks DM code *can* observe: one switch each, defaulting to BYOND,
//!   flipped per codebase once nothing depends on the quirk;
//! - native overrides: a proc path is served by a Rust implementation, which
//!   may decline a call (returns `None`) and let the original DM body run.
//!
//! Configured by an optional `dmrun.json` next to the `.dme`.

use crate::fast::HashMap;
use std::path::Path;

use dm::objtree::NodeIndex;
use serde::Deserialize;

use crate::interp::{RtResult, Vm};
use crate::text::Text;
use crate::value::Value;

#[derive(Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Compat {
    /// BYOND: length/findtext/copytext count UTF-8 bytes (the `_char` procs
    /// count characters). false = the plain procs count characters too.
    pub byte_string_indices: bool,
    /// Unimplemented built-ins warn once and return null instead of raising a
    /// runtime error. For bring-up of large codebases only.
    pub lenient_natives: bool,
}

impl Default for Compat {
    fn default() -> Self {
        Compat { byte_string_indices: true, lenient_natives: false }
    }
}

#[derive(Deserialize, Default, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub auth_mode: Option<String>,
    pub compat: Compat,
    /// Proc paths (`/proc/x`, `/mob/proc/y`) to serve from `NATIVES`.
    pub native_overrides: Vec<String>,
    /// Macros defined before the .dme is read, like DreamMaker's `-D`
    /// ("NAME" or "NAME=value"); tg's build defines "CBT".
    pub defines: Vec<String>,
}

pub fn load_config(dme_dir: &Path) -> anyhow::Result<Config> {
    let path = dme_dir.join("dmrun.json");
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => return Err(error.into()),
    };
    let cfg: Config = serde_json::from_str(&source)
        .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    eprintln!("[compat] {:?}, {} native override(s)", cfg.compat, cfg.native_overrides.len());
    Ok(cfg)
}

/// A Rust implementation of a DM proc. `Ok(None)` = not handled, run the DM body.
pub type NativeFn = fn(&mut Vm, &[(Option<String>, Value)]) -> RtResult<Option<Value>>;

/// Every proc the runtime knows how to replace.
pub const NATIVES: &[(&str, NativeFn)] = &[("/proc/english_list", english_list)];

pub type Overrides = HashMap<(NodeIndex, crate::interp::Sym), NativeFn>;

impl Vm {
    pub fn install_config(&mut self, cfg: &Config) -> anyhow::Result<()> {
        self.compat = cfg.compat.clone();
        self.lenient |= cfg.compat.lenient_natives;
        for path in &cfg.native_overrides {
            let Some((_, f)) = NATIVES.iter().find(|(p, _)| p == path) else {
                anyhow::bail!("native override {path}: no Rust implementation");
            };
            let Some((owner, name)) = path.rsplit_once("/proc/") else {
                anyhow::bail!("native override {path}: expected /type/proc/name");
            };
            let ty = if owner.is_empty() {
                self.tree.root().index()
            } else {
                self.find_type(owner).ok_or_else(|| anyhow::anyhow!("native override {path}: unknown type"))?
            };
            if !self.ty(ty).procs.contains_key(name) {
                anyhow::bail!("native override {path}: the codebase does not define this proc");
            }
            let sym = self.intern(name);
            self.overrides.insert((ty, sym), *f);
        }
        self.proc_ids.clear();
        self.proc_entries.clear();
        for entry in self.root_user_procs.values_mut() {
            entry.2 = u32::MAX;
        }
        Ok(())
    }
}

/// tg's `english_list(list/input, nothing_text, and_text, comma_text, final_comma_text)`.
/// The default-argument form becomes a rich list that each client renders with
/// its own separators; any custom separator falls back to the DM code.
fn english_list(vm: &mut Vm, args: &[(Option<String>, Value)]) -> RtResult<Option<Value>> {
    if args.len() != 1 || args[0].0.is_some() {
        return Ok(None);
    }
    let Value::List(l) = &args[0].1 else { return Ok(None) };
    let items = l.borrow().items.iter().map(|v| vm.to_arg(v)).collect();
    Ok(Some(Value::Text(Text::list(items, false))))
}
