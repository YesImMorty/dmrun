//! Constant values retained by the parsed object tree.
//!
//! This module is deliberately limited to data. Folding expressions and
//! applying defaults are parser/object-tree responsibilities.

use crate::ast::{Ident, Ident2, StringLiteral, TreePath};

/// A key and its optional associated value in a constant argument list.
pub type Arguments = [(Constant, Option<Constant>)];

/// An absolute type path and its compile-time variable overrides.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pop {
    pub path: TreePath,
    pub vars: Box<[(Ident, Constant)]>,
}

/// A value which can be represented without evaluating arbitrary DM code.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Constant {
    Null(Option<TreePath>),
    New {
        type_: Option<Box<Pop>>,
        args: Option<Box<Arguments>>,
    },
    List(Box<Arguments>),
    Call(ConstFn, Box<Arguments>),
    Prefab(Box<Pop>),
    String(StringLiteral),
    Resource(Ident2),
    Float(f32),
}

/// Constructor-like calls preserved for object-tree/runtime handling.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ConstFn {
    Icon,
    Matrix,
    Newlist,
    Sound,
    Filter,
    File,
    Generator,
}
