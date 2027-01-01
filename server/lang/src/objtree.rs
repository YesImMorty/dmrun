//! Stable, source-ordered DreamMaker object tree.

use crate::{bits, FastMap, FastSet};
use rayon::prelude::*;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Deref, Index, IndexMut, Range};
use std::sync::Arc;

use crate::ast::{
    AssignOp, BinaryOp, Block, Expression, Follow, Ident, InputType, Parameter, PathOp,
    ProcDeclKind, Term, UnaryOp, VarType, VarTypeFlags,
};
use crate::constants::{Arguments, Constant, Pop};
use crate::{Context, DMError, Location, Severity};

/// Thin-pointer interned key for `OrderedMap` so `OrderedMap` preserves its
/// `&String` API across the workspace while `Ident2` uses `Arc<str>`.
#[derive(Clone, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct MemberKey(Arc<String>);

impl MemberKey {
    #[inline]
    pub(crate) fn ptr_id(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    #[inline]
    pub(crate) fn as_string(&self) -> &String {
        &self.0
    }

    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl std::borrow::Borrow<str> for MemberKey {
    fn borrow(&self) -> &str { self.as_str() }
}

impl Deref for MemberKey {
    type Target = str;
    fn deref(&self) -> &Self::Target { self.as_str() }
}

impl From<String> for MemberKey {
    fn from(value: String) -> Self { Self(Arc::new(value)) }
}

impl From<&str> for MemberKey {
    fn from(value: &str) -> Self { Self(Arc::new(value.to_owned())) }
}

impl PartialEq<str> for MemberKey {
    fn eq(&self, other: &str) -> bool { self.as_str() == other }
}

impl PartialEq<&str> for MemberKey {
    fn eq(&self, other: &&str) -> bool { self.as_str() == *other }
}

impl fmt::Debug for MemberKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Debug::fmt(self.as_str(), f) }
}

// Most types have very few members. Keep those as a single Vec, and
// promote larger sets to an indexed representation without growing Type.
// Only the source-ordered entries are part of the compiled image.
const INDEX_THRESHOLD: usize = 32;
type Members<V> = Vec<(MemberKey, V)>;

#[derive(Clone, PartialEq)]
enum Entries<V> {
    Small(Members<V>),
    Indexed(Box<(Members<V>, FastMap<MemberKey, usize>)>),
}

impl<V> Default for Entries<V> {
    fn default() -> Self { Self::Small(Vec::new()) }
}

impl<V> Deref for Entries<V> {
    type Target = [(MemberKey, V)];
    fn deref(&self) -> &Self::Target {
        match self { Self::Small(items) => items, Self::Indexed(pair) => &pair.0 }
    }
}

impl<V> std::ops::DerefMut for Entries<V> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self { Self::Small(items) => items, Self::Indexed(pair) => &mut pair.0 }
    }
}

impl<V> Entries<V> {
    fn build(items: Members<V>) -> Self {
        if items.len() < INDEX_THRESHOLD { return Self::Small(items); }
        let index = items.iter().enumerate().map(|(i, (key, _))| (key.clone(), i)).collect();
        Self::Indexed(Box::new((items, index)))
    }

    fn append(&mut self, key: MemberKey, value: V) {
        match self {
            Self::Small(items) => {
                if items.is_empty() { items.reserve_exact(1); }
                items.push((key, value));
                if items.len() == INDEX_THRESHOLD {
                    *self = Self::build(std::mem::take(items));
                }
            }
            Self::Indexed(pair) => {
                pair.1.insert(key.clone(), pair.0.len());
                pair.0.push((key, value));
            }
        }
    }
}

impl<V: fmt::Debug> fmt::Debug for Entries<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.deref().fmt(f) }
}

impl<V: serde::Serialize> serde::Serialize for Entries<V> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.deref().serialize(serializer)
    }
}

impl<'de, V: serde::Deserialize<'de>> serde::Deserialize<'de> for Entries<V> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Members::deserialize(deserializer).map(Self::build)
    }
}

/// An insertion-ordered map with the small API used by the runtime.
///
/// Keys are allocated once. Replacing a value never changes its position.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OrderedMap<V> {
    entries: Entries<V>,
}

impl<V> OrderedMap<V> {
    pub fn new() -> Self { Self { entries: Entries::default() } }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &V)> {
        self.entries.iter().map(|(key, value)| (key.as_string(), value))
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut V)> {
        self.entries.iter_mut().map(|(key, value)| (key.as_string(), value))
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> { self.entries.iter().map(|(key, _)| key.as_string()) }
    pub fn values(&self) -> impl Iterator<Item = &V> { self.entries.iter().map(|(_, value)| value) }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> { self.entries.iter_mut().map(|(_, value)| value) }
    pub fn contains_key(&self, name: &str) -> bool { self.position(name).is_some() }
    pub fn get(&self, name: &str) -> Option<&V> {
        self.position(name).map(|index| &self.entries[index].1)
    }
    pub fn get_mut(&mut self, name: &str) -> Option<&mut V> {
        let index = self.position(name)?;
        Some(&mut self.entries[index].1)
    }
    pub fn get_key_value(&self, name: &str) -> Option<(&String, &V)> {
        self.position(name).map(|index| {
            let (key, value) = &self.entries[index];
            (key.as_string(), value)
        })
    }
    pub fn insert(&mut self, name: String, value: V) -> Option<V> {
        if let Some(index) = self.position(&name) {
            return Some(std::mem::replace(&mut self.entries[index].1, value));
        }
        self.entries.append(name.into(), value);
        None
    }
    pub fn get_or_insert_with(&mut self, name: String, make: impl FnOnce() -> V) -> &mut V {
        let index = match self.position(&name) {
            Some(index) => index,
            None => {
                self.entries.append(name.into(), make());
                self.entries.len() - 1
            }
        };
        &mut self.entries[index].1
    }
    pub(crate) fn raw_entries(&self) -> &[(MemberKey, V)] {
        &self.entries
    }

    fn compact(&mut self, members: &mut FastSet<MemberKey>) {
        let mut items = match std::mem::take(&mut self.entries) {
            Entries::Small(items) => items,
            Entries::Indexed(pair) => pair.0,
        };
        items.shrink_to_fit();
        for (key, _) in &mut items {
            if let Some(shared) = members.get(key.as_str()) {
                *key = shared.clone();
            } else {
                members.insert(key.clone());
            }
        }
        self.entries = Entries::build(items);
    }

    fn position(&self, name: &str) -> Option<usize> {
        match &self.entries {
            Entries::Small(items) => items.iter().position(|(key, _)| key == name),
            Entries::Indexed(pair) => pair.1.get(name).copied(),
        }
    }
}

impl<V> Index<&str> for OrderedMap<V> {
    type Output = V;
    fn index(&self, name: &str) -> &V { self.get(name).expect("ordered-map key not found") }
}
impl<V> IndexMut<&str> for OrderedMap<V> {
    fn index_mut(&mut self, name: &str) -> &mut V { self.get_mut(name).expect("ordered-map key not found") }
}
impl<'a, V> IntoIterator for &'a OrderedMap<V> {
    type Item = (&'a String, &'a V);
    type IntoIter = std::iter::Map<std::slice::Iter<'a, (MemberKey, V)>, fn(&(MemberKey, V)) -> (&String, &V)>;
    fn into_iter(self) -> Self::IntoIter {
        fn split<V>((key, value): &(MemberKey, V)) -> (&String, &V) { (key.as_string(), value) }
        self.entries.iter().map(split::<V>)
    }
}
impl<'a, V> IntoIterator for &'a mut OrderedMap<V> {
    type Item = (&'a String, &'a mut V);
    type IntoIter = std::iter::Map<std::slice::IterMut<'a, (MemberKey, V)>, fn(&mut (MemberKey, V)) -> (&String, &mut V)>;
    fn into_iter(self) -> Self::IntoIter {
        fn split<V>((key, value): &mut (MemberKey, V)) -> (&String, &mut V) { (key.as_string(), value) }
        self.entries.iter_mut().map(split::<V>)
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize)]
pub struct SymbolId(u32);

#[derive(Copy, Clone, Debug)]
pub enum SymbolIdCategory { ObjectTree = 0, Preprocessor = 1, LocalVars = 2 }

#[derive(Debug)]
pub struct SymbolIdSource(SymbolId);

impl SymbolIdSource {
    pub fn new(category: SymbolIdCategory) -> Self {
        Self(SymbolId((category as u32) << 30))
    }
    pub fn allocate(&mut self) -> SymbolId {
        let result = self.0;
        self.0.0 = self.0.0.checked_add(1).expect("symbol id space exhausted");
        result
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DocCollection {
    pub lines: Box<[String]>,
}
impl DocCollection {
    pub fn extend(&mut self, other: Self) {
        if !other.lines.is_empty() {
            let mut lines = std::mem::take(&mut self.lines).into_vec();
            lines.extend(other.lines.into_vec());
            self.lines = lines.into_boxed_slice();
        }
    }
    pub fn is_empty(&self) -> bool { self.lines.is_empty() }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VarDeclaration {
    pub var_type: VarType,
    pub location: Location,
    pub id: SymbolId,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VarValue {
    pub location: Location,
    pub source_order: u64,
    pub declaration_order: usize,
    pub expression: Option<Expression>,
    pub constant: Option<Constant>,
    pub being_evaluated: bool,
    pub docs: DocCollection,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TypeVar {
    pub value: VarValue,
    pub declaration: Option<Box<VarDeclaration>>,
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProcFlags(u8);
impl ProcFlags {
    pub const FINAL: Self = Self(1);
    pub fn from_name(name: &str) -> Option<Self> { (name == "final").then_some(Self::FINAL) }
    pub fn is_final(self) -> bool { self == Self::FINAL }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ProcReturnType {
    InputType(InputType),
    TypePath(Vec<Ident>),
}
impl Default for ProcReturnType {
    fn default() -> Self { Self::InputType(InputType::empty()) }
}
impl ProcReturnType {
    pub fn is_empty(&self) -> bool { matches!(self, Self::InputType(kind) if kind.is_empty()) }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProcDeclBuilder {
    pub kind: ProcDeclKind,
    pub flags: ProcFlags,
}
impl ProcDeclBuilder {
    pub fn new(kind: ProcDeclKind, flags: Option<ProcFlags>) -> Self {
        Self { kind, flags: flags.unwrap_or_default() }
    }
    pub fn is_final(self) -> bool { self.flags.is_final() }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProcDeclaration {
    pub location: Location,
    pub kind: ProcDeclKind,
    pub return_type: ProcReturnType,
    pub flags: ProcFlags,
    pub id: SymbolId,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProcValue {
    pub declaration_order: usize,
    pub location: Location,
    pub is_declaration: bool,
    pub parameters: Box<[Parameter]>,
    pub docs: DocCollection,
    pub code: Option<Block>,
    pub body_range: Option<Box<Range<Location>>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TypeProc {
    pub value: Vec<ProcValue>,
    pub declaration: Option<Box<ProcDeclaration>>,
}
impl TypeProc {
    pub fn main_value(&self) -> &ProcValue { self.value.last().expect("proc has no definitions") }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Type {
    /// End of this type's lexical declaration group. Types supplied only by
    /// the engine become available after the first pass over user source.
    pub declaration_end: usize,
    pub path: String,
    path_last_slash: usize,
    pub location: Location,
    location_specificity: usize,
    pub vars: OrderedMap<TypeVar>,
    pub procs: OrderedMap<TypeProc>,
    parent_path: NodeIndex,
    parent_type: NodeIndex,
    pub docs: DocCollection,
    pub id: SymbolId,
    // Sorted by child name. Each name is already a suffix of the child's path.
    children: Vec<NodeIndex>,
}

impl Type {
    pub fn name(&self) -> &str {
        if self.is_root() { "" } else { &self.path[self.path_last_slash + 1..] }
    }
    pub fn parent_path_str(&self) -> &str { &self.path[..self.path_last_slash] }
    pub fn parent_path_index(&self) -> Option<NodeIndex> {
        (!self.is_root()).then_some(self.parent_path)
    }
    pub fn parent_type_index(&self) -> Option<NodeIndex> {
        (self.parent_type != NodeIndex::end()).then_some(self.parent_type)
    }
    pub fn is_root(&self) -> bool { self.path.is_empty() }
    pub fn pretty_path(&self) -> &str { if self.is_root() { "(global)" } else { &self.path } }
    pub fn is_subpath_of(&self, parent: &str) -> bool { ispath(&self.path, parent) }

    /// Clone this type's data for dynamic hot-reload attachment without duplicating the tree.
    pub fn clone_detached(&self, parent_path: NodeIndex, parent_type: NodeIndex) -> Self {
        Self {
            declaration_end: self.declaration_end,
            path: self.path.clone(),
            path_last_slash: self.path_last_slash,
            location: self.location,
            location_specificity: self.location_specificity,
            vars: self.vars.clone(),
            procs: self.procs.clone(),
            parent_path,
            parent_type,
            docs: self.docs.clone(),
            id: self.id,
            children: Vec::new(),
        }
    }

    /// Compact initializers and strip unused metadata so hot-added types match boot types.
    pub fn compact_for_runtime(&mut self) {
        compact_runtime_type(self.is_root(), self);
        strip_unused_type_metadata(self);
    }

    pub(crate) fn get_value<'a>(&'a self, name: &str, tree: &'a ObjectTree) -> Option<&'a VarValue> {
        let mut current = Some(self);
        while let Some(ty) = current {
            if let Some(var) = ty.vars.get(name) { return Some(&var.value); }
            current = tree.parent_of(ty);
        }
        None
    }
    pub(crate) fn get_var_declaration<'a>(&'a self, name: &str, tree: &'a ObjectTree) -> Option<&'a VarDeclaration> {
        let mut current = Some(self);
        while let Some(ty) = current {
            if let Some(declaration) = ty.vars.get(name).and_then(|var| var.declaration.as_ref()) {
                return Some(declaration);
            }
            current = tree.parent_of(ty);
        }
        None
    }
}

pub fn ispath(path: &str, parent: &str) -> bool {
    if path.is_empty() { return parent.is_empty() || parent == "/"; }
    let parent = parent.trim_end_matches('/');
    match path.strip_prefix(parent) {
        Some(rest) => rest.is_empty() || rest.starts_with('/'),
        None => false,
    }
}

#[derive(Copy, Clone)]
pub struct TypeRef<'a> { tree: &'a ObjectTree, idx: NodeIndex }
impl<'a> TypeRef<'a> {
    fn new(tree: &'a ObjectTree, idx: NodeIndex) -> Self { Self { tree, idx } }
    pub fn get(self) -> &'a Type { &self.tree[self.idx] }
    pub fn tree(self) -> &'a ObjectTree { self.tree }
    pub fn index(self) -> NodeIndex { self.idx }
    pub fn parent_path(&self) -> Option<Self> {
        (!self.is_root()).then(|| Self::new(self.tree, self.parent_path))
    }
    pub fn parent_type(&self) -> Option<Self> {
        self.parent_type_index().map(|idx| Self::new(self.tree, idx))
    }
    pub fn parent_type_without_root(&self) -> Option<Self> {
        self.parent_type().filter(|parent| !parent.is_root())
    }
    pub fn child(&self, name: &str) -> Option<Self> {
        let pos = self.tree.child_position(self.idx, name).ok()?;
        Some(Self::new(self.tree, self.children[pos]))
    }
    pub fn children(&self) -> impl Iterator<Item = TypeRef<'a>> + '_ {
        self.children.iter().map(|&idx| Self::new(self.tree, idx))
    }
    pub fn recurse(&self, visit: &mut impl FnMut(TypeRef<'a>)) {
        visit(*self);
        for child in self.children() { child.recurse(visit); }
    }
    pub fn visit_parent_types(&self, visit: &mut impl FnMut(TypeRef<'a>)) {
        let mut current = Some(*self);
        while let Some(ty) = current { visit(ty); current = ty.parent_type(); }
    }
    pub fn iter_parent_types(&self) -> impl Iterator<Item = TypeRef<'a>> {
        let mut next = Some(*self);
        std::iter::from_fn(move || {
            let current = next?;
            next = current.parent_type();
            Some(current)
        })
    }
    pub fn visit_parent_paths(&self, visit: &mut impl FnMut(TypeRef<'a>)) {
        let mut current = Some(*self);
        while let Some(ty) = current { visit(ty); current = ty.parent_path(); }
    }
    pub fn navigate(self, op: PathOp, name: &str) -> Option<Self> {
        match op {
            PathOp::Slash => self.child(name),
            PathOp::Dot => {
                let mut current = Some(self);
                while let Some(ty) = current {
                    if let Some(child) = ty.child(name) { return Some(child); }
                    current = ty.parent_path();
                }
                None
            }
            PathOp::Colon => self.child(name).or_else(|| {
                self.children().find_map(|child| child.navigate(PathOp::Colon, name))
            }),
        }
    }
    pub fn navigate_path<S: AsRef<str>>(self, pieces: &[(PathOp, S)]) -> Option<NavigatePathResult<'a>> {
        let mut current = if matches!(pieces.first(), Some((PathOp::Slash, _))) { self.tree.root() } else { self };
        let mut iter = pieces.iter();
        while let Some((op, piece)) = iter.next() {
            let name = piece.as_ref();
            if let Some(kind) = proc_kind(name) {
                if let Some((_, proc_name)) = iter.next() {
                    return current.get_proc(proc_name.as_ref()).map(|proc| NavigatePathResult::ProcPath(proc, kind));
                }
                return Some(NavigatePathResult::ProcGroup(current, kind));
            }
            current = current.navigate(*op, name)?;
        }
        Some(NavigatePathResult::Type(current))
    }
    pub fn is_subtype_of(self, parent: &Type) -> bool {
        let mut current = Some(self);
        while let Some(ty) = current {
            if std::ptr::eq(ty.get(), parent) { return true; }
            current = ty.parent_type();
        }
        false
    }
    pub fn get_value(self, name: &str) -> Option<&'a VarValue> { self.get().get_value(name, self.tree) }
    pub fn get_var_declaration(self, name: &str) -> Option<&'a VarDeclaration> {
        self.get().get_var_declaration(name, self.tree)
    }
    pub fn get_proc(self, name: &str) -> Option<ProcRef<'a>> {
        let mut current = Some(self);
        while let Some(ty) = current {
            if let Some((key, proc)) = ty.get().procs.get_key_value(name) {
                if !proc.value.is_empty() {
                    return Some(ProcRef { ty, list: &proc.value, name: key, idx: proc.value.len() - 1 });
                }
            }
            current = ty.parent_type();
        }
        None
    }
    pub fn get_proc_declaration(self, name: &str) -> Option<&'a ProcDeclaration> {
        let mut current = Some(self);
        while let Some(ty) = current {
            if let Some(declaration) = ty.get().procs.get(name).and_then(|proc| proc.declaration.as_ref()) {
                return Some(declaration);
            }
            current = ty.parent_type();
        }
        None
    }
    pub fn iter_self_procs(self) -> impl Iterator<Item = ProcRef<'a>> {
        self.get().procs.iter().flat_map(move |(name, proc)| {
            (0..proc.value.len()).map(move |idx| ProcRef { ty: self, list: &proc.value, name, idx })
        })
    }
}
impl<'a> Deref for TypeRef<'a> {
    type Target = Type;
    fn deref(&self) -> &Type { self.get() }
}
impl fmt::Debug for TypeRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}({})", self.path, self.idx.index()) }
}
impl fmt::Display for TypeRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.pretty_path()) }
}
impl PartialEq for TypeRef<'_> {
    fn eq(&self, other: &Self) -> bool { std::ptr::eq(self.tree, other.tree) && self.idx == other.idx }
}
impl Eq for TypeRef<'_> {}
impl Hash for TypeRef<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) { self.idx.hash(state); }
}

#[derive(Debug, Copy, Clone)]
pub enum NavigatePathResult<'a> {
    Type(TypeRef<'a>),
    ProcGroup(TypeRef<'a>, ProcDeclKind),
    ProcPath(ProcRef<'a>, ProcDeclKind),
}
impl<'a> NavigatePathResult<'a> {
    pub fn ty(self) -> TypeRef<'a> {
        match self {
            Self::Type(ty) | Self::ProcGroup(ty, _) => ty,
            Self::ProcPath(proc, _) => proc.ty(),
        }
    }
    pub fn to_path(self) -> Vec<Ident> {
        let mut path: Vec<_> = self.ty().path.split('/').filter(|part| !part.is_empty()).map(str::to_owned).collect();
        match self {
            Self::Type(_) => {}
            Self::ProcGroup(_, kind) => path.push(proc_kind_name(kind).into()),
            Self::ProcPath(proc, kind) => {
                path.push(proc_kind_name(kind).into());
                path.push(proc.name().to_owned());
            }
        }
        path
    }
}

#[derive(Clone, Copy)]
pub struct ProcRef<'a> {
    ty: TypeRef<'a>,
    list: &'a [ProcValue],
    name: &'a str,
    idx: usize,
}
impl<'a> ProcRef<'a> {
    pub fn get(self) -> &'a ProcValue { &self.list[self.idx] }
    pub fn ty(self) -> TypeRef<'a> { self.ty }
    pub fn name(&self) -> &str { self.name }
    pub fn index(self) -> usize { self.idx }
    pub fn tree(self) -> &'a ObjectTree { self.ty.tree() }
    pub fn is_builtin(self) -> bool { self.get().location.is_builtins() }
    pub fn parent_proc(self) -> Option<Self> {
        if let Some(idx) = self.idx.checked_sub(1) {
            Some(Self { idx, ..self })
        } else {
            self.ty.parent_type().and_then(|ty| ty.get_proc(self.name))
        }
    }
    pub fn is_externally_visible(self) -> bool { self.idx + 1 == self.list.len() }
    pub fn is_varargs(self) -> bool { self.parameters.iter().any(|parameter| parameter.name == "...") }
    pub fn get_declaration(self) -> Option<&'a ProcDeclaration> { self.ty.get_proc_declaration(self.name) }
    pub fn recurse_children(self, visit: &mut impl FnMut(ProcRef<'a>)) {
        self.ty.recurse(&mut |ty| {
            if let Some(proc) = ty.get().procs.get(self.name) {
                if !proc.value.is_empty() {
                    visit(ProcRef { ty, list: &proc.value, name: self.name, idx: proc.value.len() - 1 });
                }
            }
        });
    }
}
impl<'a> Deref for ProcRef<'a> {
    type Target = ProcValue;
    fn deref(&self) -> &ProcValue { self.get() }
}
impl fmt::Debug for ProcRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}/proc/{}[{}/{}]", self.ty, self.name, self.idx, self.list.len())
    }
}
impl fmt::Display for ProcRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/proc/{}", self.ty.path, self.name)?;
        if self.list.len() > 1 { write!(f, "[{}/{}]", self.idx, self.list.len())?; }
        Ok(())
    }
}
impl PartialEq for ProcRef<'_> {
    fn eq(&self, other: &Self) -> bool { self.ty == other.ty && self.name == other.name && self.idx == other.idx }
}
impl Eq for ProcRef<'_> {}
impl Hash for ProcRef<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) { self.ty.hash(state); self.name.hash(state); self.idx.hash(state); }
}

fn compact_runtime_type(is_root: bool, ty: &mut Type) {
    for var in ty.vars.values_mut() {
        let value = &mut var.value;
        let Some(expr) = value.expression.as_ref() else { continue };
        if matches!(value.constant, Some(Constant::List(_) | Constant::Call(..) | Constant::New { .. })) {
            value.constant = None;
            continue;
        }
        if is_root || var.declaration.as_ref().is_some_and(|d| d.var_type.flags.is_static()) {
            continue;
        }
        let identical = match (expr.as_term(), &value.constant) {
            (Some(Term::Null), Some(Constant::Null(_))) => true,
            (Some(Term::Int(a)), Some(Constant::Float(b))) => (*a as f32).to_bits() == b.to_bits(),
            (Some(Term::Float(a)), Some(Constant::Float(b))) => a.to_bits() == b.to_bits(),
            (Some(Term::String(a)), Some(Constant::String(b))) => !a.is_raw() && a == b,
            _ => false,
        };
        if identical {
            value.expression = None;
        }
    }
}

fn strip_unused_type_metadata(ty: &mut Type) {
    ty.docs = DocCollection::default();
    for var in ty.vars.values_mut() {
        var.value.docs = DocCollection::default();
    }
    for proc in ty.procs.values_mut() {
        if let Some(decl) = proc.declaration.as_mut() {
            decl.return_type = ProcReturnType::default();
        }
        for pv in &mut proc.value {
            pv.docs = DocCollection::default();
            pv.body_range = None;
        }
    }
}

#[derive(Debug)]
pub struct ObjectTree {
    graph: Vec<Type>,
    types: FastMap<Box<str>, NodeIndex>,
    pragmas: crate::PragmaState,
}
impl Default for ObjectTree {
    fn default() -> Self { ObjectTreeBuilder::default().skip_finish() }
}
impl ObjectTree {
    /// Pragma settings recorded during compilation of this environment.
    pub fn pragmas(&self) -> &crate::PragmaState {
        &self.pragmas
    }
    /// After folding, the runtime evaluates mutable initializers from source.
    /// Keep their executable expression and release the unused folded copy.
    /// Plain instance literals, conversely, can use their folded scalar alone.
    pub fn compact_runtime_initializers(&mut self) {
        if self.graph.len() >= 1024 {
            self.graph
                .par_iter_mut()
                .enumerate()
                .for_each(|(i, ty)| compact_runtime_type(i == 0, ty));
        } else {
            for (i, ty) in self.graph.iter_mut().enumerate() {
                compact_runtime_type(i == 0, ty);
            }
        }
    }

    /// Drop doc comments, return-type annotations and body ranges unused at runtime.
    pub fn strip_unused_metadata(&mut self) {
        if self.graph.len() >= 1024 {
            self.graph.par_iter_mut().for_each(strip_unused_type_metadata);
        } else {
            for ty in &mut self.graph {
                strip_unused_type_metadata(ty);
            }
        }
    }

    pub fn with_builtins() -> Self {
        let mut builder = ObjectTreeBuilder::default();
        builder.register_builtins();
        builder.assign_parent_types(&Context::default());
        builder.skip_finish()
    }
    pub fn type_count(&self) -> usize { self.graph.len() }
    fn child_position(&self, parent: NodeIndex, name: &str) -> Result<usize, usize> {
        self[parent].children.binary_search_by(|idx| self[*idx].name().cmp(name))
    }
    pub fn node_indices(&self) -> impl Iterator<Item = NodeIndex> { (0..self.graph.len()).map(NodeIndex::new) }
    pub fn iter_types(&self) -> impl Iterator<Item = TypeRef<'_>> {
        self.node_indices().map(move |idx| TypeRef::new(self, idx))
    }
    pub fn root(&self) -> TypeRef<'_> { TypeRef::new(self, NodeIndex::new(0)) }
    pub fn find(&self, path: &str) -> Option<TypeRef<'_>> {
        if path.is_empty() { Some(self.root()) } else { self.types.get(path).map(|&idx| TypeRef::new(self, idx)) }
    }
    pub fn expect(&self, path: &str) -> TypeRef<'_> { self.find(path).unwrap_or_else(|| panic!("type not found: {path:?}")) }
    pub fn parent_of(&self, ty: &Type) -> Option<&Type> {
        self.graph.get(ty.parent_type.index())
    }
    pub fn type_by_path<I>(&self, path: I) -> Option<TypeRef<'_>>
    where I: IntoIterator, I::Item: AsRef<str> {
        let (exact, ty) = self.type_by_path_approx(path);
        exact.then_some(ty)
    }
    pub fn type_by_path_approx<I>(&self, path: I) -> (bool, TypeRef<'_>)
    where I: IntoIterator, I::Item: AsRef<str> {
        let mut current = NodeIndex::new(0);
        let mut first = true;
        for part in path {
            let name = part.as_ref();
            let ty = TypeRef::new(self, current);
            let Some(child) = ty.child(name) else { return (false, ty) };
            current = child.idx;
            if first && name == "list" { break; }
            first = false;
        }
        (true, TypeRef::new(self, current))
    }
    pub fn type_by_constant(&self, constant: &Constant) -> Option<TypeRef<'_>> {
        match constant {
            Constant::String(path) => self.find(path),
            Constant::Prefab(pop) => self.type_by_path(pop.path.iter()),
            _ => None,
        }
    }
    pub fn drop_code(&mut self) {
        for ty in &mut self.graph {
            for proc in ty.procs.values_mut() {
                for value in &mut proc.value { value.code = None; }
            }
        }
    }
}
impl Index<NodeIndex> for ObjectTree {
    type Output = Type;
    fn index(&self, idx: NodeIndex) -> &Type { self.graph.get(idx.index()).expect("node index out of range") }
}
impl IndexMut<NodeIndex> for ObjectTree {
    fn index_mut(&mut self, idx: NodeIndex) -> &mut Type { self.graph.get_mut(idx.index()).expect("node index out of range") }
}

// Child lists are traversed in reverse insertion order for the DFS stack.
// Index zero denotes the root and therefore can never be a child or sibling.
#[derive(Default, Clone, Copy)]
struct DeclarationLinks {
    last_child: u32,
    previous: u32,
}

pub struct ObjectTreeBuilder {
    inner: ObjectTree,
    symbols: SymbolIdSource,
    next_var_order: u64,
    // DreamMaker visits the lexical declaration tree depth first. Keep this
    // separate from inheritance and from the source order of field writes.
    pub(crate) declaration_node: usize,
    declaration_children: Vec<DeclarationLinks>,
    declaration_parts: FastMap<Box<str>, u32>,
    declaration_names: FastMap<(u32, u32), u32>,
}
impl Default for ObjectTreeBuilder {
    fn default() -> Self {
        let mut symbols = SymbolIdSource::new(SymbolIdCategory::ObjectTree);
        let root = Type {
            declaration_end: 0, path: String::new(), path_last_slash: usize::MAX, location: Location::builtins(),
            location_specificity: 0, vars: OrderedMap::new(), procs: OrderedMap::new(),
            parent_path: NodeIndex::end(), parent_type: NodeIndex::end(), docs: DocCollection::default(),
            id: symbols.allocate(), children: Vec::new(),
        };
        let mut declaration_parts = FastMap::default();
        declaration_parts.insert(Box::from("var"), 0);
        let mut declaration_names = FastMap::default();
        declaration_names.insert((0, 0), 1);
        Self {
            inner: ObjectTree { graph: vec![root], types: FastMap::default(), pragmas: crate::PragmaState::default() },
            symbols,
            next_var_order: 1,
            declaration_node: 0,
            // The explicit /var group already exists before user source.
            declaration_children: vec![DeclarationLinks { last_child: 1, previous: 0 }, DeclarationLinks::default()],
            declaration_parts,
            declaration_names,
        }
    }
}
impl ObjectTreeBuilder {
    // Member slots are append-only. Mark the entire overload set so reordering
    // definitions by lexical declaration-tree position cannot shift a mark.
    pub(crate) fn proc_slot(&self, owner: NodeIndex, name: &str) -> usize {
        self.inner[owner].procs.position(name).expect("registered procedure")
    }

    pub(crate) fn resolve_relative_prefabs(
        &mut self,
        context: &Context,
        names: &mut crate::body_store::Names,
        include_vars: bool,
        procs: std::collections::BTreeSet<(NodeIndex, usize)>,
    ) {
        if !include_vars && procs.is_empty() {
            return;
        }
        let decl_order = self.build_decl_order();
        if include_vars {
            for owner in self.inner.node_indices() {
                for slot in 0..self.inner[owner].vars.len() {
                    let Some(mut expr) = self.inner[owner].vars.entries[slot].1.value.expression.take() else { continue };
                    let scope = PathScope {
                        context,
                        tree: &self.inner,
                        owner,
                        scope_kind: ScopeKind::Type,
                        active_proc: None,
                        decl_order: Some(&decl_order),
                    };
                    let empty_locals = LocalTypeEnv::default();
                    resolve_prefabs_in_expr(scope, &empty_locals, &mut expr);
                    self.inner[owner].vars.entries[slot].1.value.expression = Some(expr);
                }
            }
        }
        let mut visited = FastSet::default();
        for (owner, slot) in procs {
            let decl_kind = self.inner[owner].procs.entries[slot].1.declaration
                .as_deref()
                .filter(|d| !d.location.is_builtins())
                .map(|d| d.kind);
            let mut definitions = std::mem::take(&mut self.inner[owner].procs.entries[slot].1.value);
            let has_override = definitions.iter().any(|v| !v.location.is_builtins() && !v.is_declaration);
            let active_proc = Some((owner, slot, has_override));
            for proc in &mut definitions {
                let scope_kind = if proc.is_declaration && !proc.location.is_builtins() {
                    match decl_kind {
                        Some(ProcDeclKind::Proc) => ScopeKind::Proc,
                        Some(ProcDeclKind::Verb) => ScopeKind::Verb,
                        None => ScopeKind::Type,
                    }
                } else {
                    ScopeKind::Type
                };
                let scope = PathScope {
                    context,
                    tree: &self.inner,
                    owner,
                    scope_kind,
                    active_proc,
                    decl_order: Some(&decl_order),
                };
                let mut locals = LocalTypeEnv::from_params(&proc.parameters);
                for param in &mut proc.parameters {
                    if let Some(expr) = &mut param.default {
                        resolve_prefabs_in_expr(scope, &locals, expr);
                    }
                    if let Some(expr) = &mut param.in_list {
                        resolve_prefabs_in_expr(scope, &locals, expr);
                    }
                }
                if let Some(block) = &mut proc.code {
                    locals.collect_block(block);
                    visited.clear();
                    resolve_prefabs_in_block(scope, &locals, block, names, &mut visited);
                }
            }
            self.inner[owner].procs.entries[slot].1.value = definitions;
        }
    }

    /// Resolve relative prefabs in a single-file fragment against an existing
    /// baseline tree. Returns `false` if any owner or path cannot be resolved
    /// cleanly (so hot reload falls back to a full-tree diff).
    pub(crate) fn resolve_fragment_relative_prefabs(
        &mut self,
        baseline: &ObjectTree,
        names: &mut crate::body_store::Names,
        include_vars: bool,
        procs: std::collections::BTreeSet<(NodeIndex, usize)>,
    ) -> bool {
        if !include_vars && procs.is_empty() {
            return true;
        }
        let tmp_ctx = Context::default();
        if include_vars {
            for owner in self.inner.node_indices() {
                let has_var_expr = self.inner[owner].vars.values().any(|v| v.value.expression.is_some());
                if !has_var_expr {
                    continue;
                }
                let Some(base_owner) = baseline.find(&self.inner[owner].path) else {
                    return false;
                };
                for slot in 0..self.inner[owner].vars.len() {
                    let Some(mut expr) = self.inner[owner].vars.entries[slot].1.value.expression.take() else { continue };
                    let scope = PathScope {
                        context: &tmp_ctx,
                        tree: baseline,
                        owner: base_owner.index(),
                        scope_kind: ScopeKind::Type,
                        active_proc: None,
                        decl_order: None,
                    };
                    let empty_locals = LocalTypeEnv::default();
                    resolve_prefabs_in_expr(scope, &empty_locals, &mut expr);
                    self.inner[owner].vars.entries[slot].1.value.expression = Some(expr);
                    if !tmp_ctx.errors().is_empty() {
                        return false;
                    }
                }
            }
        }
        let mut visited = FastSet::default();
        for (owner, slot) in procs {
            let Some(base_owner) = baseline.find(&self.inner[owner].path) else {
                return false;
            };
            let decl_kind = self.inner[owner].procs.entries[slot].1.declaration
                .as_deref()
                .filter(|d| !d.location.is_builtins())
                .map(|d| d.kind);
            let mut definitions = std::mem::take(&mut self.inner[owner].procs.entries[slot].1.value);
            for proc in &mut definitions {
                let scope_kind = if proc.is_declaration && !proc.location.is_builtins() {
                    match decl_kind {
                        Some(ProcDeclKind::Proc) => ScopeKind::Proc,
                        Some(ProcDeclKind::Verb) => ScopeKind::Verb,
                        None => ScopeKind::Type,
                    }
                } else {
                    ScopeKind::Type
                };
                let scope = PathScope {
                    context: &tmp_ctx,
                    tree: baseline,
                    owner: base_owner.index(),
                    scope_kind,
                    active_proc: None,
                    decl_order: None,
                };
                let mut locals = LocalTypeEnv::from_params(&proc.parameters);
                for param in &mut proc.parameters {
                    if let Some(expr) = &mut param.default {
                        resolve_prefabs_in_expr(scope, &locals, expr);
                    }
                    if let Some(expr) = &mut param.in_list {
                        resolve_prefabs_in_expr(scope, &locals, expr);
                    }
                }
                if let Some(block) = &mut proc.code {
                    locals.collect_block(block);
                    visited.clear();
                    resolve_prefabs_in_block(scope, &locals, block, names, &mut visited);
                }
            }
            self.inner[owner].procs.entries[slot].1.value = definitions;
            if !tmp_ctx.errors().is_empty() {
                return false;
            }
        }
        let ok = tmp_ctx.errors().is_empty();
        ok
    }

    fn build_decl_order(&self) -> DeclOrder {
        let count = self.inner.graph.len();
        let mut nodes: Vec<Option<u32>> = Vec::with_capacity(count);
        let mut types = Vec::with_capacity(count);
        let mut proc_groups = Vec::with_capacity(count);
        let mut verb_groups = Vec::with_capacity(count);
        let proc_part = self.declaration_parts.get("proc").copied();
        let verb_part = self.declaration_parts.get("verb").copied();
        for ty in &self.inner.graph {
            let node = if ty.is_root() {
                Some(0u32)
            } else {
                let parent = nodes[ty.parent_path.index()];
                parent.and_then(|parent| {
                    let &part = self.declaration_parts.get(ty.name())?;
                    self.declaration_names.get(&(parent, part)).copied()
                })
            };
            nodes.push(node);
            types.push(node.unwrap_or(u32::MAX));
            proc_groups.push(
                node.and_then(|n| proc_part.and_then(|p| self.declaration_names.get(&(n, p)).copied()))
                    .unwrap_or(u32::MAX),
            );
            verb_groups.push(
                node.and_then(|n| verb_part.and_then(|p| self.declaration_names.get(&(n, p)).copied()))
                    .unwrap_or(u32::MAX),
            );
        }
        DeclOrder { types, proc_groups, verb_groups }
    }

    pub(crate) fn compact(&mut self, _names: &mut crate::body_store::Names) {
        self.inner.graph.shrink_to_fit();
        let mut members: FastSet<MemberKey> = FastSet::default();
        for ty in &mut self.inner.graph {
            ty.children.shrink_to_fit();
            ty.vars.compact(&mut members);
            ty.procs.compact(&mut members);
            for proc in ty.procs.values_mut() {
                proc.value.shrink_to_fit();
            }
        }
    }

    pub(crate) fn enter_declaration(&mut self, name: Option<&str>) {
        let parent = self.declaration_node;
        let next = self.declaration_children.len();
        let child = u32::try_from(next).expect("too many declarations");
        let node = if let Some(name) = name {
            let part = match self.declaration_parts.get(name) {
                Some(&id) => id,
                None => {
                    let id = self.declaration_parts.len() as u32;
                    self.declaration_parts.insert(name.into(), id);
                    id
                }
            };
            *self.declaration_names.entry((parent as u32, part)).or_insert(child) as usize
        } else {
            next
        };
        if node == next {
            let previous = std::mem::replace(&mut self.declaration_children[parent].last_child, child);
            self.declaration_children.push(DeclarationLinks { last_child: 0, previous });
        }
        self.declaration_node = node;
    }

    fn declaration_node_of_type(&self, ty: NodeIndex) -> Option<usize> {
        let mut node = 0u32;
        for part in self.inner[ty].path.split('/').filter(|part| !part.is_empty()) {
            let &part_id = self.declaration_parts.get(part)?;
            node = *self.declaration_names.get(&(node, part_id))?;
        }
        Some(node as usize)
    }

    fn add_unnamed_declaration_child(&mut self, parent: usize) -> usize {
        let next = self.declaration_children.len();
        let child = u32::try_from(next).expect("too many declarations");
        let previous = std::mem::replace(&mut self.declaration_children[parent].last_child, child);
        self.declaration_children.push(DeclarationLinks { last_child: 0, previous });
        next
    }

    fn number_declarations(&mut self, context: Option<&Context>) {
        let mut ranks = vec![0; self.declaration_children.len()];
        let mut stack = vec![0];
        let mut rank = 0;
        while let Some(node) = stack.pop() {
            ranks[node] = rank;
            rank += 1;
            let mut child = self.declaration_children[node].last_child;
            while child != 0 {
                stack.push(child as usize);
                child = self.declaration_children[child as usize].previous;
            }
        }
        let mut ends = ranks.clone();
        for (node, children) in self.declaration_children.iter().enumerate().rev() {
            if children.last_child != 0 { ends[node] = ends[children.last_child as usize]; }
        }
        // Graph insertion always precedes its children. Reuse the lexical
        // parent's lookup instead of splitting and allocating its full path.
        let mut nodes = Vec::with_capacity(self.inner.graph.len());
        for ty in &mut self.inner.graph {
            let node = if ty.is_root() {
                Some(0u32)
            } else {
                let parent: Option<u32> = nodes[ty.parent_path.index()];
                parent.and_then(|parent| {
                    let &part = self.declaration_parts.get(ty.name())?;
                    self.declaration_names.get(&(parent, part)).copied()
                })
            };
            nodes.push(node);
            ty.declaration_end = node.map_or(usize::MAX, |node| ends[node as usize]);
            for (_, var) in &mut ty.vars {
                var.value.declaration_order = ranks[var.value.declaration_order];
            }
            let ty_path = ty.path.as_str();
            for (name, proc) in &mut ty.procs {
                for def in &mut proc.value {
                    def.declaration_order = ranks[def.declaration_order];
                }
                if proc.value.len() > 1 {
                    proc.value.sort_by_key(|def| (!def.location.is_builtins(), def.declaration_order));
                }
                if let Some(ctx) = context {
                    if let Some(decl) = proc.value.iter().find(|v| v.is_declaration && !v.location.is_builtins()) {
                        if let Some(ov) = proc.value.iter().find(|v| {
                            !v.location.is_builtins() && !v.is_declaration && v.declaration_order < decl.declaration_order
                        }) {
                            DMError::new(ov.location, format!("override of {ty_path}/{name} precedes definition"))
                                .set_severity(Severity::Hint)
                                .register(ctx);
                        }
                    }
                }
            }
        }
    }

    pub fn get_path(&self, index: NodeIndex) -> &str { &self.inner[index].path }
    pub fn extend_docs(&mut self, index: NodeIndex, docs: DocCollection) { self.inner[index].docs.extend(docs); }
    pub fn root_index(&self) -> NodeIndex { NodeIndex::new(0) }
    pub fn register_builtins(&mut self) { crate::builtins::register_builtins(self); }

    pub fn require_type(&mut self, location: Location, path: &str) -> NodeIndex {
        if path.is_empty() || path == "/" { return self.root_index(); }
        let specificity = path.split('/').filter(|part| !part.is_empty()).count() + 1;
        if let Some(&found) = self.inner.types.get(path) {
            // Match subtype_or_add's location updates even when the complete
            // owner path is known (including previously implicit ancestors).
            let mut current = found;
            while current != self.root_index() {
                let ty = &mut self.inner[current];
                if specificity < ty.location_specificity {
                    ty.location = location;
                    ty.location_specificity = specificity;
                }
                current = ty.parent_path;
            }
            return found;
        }
        let mut current = self.root_index();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            current = self.subtype_or_add(location, current, part, specificity);
        }
        current
    }

    pub fn add_type<'a>(&mut self, location: Location, path: impl IntoIterator<Item = &'a str>, docs: DocCollection) -> Result<&mut Type, DMError> {
        let parts: Vec<_> = path.into_iter().collect();
        if parts.is_empty() { return Err(DMError::new(location, "cannot declare root as a type")); }
        let full = format!("/{}", parts.join("/"));
        let idx = self.require_type(location, &full);
        self.inner[idx].docs.extend(docs);
        Ok(&mut self.inner[idx])
    }

    pub fn finish(mut self, context: &Context, parser_fatal_errored: bool) -> ObjectTree {
        self.inner.pragmas = context.pragmas().clone();
        self.number_declarations(Some(context));
        drop(std::mem::take(&mut self.declaration_parts));
        drop(std::mem::take(&mut self.declaration_names));
        drop(std::mem::take(&mut self.declaration_children));
        self.assign_parent_types(context);
        if !parser_fatal_errored {
            apply_world_icon_size(&mut self.inner);
            evaluate_all(context, &mut self.inner);
        }
        self.inner
    }
    pub fn skip_finish(mut self) -> ObjectTree {
        self.number_declarations(None);
        self.inner
    }

    fn assign_parent_types(&mut self, context: &Context) {
        for idx in self.inner.node_indices().skip(1) {
            let path = self.inner[idx].path.as_str();
            let no_parent = matches!(path,
                "/datum" | "/list" | "/alist" | "/savefile" | "/world" | "/vector" | "/pixloc" | "/callee");
            let override_value = self.inner[idx].vars.get("parent_type")
                .map(|var| &var.value)
                .filter(|value| value.constant.is_some() || value.expression.is_some());
            let parent_idx = if no_parent {
                if let Some(value) = override_value {
                    context.register_error(DMError::new(value.location, format!("not allowed to change {path}/parent_type")));
                }
                NodeIndex::end()
            } else if override_value.is_none() && self.inner[idx].parent_path != self.root_index() {
                // Every nested type already knows its lexical parent.
                self.inner[idx].parent_path
            } else {
                let explicit;
                let (parent, location) = if let Some(value) = override_value {
                    explicit = parent_constant(value.constant.as_ref(), value.expression.as_ref());
                    let Some(parent) = explicit.as_deref().filter(|p| !p.is_empty() || path == "/client") else {
                        context.register_error(DMError::new(value.location, format!("invalid parent type for {path}")));
                        self.inner[idx].parent_type = self.root_index();
                        continue;
                    };
                    (parent, value.location)
                } else {
                    let parent = match path {
                        "/turf" | "/area" => "/atom",
                        "/obj" | "/mob" => "/atom/movable",
                        "/client" => "",
                        _ => "/datum",
                    };
                    (parent, self.inner[idx].location)
                };
                if parent.is_empty() {
                    NodeIndex::end()
                } else if let Some(&idx) = self.inner.types.get(parent) {
                    idx
                } else {
                    context.register_error(DMError::new(location, format!("bad parent type for {path}: {parent}")));
                    self.root_index()
                }
            };
            self.inner[idx].parent_type = parent_idx;
        }
        // Each walk marks its own chain. A previous walk has already checked
        // the entire tail and broken any cycle, so each node is visited once.
        let mut seen = vec![NodeIndex::end(); self.inner.type_count()];
        for start in self.inner.node_indices() {
            let mut current = Some(start);
            while let Some(idx) = current {
                if seen[idx.index()] == start {
                    self.inner[idx].parent_type = self.root_index();
                    context.register_error(DMError::new(self.inner[idx].location, format!("parent_type cycle involving {}", self.inner[idx].path)));
                    break;
                }
                if seen[idx.index()] != NodeIndex::end() { break; }
                seen[idx.index()] = start;
                current = self.inner[idx].parent_type_index();
            }
        }
    }

    pub(crate) fn subtype_or_add(&mut self, location: Location, parent: NodeIndex, child: &str, specificity: usize) -> NodeIndex {
        let insert_at = match self.inner.child_position(parent, child) {
            Ok(pos) => {
                let target = self.inner[parent].children[pos];
                let ty = &mut self.inner[target];
                if specificity < ty.location_specificity {
                    ty.location = location;
                    ty.location_specificity = specificity;
                }
                return target;
            }
            Err(pos) => pos,
        };
        let prefix = &self.inner[parent].path;
        let mut path = String::with_capacity(prefix.len() + 1 + child.len());
        path.push_str(prefix);
        path.push('/');
        path.push_str(child);
        let idx = NodeIndex::new(self.inner.graph.len());
        let ty = Type {
            declaration_end: 0, path: path.clone(), path_last_slash: self.inner[parent].path.len(), location,
            location_specificity: specificity, vars: OrderedMap::new(), procs: OrderedMap::new(),
            parent_path: parent, parent_type: NodeIndex::end(), docs: DocCollection::default(),
            id: self.symbols.allocate(), children: Vec::new(),
        };
        self.inner.graph.push(ty);
        self.inner[parent].children.insert(insert_at, idx);
        self.inner.types.insert(path.into_boxed_str(), idx);
        idx
    }

    fn insert_var(&mut self, ty: NodeIndex, name: &str, mut value: VarValue, declaration: Option<VarDeclaration>) -> &mut TypeVar {
        let declaration = declaration.map(Box::new);
        value.declaration_order = self.declaration_node;
        value.source_order = self.next_var_order;
        self.next_var_order = self.next_var_order.checked_add(1).expect("variable source order exhausted");
        let vars = &mut self.inner[ty].vars;
        if let Some(index) = vars.position(name) {
            let var = &mut vars.entries[index].1;
            var.value = value;
            if declaration.is_some() { var.declaration = declaration; }
            return var;
        }
        vars.entries.append(name.into(), TypeVar { value, declaration });
        &mut vars.entries.last_mut().unwrap().1
    }

    pub fn declare_var(&mut self, ty: NodeIndex, name: &str, location: Location, docs: DocCollection, var_type: VarType, expression: Option<Expression>) -> &mut TypeVar {
        let declaration = VarDeclaration { var_type, location, id: self.symbols.allocate() };
        self.insert_var(ty, name, VarValue {
            location, declaration_order: 0, source_order: 0, expression, constant: None, being_evaluated: false, docs,
        }, Some(declaration))
    }
    pub fn override_var(&mut self, ty: NodeIndex, name: &str, location: Location, docs: DocCollection, expression: Expression) -> &mut TypeVar {
        self.insert_var(ty, name, VarValue {
            location, declaration_order: 0, source_order: 0, expression: Some(expression), constant: None, being_evaluated: false, docs,
        }, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_proc(&mut self, context: &Context, location: Location, parent: NodeIndex, name: &str,
        declaration: Option<ProcDeclBuilder>, parameters: Vec<Parameter>, return_type: ProcReturnType,
        code: Option<Block>, body_range: Option<Range<Location>>) -> Result<(usize, &mut ProcValue), DMError> {
        let declaration_order = if !location.is_builtins() && declaration.is_none() {
            // Give each override its own child under the owner's lexical node
            // so repeated overrides (or same-named vars/subtypes) keep their
            // true declaration-tree position relative to `/proc` and `/verb`.
            self.declaration_node_of_type(parent)
                .map(|owner_node| self.add_unnamed_declaration_child(owner_node))
                .unwrap_or(self.declaration_node)
        } else {
            self.declaration_node
        };
        let owner = &mut self.inner[parent];
        let proc = owner.procs.get_or_insert_with(name.to_owned(), || TypeProc {
            value: Vec::with_capacity(1), declaration: None,
        });
        let is_declaration = declaration.is_some() && proc.declaration.is_none();
        if let Some(builder) = declaration {
            if let Some(previous) = &proc.declaration {
                DMError::new(location, format!("duplicate definition of {}", name))
                    .with_note(previous.location, "previous definition").register(context);
            } else if !location.is_builtins() && proc.value.iter().any(|v| v.location.is_builtins()) {
                let prev_loc = proc.value.iter().find(|v| v.location.is_builtins()).unwrap().location;
                DMError::new(location, format!("duplicate definition of {}", name))
                    .with_note(prev_loc, "previous definition").register(context);
            } else {
                proc.declaration = Some(Box::new(ProcDeclaration {
                    location, kind: builder.kind, return_type, flags: builder.flags, id: self.symbols.allocate(),
                }));
            }
        }
        let value = ProcValue {
            declaration_order,
            location,
            is_declaration,
            parameters: parameters.into_boxed_slice(),
            docs: DocCollection::default(),
            code,
            body_range: body_range.map(Box::new),
        };
        proc.value.push(value);
        let slot = proc.value.len() - 1;
        Ok((slot, &mut proc.value[slot]))
    }

    pub fn add_builtin_type(&mut self, elems: &[&str]) -> &mut Type {
        let path = format!("/{}", elems.join("/"));
        let idx = self.require_type(Location::builtins(), &path);
        &mut self.inner[idx]
    }

    pub fn add_builtin_var(&mut self, elems: &[&str], value: Option<Constant>) -> &mut VarValue {
        assert!(elems.len() >= 2, "builtin var must have a type and name");
        let location = Location::builtins();
        let name = elems.last().copied().expect("var name");
        let Some(type_end) = elems.iter().position(|part| *part == "var") else {
            let ty = self.require_type(location, &format!("/{}", elems[..elems.len() - 1].join("/")));
            return &mut self.insert_var(ty, name, VarValue {
                location, declaration_order: 0, source_order: 0, expression: None, constant: value,
                being_evaluated: false, docs: DocCollection::default(),
            }, None).value;
        };
        let ty = self.require_type(location, &format!("/{}", elems[..type_end].join("/")));
        let mut flags = VarTypeFlags::empty();
        let mut type_path = Vec::new();
        for part in &elems[type_end + 1..elems.len() - 1] {
            match *part {
                "const" => flags |= VarTypeFlags::CONST,
                "static" | "global" => flags |= VarTypeFlags::STATIC,
                "tmp" => flags |= VarTypeFlags::TMP,
                "final" => flags |= VarTypeFlags::FINAL,
                other => type_path.push(other.to_owned()),
            }
        }
        let var = self.declare_var(ty, name, location, DocCollection::default(), VarType {
            flags, type_path: type_path.into(), input_type: InputType::empty(),
        }, None);
        var.value.constant = value;
        &mut var.value
    }

    pub fn add_builtin_proc(&mut self, elems: &[&str], params: &[&str]) -> &mut ProcValue {
        let location = Location::builtins();
        let kind_pos = elems.iter().position(|part| matches!(*part, "proc" | "verb"));
        let (owner_end, declaration) = match kind_pos {
            Some(pos) => (pos, Some(ProcDeclBuilder::new(proc_kind(elems[pos]).expect("proc kind"), None))),
            None => (elems.len() - 1, None),
        };
        let owner = if owner_end == 0 { self.root_index() } else {
            self.require_type(location, &format!("/{}", elems[..owner_end].join("/")))
        };
        let name = elems.last().expect("builtin proc name");
        let parameters = params.iter().map(|name| Parameter {
            var_type: VarType::default(), name: (*name).to_owned(), default: None,
            input_type: None, in_list: None, location,
        }).collect();
        self.register_proc(&Context::default(), location, owner, name,
            declaration, parameters, ProcReturnType::default(), None, None)
            .expect("valid builtin proc").1
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize)]
pub struct NodeIndex(u32);
impl NodeIndex {
    pub fn new(index: usize) -> Self {
        assert!(index < u32::MAX as usize, "object tree exceeds NodeIndex capacity");
        Self(index as u32)
    }
    pub fn index(self) -> usize { self.0 as usize }
    pub fn end() -> Self { Self(u32::MAX) }
}

fn proc_kind(name: &str) -> Option<ProcDeclKind> {
    match name { "proc" => Some(ProcDeclKind::Proc), "verb" => Some(ProcDeclKind::Verb), _ => None }
}
fn proc_kind_name(kind: ProcDeclKind) -> &'static str {
    match kind { ProcDeclKind::Proc => "proc", ProcDeclKind::Verb => "verb" }
}

pub fn parent_constant(constant: Option<&Constant>, expression: Option<&Expression>) -> Option<String> {
    fn prefab_path(pop: &Pop) -> Option<String> {
        if !pop.vars.is_empty() { return None; }
        Some(format!("/{}", pop.path.join("/")))
    }
    if let Some(constant) = constant {
        return match constant {
            Constant::String(path) => Some(path.as_str().to_owned()),
            Constant::Prefab(pop) => prefab_path(pop),
            Constant::Null(_) => Some(String::new()),
            _ => None,
        };
    }
    let term = expression?.as_term()?;
    match term {
        Term::String(path) => Some(path.as_str().to_owned()),
        Term::Null => Some(String::new()),
        Term::Prefab(prefab) if prefab.vars.is_empty() => {
            let mut path = String::new();
            for (op, part) in &prefab.path {
                path.push(match op { PathOp::Slash => '/', PathOp::Dot | PathOp::Colon => '.' });
                path.push_str(part);
            }
            Some(path)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Constant folding

#[derive(Debug)]
enum FoldFailure { Dynamic, Recursive(Location, String) }
type FoldResult = Result<Constant, FoldFailure>;

fn parse_icon_size_constant(c: &Constant) -> Option<(f32, f32)> {
    match c {
        Constant::Float(n) if n.is_finite() && *n > 0.0 => Some((*n, *n)),
        Constant::String(s) => {
            let (w, h) = s.split_once(['x', 'X'])?;
            let w: f32 = w.trim().parse().ok()?;
            let h: f32 = h.trim().parse().ok()?;
            (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some((w, h))
        }
        _ => None,
    }
}

fn apply_world_icon_size(tree: &mut ObjectTree) {
    let Some(&world_ty) = tree.types.get("/world") else { return };
    let Ok(val) = fold_identifier(tree, world_ty, "icon_size", false) else { return };
    let Some((w, h)) = parse_icon_size_constant(&val) else { return };
    if w == 32.0 && h == 32.0 { return; }
    for (path, vars) in [
        ("/atom", &[("maptext_width", w), ("maptext_height", h)][..]),
        ("/atom/movable", &[("bound_width", w), ("bound_height", h), ("step_size", w)][..]),
        ("/image", &[("maptext_width", w), ("maptext_height", h)][..]),
    ] {
        let Some(&ty) = tree.types.get(path) else { continue };
        for &(name, value) in vars {
            if let Some(tv) = tree[ty].vars.get_mut(name) {
                if tv.value.location.is_builtins() {
                    tv.value.constant = Some(Constant::Float(value));
                }
            }
        }
    }
}

fn evaluate_all(context: &Context, tree: &mut ObjectTree) {
    let root = tree.root().index();
    for ty in tree.node_indices() {
        for slot in 0..tree[ty].vars.len() {
            if tree[ty].vars.entries[slot].1.value.constant.is_some() {
                continue;
            }
            let name = tree[ty].vars.entries[slot].0.clone();
            let evaluable = tree[ty].get_var_declaration(&name, tree).is_none_or(|declaration| {
                let flags = declaration.var_type.flags;
                let const_evaluable = flags.is_const() || flags.bits() & (VarTypeFlags::STATIC | VarTypeFlags::PROTECTED).bits() == 0;
                const_evaluable && (flags.is_const() || ty != root)
            });
            if !evaluable { continue; }
            match fold_identifier_found(tree, ty, &name, false) {
                Ok(_) | Err(FoldFailure::Dynamic) => {}
                Err(FoldFailure::Recursive(location, name)) => {
                    tree[ty].vars.get_mut(&name).map(|var| var.value.being_evaluated = false);
                    context.register_error(DMError::new(location, format!("recursive constant reference: {name}")));
                }
            }
        }
    }
}

fn fold_identifier(tree: &mut ObjectTree, ty: NodeIndex, name: &str, require_const: bool) -> FoldResult {
    let mut owner = Some(ty);
    let mut found = None;
    while let Some(idx) = owner {
        if tree[idx].vars.contains_key(name) {
            found = Some(idx);
            break;
        }
        owner = tree[idx].parent_type_index();
    }
    if found.is_none() && ty != tree.root().index() && tree.root().vars.contains_key(name) {
        found = Some(tree.root().index());
    }
    let Some(idx) = found else { return Err(FoldFailure::Dynamic); };
    fold_identifier_found(tree, idx, name, require_const)
}

fn fold_identifier_found(tree: &mut ObjectTree, idx: NodeIndex, name: &str, require_const: bool) -> FoldResult {
    let has_type_path = {
        let Some(declaration) = tree[idx].get_var_declaration(name, tree) else {
            return Err(FoldFailure::Dynamic);
        };
        let flags = declaration.var_type.flags;
        if require_const && !flags.is_const() { return Err(FoldFailure::Dynamic); }
        if !flags.is_const() && flags.bits() & (VarTypeFlags::STATIC | VarTypeFlags::PROTECTED).bits() != 0 {
            return Err(FoldFailure::Dynamic);
        }
        !declaration.var_type.type_path.is_empty()
    };
    if let Some(value) = tree[idx].vars.get(name).and_then(|var| var.value.constant.as_ref()) {
        return Ok(value.clone());
    }
    let type_hint = if has_type_path {
        tree[idx].get_var_declaration(name, tree).unwrap().var_type.type_path.clone()
    } else {
        std::sync::Arc::default()
    };
    let expression = {
        let var = &mut tree[idx].vars.get_mut(name).expect("looked up variable").value;
        if var.being_evaluated { return Err(FoldFailure::Recursive(var.location, name.to_owned())); }
        let Some(expression) = var.expression.take() else {
            let value = Constant::Null((!type_hint.is_empty()).then(|| type_hint.to_vec().into_boxed_slice()));
            var.constant = Some(value.clone());
            return Ok(value);
        };
        var.being_evaluated = true;
        expression
    };
    let result = Folder { tree, ty: idx, type_hint: &type_hint }.expression(&expression);
    let var = &mut tree[idx].vars.get_mut(name).expect("folded variable").value;
    var.expression = Some(expression);
    var.being_evaluated = false;
    if let Ok(value) = &result { var.constant = Some(value.clone()); }
    result
}

struct Folder<'a> {
    tree: &'a mut ObjectTree,
    ty: NodeIndex,
    type_hint: &'a [Ident],
}
impl Folder<'_> {
    fn declared_type_for_var(&self, name: &str, global_only: bool) -> Option<NodeIndex> {
        let decl = if global_only {
            self.tree.root().get_var_declaration(name)?
        } else {
            TypeRef::new(self.tree, self.ty)
                .get_var_declaration(name)
                .or_else(|| self.tree.root().get_var_declaration(name))?
        };
        if decl.var_type.type_path.is_empty() {
            return None;
        }
        self.tree.type_by_path(decl.var_type.type_path.iter()).map(|t| t.index())
    }

    fn expression(&mut self, expression: &Expression) -> FoldResult {
        match expression {
            Expression::Base { term, follow } => {
                let (mut value, start) = match follow.first().map(|f| &f.elem) {
                    Some(Follow::StaticField(field)) => {
                        match &term.elem {
                            Term::Ident(var_name) => {
                                match self.term(&term.elem) {
                                    Ok(v) => (v, 0),
                                    Err(FoldFailure::Dynamic) => {
                                        let decl_ty = self.declared_type_for_var(var_name, false).ok_or(FoldFailure::Dynamic)?;
                                        (fold_identifier(self.tree, decl_ty, field, true)?, 1)
                                    }
                                    Err(e) => return Err(e),
                                }
                            }
                            Term::GlobalIdent(var_name) => {
                                match self.term(&term.elem) {
                                    Ok(v) => (v, 0),
                                    Err(FoldFailure::Dynamic) => {
                                        let decl_ty = self.declared_type_for_var(var_name, true).ok_or(FoldFailure::Dynamic)?;
                                        (fold_identifier(self.tree, decl_ty, field, true)?, 1)
                                    }
                                    Err(e) => return Err(e),
                                }
                            }
                            _ => (self.term(&term.elem)?, 0),
                        }
                    }
                    _ => (self.term(&term.elem)?, 0),
                };
                for part in follow.iter().skip(start) {
                    value = match &part.elem {
                        Follow::Unary(op) => unary(*op, value)?,
                        Follow::StaticField(name) => self.static_field(&value, name)?,
                        Follow::Field(_, _) | Follow::Call(_, _, _) | Follow::Index(_, _) | Follow::ProcReference(_) => return Err(FoldFailure::Dynamic),
                    };
                }
                Ok(value)
            }
            Expression::BinaryOp { op, lhs, rhs } => {
                let left = self.expression(lhs)?;
                let right = self.expression(rhs)?;
                binary(*op, left, right)
            }
            Expression::TernaryOp { cond, if_, else_ } => {
                if truthy(&self.expression(cond)?) { self.expression(if_) } else { self.expression(else_) }
            }
            Expression::AssignOp { .. } => Err(FoldFailure::Dynamic),
        }
    }

    fn term(&mut self, term: &Term) -> FoldResult {
        match term {
            Term::Null => Ok(Constant::Null((!self.type_hint.is_empty()).then(|| self.type_hint.to_vec().into_boxed_slice()))),
            Term::Int(value) => Ok(Constant::Float(*value as f32)),
            Term::Float(value) => Ok(Constant::Float(*value)),
            Term::String(value) => Ok(Constant::String(value.as_str().into())),
            Term::Resource(value) => Ok(Constant::Resource(value.as_str().into())),
            Term::As(input) => Ok(Constant::Float(input.bits() as f32)),
            Term::Ident(name) if name == "type" => Ok(type_constant(&self.tree[self.ty].path)),
            Term::Ident(name) if name == "parent_type" => Ok(match self.tree[self.ty].parent_type_index() {
                Some(parent) => type_constant(&self.tree[parent].path), None => Constant::Null(None),
            }),
            Term::Ident(name) => fold_identifier(self.tree, self.ty, name, false),
            Term::GlobalIdent(name) => {
                let root = self.tree.root().index();
                fold_identifier(self.tree, root, name, true)
            },
            Term::Expr(inner) => self.expression(inner),
            Term::Prefab(prefab) => Ok(Constant::Prefab(Box::new(self.pop(prefab)?))),
            Term::InterpString(lead, pieces) => {
                let mut text = lead.as_str().to_owned();
                for (expression, suffix) in pieces.iter() {
                    if let Some(expression) = expression { text.push_str(&constant_text(&self.expression(expression)?)); }
                    text.push_str(suffix);
                }
                Ok(Constant::String(text.into()))
            }
            Term::Call(name, args) | Term::GlobalCall(name, args) => self.call(name, args),
            Term::NewImplicit { args } => Ok(Constant::New {
                type_: (!self.type_hint.is_empty()).then(|| Box::new(Pop {
                    path: self.type_hint.to_vec().into_boxed_slice(), vars: Box::new([]),
                })),
                args: args.as_ref().map(|args| self.arguments(args)).transpose()?,
            }),
            Term::NewPrefab { prefab, args } => Ok(Constant::New {
                type_: Some(Box::new(self.pop(prefab)?)),
                args: args.as_ref().map(|args| self.arguments(args)).transpose()?,
            }),
            Term::NewMiniExpr { .. } => Err(FoldFailure::Dynamic),
            Term::List(expressions) => Ok(Constant::List(self.arguments(expressions)?)),
            Term::__TYPE__ => Ok(type_constant(&self.tree[self.ty].path)),
            Term::__IMPLIED_TYPE__ if !self.type_hint.is_empty() => Ok(Constant::Prefab(Box::new(Pop {
                path: self.type_hint.to_vec().into_boxed_slice(), vars: Box::new([]),
            }))),
            _ => Err(FoldFailure::Dynamic),
        }
    }

    fn pop(&mut self, prefab: &crate::ast::Prefab) -> Result<Pop, FoldFailure> {
        if prefab.path.iter().any(|(op, _)| !matches!(op, PathOp::Slash)) {
            return Err(FoldFailure::Dynamic);
        }
        let mut path = Vec::with_capacity(prefab.path.len());
        for (_, part) in &prefab.path { path.push(part.clone()); }
        let mut vars = Vec::with_capacity(prefab.vars.len());
        for (name, expression) in &prefab.vars { vars.push((name.as_str().to_owned(), self.expression(expression)?)); }
        Ok(Pop { path: path.into_boxed_slice(), vars: vars.into_boxed_slice() })
    }

    fn arguments(&mut self, expressions: &[Expression]) -> Result<Box<Arguments>, FoldFailure> {
        let mut result = Vec::with_capacity(expressions.len());
        for expression in expressions {
            if let Expression::AssignOp { op: AssignOp::Assign, lhs, rhs } = expression {
                let key = match lhs.as_term() {
                    Some(Term::Ident(name)) => Constant::String(name.as_str().into()),
                    _ => self.expression(lhs)?,
                };
                result.push((key, Some(self.expression(rhs)?)));
            } else {
                result.push((self.expression(expression)?, None));
            }
        }
        Ok(result.into_boxed_slice())
    }

    fn call(&mut self, name: &str, args: &[Expression]) -> FoldResult {
        use crate::constants::ConstFn;
        if name == "nameof" && args.len() == 1 {
            let mut arg = &args[0];
            while let Some(Term::Expr(inner)) = arg.as_term() {
                arg = inner;
            }
            match arg.as_term() {
                Some(Term::__TYPE__) if !self.tree[self.ty].is_root() => {
                    return Ok(Constant::String(self.tree[self.ty].name().into()));
                }
                Some(Term::Prefab(prefab)) if prefab.vars.is_empty() => {
                    if let Some((_, leaf)) = prefab.path.last() {
                        return Ok(Constant::String(leaf.as_str().into()));
                    }
                }
                _ => {}
            }
        }
        if name == "rgb" {
            let args = self.arguments(args)?;
            if !(3..=5).contains(&args.len()) {
                return Err(FoldFailure::Dynamic);
            }
            let mut comp: [Option<f32>; 3] = [None; 3];
            let (mut alpha, mut space, mut named_space) = (None, None, None);
            let mut pos = 0usize;
            for (first, second) in args.iter() {
                match second {
                    None => {
                        let n = match first {
                            Constant::Null(_) => None,
                            other => Some(number(other)?),
                        };
                        match pos {
                            0..=2 => comp[pos] = n,
                            3 => alpha = n,
                            4 => space = n,
                            _ => {}
                        }
                    }
                    Some(val) => {
                        let Constant::String(key) = first else {
                            return Err(FoldFailure::Dynamic);
                        };
                        let n = match val {
                            Constant::Null(_) => None,
                            other => Some(number(other)?),
                        };
                        let k = key.as_str();
                        if k.eq_ignore_ascii_case("space") {
                            space = n;
                        } else if let Some(b) = k.bytes().next().map(|b| b.to_ascii_lowercase()) {
                            match b {
                                b'r' | b'h' => comp[0] = n,
                                b'g' | b's' => comp[1] = n,
                                b'c' => {
                                    named_space = Some(3.0);
                                    comp[1] = n;
                                }
                                b'b' => comp[2] = n,
                                b'v' => {
                                    named_space = named_space.or(Some(1.0));
                                    comp[2] = n;
                                }
                                b'l' => {
                                    named_space = named_space.or(Some(2.0));
                                    comp[2] = n;
                                }
                                b'y' => {
                                    named_space = named_space.or(Some(3.0));
                                    comp[2] = n;
                                }
                                b'a' => alpha = n,
                                _ => {}
                            }
                        }
                    }
                }
                pos += 1;
            }
            let space = space.or(named_space).unwrap_or(0.0) as i32;
            let [x, y, z] = comp.map(|c| c.unwrap_or(0.0));
            let [r, g, b] = const_space_to_rgb_bytes(space, x, y, z);
            let text = match alpha {
                Some(a) => format!("#{r:02x}{g:02x}{b:02x}{:02x}", a as u8),
                None => format!("#{r:02x}{g:02x}{b:02x}"),
            };
            return Ok(Constant::String(text.into()));
        }
        let function = match name {
            "icon" => ConstFn::Icon, "matrix" => ConstFn::Matrix, "newlist" => ConstFn::Newlist,
            "sound" => ConstFn::Sound, "filter" => ConstFn::Filter, "file" => ConstFn::File,
            "generator" => ConstFn::Generator, _ => return Err(FoldFailure::Dynamic),
        };
        Ok(Constant::Call(function, self.arguments(args)?))
    }

    fn static_field(&mut self, value: &Constant, name: &str) -> FoldResult {
        match value {
            Constant::Prefab(pop) | Constant::New { type_: Some(pop), .. } => {
                let path = format!("/{}", pop.path.join("/"));
                let ty = self.tree.find(&path).ok_or(FoldFailure::Dynamic)?.index();
                fold_identifier(self.tree, ty, name, true)
            }
            Constant::Null(Some(type_path)) => {
                let path = format!("/{}", type_path.join("/"));
                let ty = self.tree.find(&path).ok_or(FoldFailure::Dynamic)?.index();
                fold_identifier(self.tree, ty, name, true)
            }
            _ => Err(FoldFailure::Dynamic),
        }
    }
}

fn const_space_to_rgb_bytes(space: i32, x: f32, y: f32, z: f32) -> [u8; 3] {
    if !matches!(space, 1..=3) {
        return [x as u8, y as u8, z as u8];
    }
    let h6 = x.rem_euclid(360.0) / 60.0;
    let hue = [
        ((h6 - 3.0).abs() - 1.0).clamp(0.0, 1.0),
        (2.0 - (h6 - 2.0).abs()).clamp(0.0, 1.0),
        (2.0 - (h6 - 4.0).abs()).clamp(0.0, 1.0),
    ];
    let byte = |v: f32| (v * 255.0).clamp(0.0, 255.0).round() as u8;
    match space {
        1 => {
            let (s, v) = ((y / 100.0).clamp(0.0, 1.0), (z / 100.0).clamp(0.0, 1.0));
            hue.map(|h| byte(((h - 1.0) * s + 1.0) * v))
        }
        2 => {
            let (s, v) = ((y / 100.0).clamp(0.0, 1.0), (z / 100.0).clamp(0.0, 1.0));
            let c = (1.0 - (2.0 * v - 1.0).abs()) * s;
            hue.map(|h| byte((h - 0.5) * c + v))
        }
        3 => {
            let chroma = y / 100.0;
            let luma = (z / 100.0).clamp(0.0, 1.0);
            let hue_luma = hue[0] * 0.299 + hue[1] * 0.557 + hue[2] * 0.114;
            let scale = if luma < hue_luma { luma / hue_luma } else { (1.0 - luma) / (1.0 - hue_luma) };
            hue.map(|h| byte((h - hue_luma) * (chroma * scale) + luma))
        }
        _ => unreachable!(),
    }
}

fn type_constant(path: &str) -> Constant {
    if path.is_empty() { return Constant::Null(None); }
    Constant::Prefab(Box::new(Pop {
        path: path.trim_start_matches('/').split('/').map(str::to_owned).collect::<Vec<_>>().into_boxed_slice(),
        vars: Box::new([]),
    }))
}
fn truthy(value: &Constant) -> bool {
    match value {
        Constant::Null(_) => false,
        Constant::Float(number) => *number != 0.0,
        Constant::String(text) => !text.is_empty(),
        _ => true,
    }
}
fn constant_text(value: &Constant) -> String {
    match value {
        Constant::Null(_) => String::new(), Constant::Float(value) => value.to_string(),
        Constant::String(value) => value.as_str().to_owned(),
        Constant::Resource(value) => value.as_str().to_owned(),
        Constant::Prefab(pop) => format!("/{}", pop.path.join("/")), _ => String::new(),
    }
}
fn number(value: &Constant) -> Result<f32, FoldFailure> {
    match value { Constant::Float(value) => Ok(*value), _ => Err(FoldFailure::Dynamic) }
}
fn unary(op: UnaryOp, value: Constant) -> FoldResult {
    match op {
        UnaryOp::Neg => Ok(Constant::Float(-number(&value)?)),
        UnaryOp::Not => Ok(Constant::Float((!truthy(&value)) as i32 as f32)),
        UnaryOp::BitNot => Ok(Constant::Float(bits::fold_not(number(&value)?))),
        _ => Err(FoldFailure::Dynamic),
    }
}
fn binary(op: BinaryOp, left: Constant, right: Constant) -> FoldResult {
    use BinaryOp::*;
    if matches!(op, And | Or) {
        return Ok(match op {
            And if truthy(&left) => right,
            And => left,
            Or if truthy(&left) => left,
            Or => right,
            _ => unreachable!(),
        });
    }
    if matches!(op, Eq | NotEq | Equiv | NotEquiv | Less | Greater | LessEq | GreaterEq | LessOrGreater) {
        let ordering = match (&left, &right) {
            (Constant::Float(a), Constant::Float(b)) => a.partial_cmp(b),
            (Constant::String(a), Constant::String(b)) => {
                if matches!(op, Equiv | NotEquiv) { Some(a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())) } else { Some(a.as_str().cmp(b.as_str())) }
            }
            (Constant::Null(_), Constant::Null(_)) => Some(std::cmp::Ordering::Equal),
            _ => None,
        };
        let result = match op {
            Eq | Equiv => ordering == Some(std::cmp::Ordering::Equal),
            NotEq | NotEquiv => ordering != Some(std::cmp::Ordering::Equal),
            Less => ordering == Some(std::cmp::Ordering::Less),
            Greater => ordering == Some(std::cmp::Ordering::Greater),
            LessEq => matches!(ordering, Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)),
            GreaterEq => matches!(ordering, Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)),
            LessOrGreater => return ordering.map(|order| Constant::Float(match order {
                std::cmp::Ordering::Less => -1.0, std::cmp::Ordering::Equal => 0.0, std::cmp::Ordering::Greater => 1.0,
            })).ok_or(FoldFailure::Dynamic),
            _ => unreachable!(),
        };
        return Ok(Constant::Float(result as i32 as f32));
    }
    if op == Add {
        if let (Constant::String(a), Constant::String(b)) = (&left, &right) {
            return Ok(Constant::String(format!("{}{}", a.as_str(), b.as_str()).into()));
        }
    }
    if op == In {
        if let Constant::List(items) = right {
            let found = items.iter().any(|(item, _)| constants_equal(item, &left));
            return Ok(Constant::Float(found as i32 as f32));
        }
        return Err(FoldFailure::Dynamic);
    }
    let a = number(&left)?;
    let b = number(&right)?;
    if b == 0.0 && matches!(op, Div | Mod | FloatMod) { return Err(FoldFailure::Dynamic); }
    let value = match op {
        Add => a + b, Sub => a - b, Mul => a * b, Div => a / b, Pow => a.powf(b),
        Mod => ((a as i64) % (b as i64)) as f32, FloatMod => a % b,
        BitAnd => bits::and(a, b),
        BitXor => bits::xor(a, b),
        BitOr => bits::or(a, b),
        LShift => bits::fold_shl(a, b),
        RShift => bits::fold_shr(a, b),
        _ => return Err(FoldFailure::Dynamic),
    };
    Ok(Constant::Float(value))
}
fn constants_equal(left: &Constant, right: &Constant) -> bool {
    match (left, right) {
        (Constant::Null(_), Constant::Null(_)) => true,
        (Constant::Float(a), Constant::Float(b)) => a == b,
        (Constant::String(a), Constant::String(b)) => a == b,
        (Constant::Resource(a), Constant::Resource(b)) => a == b,
        (Constant::Prefab(a), Constant::Prefab(b)) => a == b,
        _ => false,
    }
}

impl ObjectTree {
    /// Save declaration order, folded initializers and the still-packed procedure arenas.
    pub fn compiled_image(&self) -> anyhow::Result<Vec<u8>> {
        crate::body_store::image::encode(&self.graph, &self.pragmas)
    }

    /// Encode into separate header and chunk buffers to stream directly to disk
    /// without allocating a second contiguous multi-megabyte copy.
    pub fn compiled_image_parts(&self) -> anyhow::Result<crate::body_store::CompiledImageParts> {
        crate::body_store::image::encode_parts(&self.graph, &self.pragmas)
    }

    pub fn from_compiled_image(bytes: &[u8]) -> anyhow::Result<Self> {
        let (graph, pragmas) = crate::body_store::image::decode(bytes)?;
        anyhow::ensure!(graph.first().is_some_and(Type::is_root), "missing global type");
        let mut types = FastMap::with_capacity_and_hasher(graph.len(), Default::default());
        for (index, ty) in graph.iter().enumerate().skip(1) {
            types.insert(Box::from(ty.path.as_str()), NodeIndex::new(index));
        }
        Ok(Self { graph, types, pragmas })
    }
}

/// The enclosing lexical node kind for relative `.` lookups.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ScopeKind {
    Type,
    Proc,
    Verb,
}

struct DeclOrder {
    types: Vec<u32>,
    proc_groups: Vec<u32>,
    verb_groups: Vec<u32>,
}

/// The type and lexical node whose code is being resolved.
#[derive(Copy, Clone)]
struct PathScope<'a> {
    context: &'a Context,
    tree: &'a ObjectTree,
    owner: NodeIndex,
    scope_kind: ScopeKind,
    /// Moved-out proc slot `(owner, slot, has_override)` while resolving its own bodies.
    active_proc: Option<(NodeIndex, usize, bool)>,
    /// Source declaration order for `:` descendant traversal (`None` during fragment resolution).
    decl_order: Option<&'a DeclOrder>,
}

/// Local/parameter declared types within one procedure, used for safe static
/// disambiguation of `global_var::const` and `L[new()] = new()`.
#[derive(Default)]
struct LocalTypeEnv {
    /// `Some(Some(path))` = unambiguous declared type path; `Some(None)` = untyped or shadowed/ambiguous.
    vars: FastMap<String, Option<Arc<[Ident]>>>,
}

impl LocalTypeEnv {
    fn from_params(params: &[Parameter]) -> Self {
        let mut env = Self::default();
        for p in params {
            if p.name != "..." {
                env.record(&p.name, &p.var_type.type_path);
            }
        }
        env
    }

    fn record(&mut self, name: &str, path: &Arc<[Ident]>) {
        let val = (!path.is_empty()).then(|| path.clone());
        match self.vars.get_mut(name) {
            None => { self.vars.insert(name.to_owned(), val); }
            Some(existing) if *existing != val => { *existing = None; }
            Some(_) => {}
        }
    }

    fn collect_block(&mut self, block: &[crate::ast::Spanned<crate::ast::Statement>]) {
        for sp in block {
            self.collect_stmt(&sp.elem);
        }
    }

    fn collect_stmt(&mut self, stmt: &crate::ast::Statement) {
        use crate::ast::Statement;
        match stmt {
            Statement::Var(v) => self.record(v.name.as_str(), &v.var_type.type_path),
            Statement::Vars(vs) => {
                for v in vs { self.record(v.name.as_str(), &v.var_type.type_path); }
            }
            Statement::While { block, .. }
            | Statement::DoWhile { block, .. }
            | Statement::ForInfinite { block }
            | Statement::Spawn { block, .. }
            | Statement::Label { block, .. }
            | Statement::Block(block) => self.collect_block(block),
            Statement::If { arms, else_arm } => {
                for (_, b) in arms { self.collect_block(b); }
                if let Some(b) = else_arm { self.collect_block(b); }
            }
            Statement::ForLoop { init, inc, block, .. } => {
                if let Some(s) = init { self.collect_stmt(s); }
                if let Some(s) = inc { self.collect_stmt(s); }
                self.collect_block(block);
            }
            Statement::ForList(fl) => {
                if let Some(vt) = &fl.var_type { self.record(fl.name.as_str(), &vt.type_path); }
                self.collect_block(&fl.block);
            }
            Statement::ForKeyValue(fkv) => {
                if let Some(vt) = &fkv.var_type { self.record(fkv.key.as_str(), &vt.type_path); }
                self.collect_block(&fkv.block);
            }
            Statement::ForRange(fr) => {
                if let Some(vt) = &fr.var_type { self.record(fr.name.as_str(), &vt.type_path); }
                self.collect_block(&fr.block);
            }
            Statement::Switch { cases, default, .. } => {
                for (_, b) in cases { self.collect_block(b); }
                if let Some(b) = default { self.collect_block(b); }
            }
            Statement::TryCatch { try_block, catch_params, catch_block } => {
                self.collect_block(try_block);
                for p in catch_params {
                    if let Some(last) = p.last() {
                        let empty = Arc::<[Ident]>::from([]);
                        self.record(last, &empty);
                    }
                }
                self.collect_block(catch_block);
            }
            _ => {}
        }
    }

    fn contains(&self, name: &str) -> bool {
        self.vars.contains_key(name)
    }

    fn list_kind(&self, scope: PathScope<'_>, term: &Term) -> Option<&'static str> {
        let path: &[Ident] = match term {
            Term::Ident(name) => {
                if let Some(local) = self.vars.get(name.as_str()) {
                    local.as_deref()?
                } else if let Some(decl) = TypeRef::new(scope.tree, scope.owner).get_var_declaration(name) {
                    &decl.var_type.type_path
                } else {
                    &scope.tree.root().get_var_declaration(name)?.var_type.type_path
                }
            }
            Term::GlobalIdent(name) => &scope.tree.root().get_var_declaration(name)?.var_type.type_path,
            _ => return None,
        };
        match path.first().map(String::as_str) {
            Some("list") => Some("list"),
            Some("alist") => Some("alist"),
            _ => None,
        }
    }
}

fn rewrite_top_new_implicit(expr: &mut Expression, list_kind: &str) {
    let Expression::Base { term, follow } = expr else { return };
    if !follow.is_empty() {
        return;
    }
    match &mut term.elem {
        Term::Expr(inner) => rewrite_top_new_implicit(inner, list_kind),
        Term::NewImplicit { args } => {
            let args = args.take();
            term.elem = Term::NewPrefab {
                prefab: Box::new(crate::ast::Prefab {
                    path: Box::new([(PathOp::Slash, list_kind.to_owned())]),
                    vars: Box::new([]),
                }),
                args,
            };
        }
        _ => {}
    }
}

fn resolve_prefab_path(scope: PathScope<'_>, locals: &LocalTypeEnv, prefab: &mut crate::ast::Prefab, location: Location) {
    if prefab.path.iter().any(|(op, _)| *op != PathOp::Slash) {
        match absolute_path(scope, &prefab.path) {
            Some(path) => prefab.path = path,
            None => {
                let raw: String = prefab
                    .path
                    .iter()
                    .map(|(op, seg)| {
                        let sep = match op {
                            PathOp::Slash => "/",
                            PathOp::Dot => ".",
                            PathOp::Colon => ":",
                        };
                        format!("{sep}{seg}")
                    })
                    .collect();
                let is_proc = prefab
                    .path
                    .iter()
                    .any(|(_, seg)| seg == "proc" || seg == "verb");
                let msg = if is_proc {
                    format!("undefined proc path '{raw}'")
                } else {
                    format!("undefined type path '{raw}'")
                };
                DMError::new(location, msg).register(scope.context);
            }
        }
    }
    for (_, val) in prefab.vars.iter_mut() {
        resolve_prefabs_in_expr(scope, locals, val);
    }
}

fn absolute_path(scope: PathScope<'_>, path: &[(PathOp, Ident)]) -> Option<Box<[(PathOp, Ident)]>> {
    let first = path.first()?;
    let (start, in_initial_scope) = if first.0 == PathOp::Slash {
        (scope.tree.root(), false)
    } else {
        (TypeRef::new(scope.tree, scope.owner), true)
    };
    let resolved = resolve_from(scope, start, path, in_initial_scope)?;
    if first.0 == PathOp::Colon
        && scope.tree.type_by_path(resolved.iter().map(|(_, s)| s.as_str())).is_none()
    {
        return None;
    }
    Some(resolved)
}

fn resolve_from(
    scope: PathScope<'_>,
    ty: TypeRef<'_>,
    path: &[(PathOp, Ident)],
    in_initial_scope: bool,
) -> Option<Box<[(PathOp, Ident)]>> {
    let ((op, name), rest) = path.split_first()?;
    if let Some(kind) = proc_kind(name) {
        return match rest {
            [] => Some(slash_path(ty, &[name])),
            [(_, proc_name)] => match op {
                PathOp::Slash => {
                    (declared_kind(ty, proc_name) == Some(kind))
                        .then(|| slash_path(ty, &[proc_kind_name(kind), proc_name]))
                }
                PathOp::Dot => {
                    let declaring = path_parents(ty).find(|anc| declared_kind(*anc, proc_name) == Some(kind))?;
                    Some(slash_path(declaring, &[proc_kind_name(kind), proc_name]))
                }
                PathOp::Colon => {
                    // Escalate `:` during fragment resolution if full declaration order is unavailable.
                    let order = scope.decl_order?;
                    let declaring = find_colon_proc(ty, kind, proc_name, order)?;
                    Some(slash_path(declaring, &[proc_kind_name(kind), proc_name]))
                }
            },
            _ => None,
        };
    }

    let last = rest.is_empty();
    match op {
        PathOp::Slash => {
            if let Some(child) = ty.child(name) {
                if last {
                    return Some(slash_path(child, &[]));
                }
                if let Some(found) = resolve_from(scope, child, rest, false) {
                    return Some(found);
                }
            }
            if last && has_override_proc(scope, ty, name) {
                return Some(slash_path(ty, &[name]));
            }
            None
        }
        PathOp::Dot => {
            // Walk up from the true enclosing lexical node (`/type/proc`, `/type/verb`, or `/type`).
            if in_initial_scope && last {
                let wanted = match scope.scope_kind {
                    ScopeKind::Proc => Some(ProcDeclKind::Proc),
                    ScopeKind::Verb => Some(ProcDeclKind::Verb),
                    ScopeKind::Type => None,
                };
                if let Some(kind) = wanted {
                    if declared_kind(ty, name) == Some(kind) {
                        return Some(slash_path(ty, &[proc_kind_name(kind), name]));
                    }
                }
            }
            for ancestor in path_parents(ty) {
                if let Some(child) = ancestor.child(name) {
                    if last {
                        return Some(slash_path(child, &[]));
                    }
                    if let Some(found) = resolve_from(scope, child, rest, false) {
                        return Some(found);
                    }
                } else if last && has_override_proc(scope, ancestor, name) {
                    return Some(slash_path(ancestor, &[name]));
                }
            }
            None
        }
        PathOp::Colon => {
            let order = scope.decl_order?;
            resolve_colon(scope, ty, name, rest, order)
        }
    }
}

fn find_colon_proc<'a>(
    ty: TypeRef<'a>,
    kind: ProcDeclKind,
    proc_name: &str,
    order: &DeclOrder,
) -> Option<TypeRef<'a>> {
    if declared_kind(ty, proc_name) == Some(kind) {
        return Some(ty);
    }
    let mut children: Vec<TypeRef<'a>> = ty.children().collect();
    children.sort_by_key(|c| (order.types[c.index().index()], c.index().index()));
    for child in children {
        if let Some(found) = find_colon_proc(child, kind, proc_name, order) {
            return Some(found);
        }
    }
    None
}

fn resolve_colon(
    scope: PathScope<'_>,
    ty: TypeRef<'_>,
    name: &str,
    rest: &[(PathOp, Ident)],
    order: &DeclOrder,
) -> Option<Box<[(PathOp, Ident)]>> {
    let last = rest.is_empty();
    // Direct children of `ty` (subtypes and overrides) take precedence over deeper nodes
    // (including `ty`'s own `proc/` and `verb/` groups, which live one level below `ty`).
    if let Some(child) = ty.child(name) {
        if last {
            return Some(slash_path(child, &[]));
        }
        if let Some(found) = resolve_from(scope, child, rest, false) {
            return Some(found);
        }
    }
    if last && has_override_proc(scope, ty, name) {
        return Some(slash_path(ty, &[name]));
    }

    // Visit `ty`'s `proc` group, `verb` group, and child subtrees in declaration order.
    #[derive(Clone, Copy)]
    enum Entry<'a> {
        ProcGroup,
        VerbGroup,
        Child(TypeRef<'a>),
    }
    let mut entries: Vec<((u32, usize), Entry<'_>)> = Vec::with_capacity(ty.children.len() + 2);
    if last {
        if let Some(kind) = declared_kind(ty, name) {
            let ty_idx = ty.index().index();
            match kind {
                ProcDeclKind::Proc => entries.push(((order.proc_groups[ty_idx], 0), Entry::ProcGroup)),
                ProcDeclKind::Verb => entries.push(((order.verb_groups[ty_idx], 0), Entry::VerbGroup)),
            }
        }
    }
    for child in ty.children() {
        let idx = child.index().index();
        entries.push(((order.types[idx], idx), Entry::Child(child)));
    }
    entries.sort_by_key(|(key, _)| *key);
    for (_, entry) in entries {
        match entry {
            Entry::ProcGroup => return Some(slash_path(ty, &["proc", name])),
            Entry::VerbGroup => return Some(slash_path(ty, &["verb", name])),
            Entry::Child(child) => {
                if let Some(found) = resolve_colon(scope, child, name, rest, order) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn path_parents(ty: TypeRef<'_>) -> impl Iterator<Item = TypeRef<'_>> {
    std::iter::successors(Some(ty), |ty| ty.parent_path())
}

/// Whether user code on `ty` itself overrides `name` (a definition without `proc/` or `verb/`).
fn has_override_proc(scope: PathScope<'_>, ty: TypeRef<'_>, name: &str) -> bool {
    let Some(slot) = ty.procs.position(name) else { return false };
    if let Some((active_owner, active_slot, has_override)) = scope.active_proc {
        if ty.index() == active_owner && slot == active_slot {
            return has_override;
        }
    }
    ty.procs.entries[slot]
        .1
        .value
        .iter()
        .any(|v| !v.location.is_builtins() && !v.is_declaration)
}

fn declared_kind(ty: TypeRef<'_>, name: &str) -> Option<ProcDeclKind> {
    let declaration = ty.procs.get(name)?.declaration.as_deref()?;
    Some(declaration.kind)
}

fn slash_path(ty: TypeRef<'_>, tail: &[&str]) -> Box<[(PathOp, Ident)]> {
    let types = ty.path.split('/').filter(|part| !part.is_empty());
    types.chain(tail.iter().copied()).map(|part| (PathOp::Slash, part.to_owned())).collect()
}

fn rewrite_nameof_type(expr: &mut Expression, owner: TypeRef<'_>) {
    if owner.is_root() {
        return;
    }
    let Expression::Base { term, follow } = expr else { return };
    if !follow.is_empty() {
        return;
    }
    match &mut term.elem {
        Term::Expr(inner) => rewrite_nameof_type(inner, owner),
        Term::__TYPE__ => {
            term.elem = Term::Prefab(Box::new(crate::ast::Prefab {
                path: slash_path(owner, &[]),
                vars: Box::new([]),
            }));
        }
        _ => {}
    }
}

fn resolve_prefabs_in_expr(scope: PathScope<'_>, locals: &LocalTypeEnv, expr: &mut Expression) {
    match expr {
        Expression::Base { term, follow } => {
            // `global_var::const` / `::global_var::const`: resolve via declared type of global_var
            // when the referenced static field is declared `const`.
            if let Some(Follow::StaticField(field)) = follow.first().map(|f| &f.elem) {
                let global_name = match &term.elem {
                    Term::GlobalIdent(name) => Some(name.as_str()),
                    Term::Ident(name)
                        if !locals.contains(name)
                            && (TypeRef::new(scope.tree, scope.owner).is_root()
                                || TypeRef::new(scope.tree, scope.owner).get_var_declaration(name).is_none()) =>
                    {
                        Some(name.as_str())
                    }
                    _ => None,
                };
                if let Some(gname) = global_name {
                    if let Some(decl) = scope.tree.root().get_var_declaration(gname) {
                        if !decl.var_type.type_path.is_empty() {
                            if let Some(decl_ty) = scope.tree.type_by_path(decl.var_type.type_path.iter()) {
                                if decl_ty.get_var_declaration(field).is_some_and(|d| d.var_type.flags.is_const()) {
                                    term.elem = Term::Prefab(Box::new(crate::ast::Prefab {
                                        path: slash_path(decl_ty, &[]),
                                        vars: Box::new([]),
                                    }));
                                }
                            }
                        }
                    }
                }
            }
            match &mut term.elem {
                Term::Prefab(prefab) => resolve_prefab_path(scope, locals, prefab, term.location),
                Term::NewPrefab { prefab, args } => {
                    resolve_prefab_path(scope, locals, prefab, term.location);
                    if let Some(args) = args {
                        for arg in args.iter_mut() {
                            resolve_prefabs_in_expr(scope, locals, arg);
                        }
                    }
                }
                Term::NewImplicit { args: Some(args) } | Term::NewMiniExpr { args: Some(args), .. } => {
                    for arg in args.iter_mut() {
                        resolve_prefabs_in_expr(scope, locals, arg);
                    }
                }
                Term::Expr(inner) => resolve_prefabs_in_expr(scope, locals, inner),
                Term::InterpString(_, parts) => {
                    for (part, _) in parts.iter_mut() {
                        if let Some(e) = part {
                            resolve_prefabs_in_expr(scope, locals, e);
                        }
                    }
                }
                Term::Call(name, args) => {
                    if name == "nameof" && args.len() == 1 {
                        rewrite_nameof_type(&mut args[0], TypeRef::new(scope.tree, scope.owner));
                    }
                    for arg in args.iter_mut() {
                        resolve_prefabs_in_expr(scope, locals, arg);
                    }
                }
                Term::GlobalCall(_, args)
                | Term::SelfCall(args)
                | Term::ParentCall(args)
                | Term::List(args) => {
                    for arg in args.iter_mut() {
                        resolve_prefabs_in_expr(scope, locals, arg);
                    }
                }
                Term::Pick(choices) => {
                    for (w, v) in choices.iter_mut() {
                        if let Some(w) = w {
                            resolve_prefabs_in_expr(scope, locals, w);
                        }
                        resolve_prefabs_in_expr(scope, locals, v);
                    }
                }
                Term::Input { args, in_list, .. } | Term::Locate { args, in_list } => {
                    for arg in args.iter_mut() {
                        resolve_prefabs_in_expr(scope, locals, arg);
                    }
                    if let Some(e) = in_list {
                        resolve_prefabs_in_expr(scope, locals, e);
                    }
                }
                Term::DynamicCall(callee, args) => {
                    for a in callee.iter_mut() {
                        resolve_prefabs_in_expr(scope, locals, a);
                    }
                    for a in args.iter_mut() {
                        resolve_prefabs_in_expr(scope, locals, a);
                    }
                }
                Term::ExternalCall { library, function, args } => {
                    if let Some(lib) = library {
                        resolve_prefabs_in_expr(scope, locals, lib);
                    }
                    resolve_prefabs_in_expr(scope, locals, function);
                    for a in args.iter_mut() {
                        resolve_prefabs_in_expr(scope, locals, a);
                    }
                }
                _ => {}
            }
            for f in follow.iter_mut() {
                match &mut f.elem {
                    Follow::Index(_, idx) => resolve_prefabs_in_expr(scope, locals, idx),
                    Follow::Call(_, _, args) => {
                        for arg in args.iter_mut() {
                            resolve_prefabs_in_expr(scope, locals, arg);
                        }
                    }
                    _ => {}
                }
            }
        }
        Expression::AssignOp { op, lhs, rhs } => {
            if *op == AssignOp::Assign {
                if let Expression::Base { term, follow } = lhs.as_mut() {
                    if follow.len() == 1 {
                        if let Some(list_kind) = locals.list_kind(scope, &term.elem) {
                            if let Follow::Index(_, idx) = &mut follow[0].elem {
                                rewrite_top_new_implicit(idx, list_kind);
                                rewrite_top_new_implicit(rhs, list_kind);
                            }
                        }
                    }
                }
            }
            resolve_prefabs_in_expr(scope, locals, lhs);
            resolve_prefabs_in_expr(scope, locals, rhs);
        }
        Expression::BinaryOp { lhs, rhs, .. } => {
            resolve_prefabs_in_expr(scope, locals, lhs);
            resolve_prefabs_in_expr(scope, locals, rhs);
        }
        Expression::TernaryOp { cond, if_, else_ } => {
            resolve_prefabs_in_expr(scope, locals, cond);
            resolve_prefabs_in_expr(scope, locals, if_);
            resolve_prefabs_in_expr(scope, locals, else_);
        }
    }
}

fn resolve_prefabs_in_block(
    scope: PathScope<'_>,
    locals: &LocalTypeEnv,
    block: &mut Block,
    names: &mut crate::body_store::Names,
    visited: &mut FastSet<usize>,
) {
    for stmt in block.iter_mut() {
        resolve_prefabs_in_stmt(scope, locals, &mut stmt.elem, names, visited);
    }
}

fn resolve_prefabs_in_stmt(
    scope: PathScope<'_>,
    locals: &LocalTypeEnv,
    stmt: &mut crate::ast::Statement,
    names: &mut crate::body_store::Names,
    visited: &mut FastSet<usize>,
) {
    use crate::ast::{Case, Statement};
    fn rewrite_body(
        scope: PathScope<'_>,
        locals: &LocalTypeEnv,
        b: &crate::body_store::BodyExpr,
        names: &mut crate::body_store::Names,
        visited: &mut FastSet<usize>,
    ) {
        b.rewrite_arena(names, visited, &mut |e| resolve_prefabs_in_expr(scope, locals, e));
    }
    match stmt {
        Statement::Expr(b) | Statement::Throw(b) | Statement::Del(b) => {
            rewrite_body(scope, locals, b, names, visited);
        }
        Statement::Return(Some(b)) | Statement::Crash(Some(b)) => {
            rewrite_body(scope, locals, b, names, visited);
        }
        Statement::While { condition, block } => {
            rewrite_body(scope, locals, condition, names, visited);
            resolve_prefabs_in_block(scope, locals, block, names, visited);
        }
        Statement::DoWhile { block, condition } => {
            resolve_prefabs_in_block(scope, locals, block, names, visited);
            rewrite_body(scope, locals, &condition.elem, names, visited);
        }
        Statement::If { arms, else_arm } => {
            for (cond, block) in arms.iter_mut() {
                rewrite_body(scope, locals, &cond.elem, names, visited);
                resolve_prefabs_in_block(scope, locals, block, names, visited);
            }
            if let Some(block) = else_arm {
                resolve_prefabs_in_block(scope, locals, block, names, visited);
            }
        }
        Statement::ForInfinite { block } | Statement::Label { block, .. } | Statement::Block(block) => {
            resolve_prefabs_in_block(scope, locals, block, names, visited);
        }
        Statement::ForLoop { init, test, inc, block } => {
            if let Some(init) = init {
                resolve_prefabs_in_stmt(scope, locals, init, names, visited);
            }
            if let Some(test) = test {
                resolve_prefabs_in_expr(scope, locals, test);
            }
            if let Some(inc) = inc {
                resolve_prefabs_in_stmt(scope, locals, inc, names, visited);
            }
            resolve_prefabs_in_block(scope, locals, block, names, visited);
        }
        Statement::ForList(fl) => {
            if let Some(expr) = &mut fl.in_list {
                resolve_prefabs_in_expr(scope, locals, expr);
            }
            for expr in fl.reset.iter_mut() { resolve_prefabs_in_expr(scope, locals, expr); }
            resolve_prefabs_in_block(scope, locals, &mut fl.block, names, visited);
        }
        Statement::ForKeyValue(fkv) => {
            if let Some(expr) = &mut fkv.in_list {
                resolve_prefabs_in_expr(scope, locals, expr);
            }
            for expr in fkv.reset.iter_mut() { resolve_prefabs_in_expr(scope, locals, expr); }
            resolve_prefabs_in_block(scope, locals, &mut fkv.block, names, visited);
        }
        Statement::ForRange(fr) => {
            rewrite_body(scope, locals, &fr.start, names, visited);
            rewrite_body(scope, locals, &fr.end, names, visited);
            if let Some(step) = &fr.step {
                rewrite_body(scope, locals, step, names, visited);
            }
            resolve_prefabs_in_block(scope, locals, &mut fr.block, names, visited);
        }
        Statement::Var(v) => {
            if let Some(expr) = &mut v.value {
                resolve_prefabs_in_expr(scope, locals, expr);
            }
        }
        Statement::Vars(vs) => {
            for v in vs.iter_mut() {
                if let Some(expr) = &mut v.value {
                    resolve_prefabs_in_expr(scope, locals, expr);
                }
            }
        }
        Statement::Setting { value, .. } => resolve_prefabs_in_expr(scope, locals, value),
        Statement::Spawn { delay, block } => {
            if let Some(d) = delay {
                rewrite_body(scope, locals, d, names, visited);
            }
            resolve_prefabs_in_block(scope, locals, block, names, visited);
        }
        Statement::Switch { input, cases, default } => {
            resolve_prefabs_in_expr(scope, locals, input);
            for (case_vals, block) in cases.iter_mut() {
                for c in case_vals.elem.iter() {
                    match c {
                        Case::Exact(b) => rewrite_body(scope, locals, b, names, visited),
                        Case::Range(a, b) => {
                            rewrite_body(scope, locals, a, names, visited);
                            rewrite_body(scope, locals, b, names, visited);
                        }
                    }
                }
                resolve_prefabs_in_block(scope, locals, block, names, visited);
            }
            if let Some(block) = default {
                resolve_prefabs_in_block(scope, locals, block, names, visited);
            }
        }
        Statement::TryCatch { try_block, catch_block, .. } => {
            resolve_prefabs_in_block(scope, locals, try_block, names, visited);
            resolve_prefabs_in_block(scope, locals, catch_block, names, visited);
        }
        Statement::Return(None)
        | Statement::Crash(None)
        | Statement::Continue(_)
        | Statement::Break(_)
        | Statement::Goto(_) => {}
    }
}
