//! Optional world-specific readiness fence. Some worlds return from New()
//! long before their controllers finish starting. Never call DM, initialize
//! a variable, allocate an object or coerce a null while polling this signal.
use crate::{
    interp::{Sym, Vm},
    value::Value,
};
use anyhow::{ensure, Context};

const NAME: &str = "DMRUN_READY_WHEN";
const USAGE: &str = "DMRUN_READY_WHEN expects GLOBAL=INTEGER or GLOBAL.MEMBER=INTEGER";

pub(crate) struct Signal {
    root: Sym,
    member: Option<Sym>,
    target: f32,
}

fn parse(spec: &str) -> anyhow::Result<(&str, Option<&str>, i32)> {
    fn valid(name: &str) -> bool {
        let mut bytes = name.bytes();
        matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
            && bytes.all(|c| c == b'_' || c.is_ascii_alphanumeric())
    }
    ensure!(spec.len() <= 256, USAGE);
    let (path, number) = spec.split_once('=').context(USAGE)?;
    let (root, member) = match path.split_once('.') {
        Some((root, field)) => (root, Some(field)),
        None => (path, None),
    };
    ensure!(valid(root) && member.is_none_or(valid), USAGE);
    let target = number.parse::<i32>().context(USAGE)?;
    // All integers in this range are exactly representable by a DM number.
    ensure!(
        target.unsigned_abs() <= 16_777_216,
        "{NAME} integer outside exact range"
    );
    Ok((root, member, target))
}

// Use exactly the same parsed declarations during prewarm and startup.
// No world exists at prewarm time, so ownership and values are checked later.
fn declared<'a>(
    tree: &dm::objtree::ObjectTree,
    raw: &'a std::ffi::OsStr,
) -> anyhow::Result<(&'a str, Option<&'a str>, i32)> {
    let (root, member, target) = parse(raw.to_str().context(USAGE)?)?;
    ensure!(
        tree.root().vars.contains_key(root),
        "{NAME} references an undeclared global"
    );
    if let Some(name) = member {
        ensure!(
            tree.iter_types()
                .any(|t| t.index() != tree.root().index() && t.vars.contains_key(name)),
            "{NAME} references an undeclared member"
        );
    }
    Ok((root, member, target))
}

pub(crate) fn preflight(tree: &dm::objtree::ObjectTree) -> anyhow::Result<()> {
    if let Some(raw) = crate::settings::env_var_os(NAME) {
        declared(tree, &raw)?;
    }
    Ok(())
}

impl Signal {
    pub(crate) fn configured(vm: &Vm) -> anyhow::Result<Option<Self>> {
        let Some(raw) = crate::settings::env_var_os(NAME) else {
            return Ok(None);
        };
        let (root, member, target) = declared(vm.tree, &raw)?;
        let root = vm.sym_opt(root).context(USAGE)?;
        let member = member.map(|name| vm.sym_opt(name).context(USAGE)).transpose()?;
        Ok(Some(Self {
            root,
            member,
            target: target as f32,
        }))
    }

    pub(crate) fn satisfied(&self, vm: &Vm) -> bool {
        let Some(global) = vm.globals.get(&self.root) else {
            return false;
        };
        let value = if let Some(member) = self.member {
            let Some(object) = global.as_ref().and_then(|id| vm.obj(id)) else {
                return false;
            };
            match vm.static_owner_sym(object.ty, member) {
                Some(owner) => vm.statics.get(&(owner, member)),
                None => object.vars.get_sym(member),
            }
        } else {
            Some(global)
        };
        matches!(value, Some(Value::Num(number)) if *number == self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_simple_stored_integer_comparisons_are_allowed() {
        assert_eq!(parse("_ready=0").unwrap(), ("_ready", None, 0));
        assert_eq!(
            parse("Master.init_stage_completed=4").unwrap(),
            ("Master", Some("init_stage_completed"), 4)
        );
        assert_eq!(parse("stage1=-1").unwrap(), ("stage1", None, -1));
        for spec in [
            "",
            "4",
            "ready",
            "ready==1",
            "=1",
            "1test=1",
            "object.=2",
            "a.b.c=3",
            "a.b()=4",
            "ready=1 ",
            "ready=1.0",
            "ready=nan",
            "ready=16777217",
            "ready=-16777217",
            "a=0;run()",
            "a.b=1\n",
            "stage>1",
        ] {
            assert!(parse(spec).is_err(), "{spec:?}");
        }
    }
}
