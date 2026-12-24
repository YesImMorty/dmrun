//! The compiled tree uses ordinary typed bincode records, with shared
//! handles: identifiers, member keys, declared type paths and lazy expression
//! arenas. Each chunk starts at a type boundary; an arena never crosses that
//! boundary.
use super::*;
use crate::constants::{Arguments, Constant, Pop};
use crate::objtree::{MemberKey, Type};
use anyhow::{ensure, Result};
use bincode::Options;
use rayon::prelude::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::RefCell;
use std::io::Write;
use std::thread::LocalKey;

const CHUNK_TYPES: usize = 128;
const MAX_IMAGE: u64 = 512 << 20;

fn format() -> impl Options {
    bincode::DefaultOptions::new().with_limit(MAX_IMAGE)
}

struct RawBytes<'a>(&'a [u8]);

impl Serialize for RawBytes<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(self.0)
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for RawBytes<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = &'de [u8];
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("borrowed byte slice")
            }
            fn visit_borrowed_bytes<E: serde::de::Error>(self, v: &'de [u8]) -> Result<Self::Value, E> {
                Ok(v)
            }
        }
        d.deserialize_bytes(Visitor).map(RawBytes)
    }
}

struct SharedWriteTables {
    names: Vec<Ident2>,
    names_by_ptr: FastMap<usize, u32>,
    names_by_str: FastMap<Ident2, u32>,
    member_names: Vec<u32>,
    members_by_ptr: FastMap<usize, u32>,
    members_by_str: FastMap<MemberKey, u32>,
    paths: Vec<Arc<[String]>>,
    paths_by_ptr: FastMap<usize, u32>,
    paths_by_val: FastMap<Arc<[String]>, u32>,
}

impl SharedWriteTables {
    #[inline]
    fn ident_index(&self, word: &Ident2) -> Option<u32> {
        let ptr = word.ptr_id();
        self.names_by_ptr
            .get(&ptr)
            .copied()
            .or_else(|| self.names_by_str.get(word).copied())
    }

    #[inline]
    fn member_index(&self, key: &MemberKey) -> Option<u32> {
        let ptr = key.ptr_id();
        self.members_by_ptr
            .get(&ptr)
            .copied()
            .or_else(|| self.members_by_str.get(key).copied())
    }

    #[inline]
    fn path_index(&self, path: &Arc<[String]>) -> Option<u32> {
        let ptr = Arc::as_ptr(path) as *const String as usize;
        self.paths_by_ptr
            .get(&ptr)
            .copied()
            .or_else(|| self.paths_by_val.get(path).copied())
    }
}

struct WriteChunkState {
    shared: Arc<SharedWriteTables>,
    last: Option<Arc<Arena>>,
    ident_cache: [(usize, u32); 256],
    member_cache: [(usize, u32); 256],
}

impl WriteChunkState {
    fn new(shared: Arc<SharedWriteTables>) -> Self {
        Self {
            shared,
            last: None,
            ident_cache: [(0, 0); 256],
            member_cache: [(0, 0); 256],
        }
    }

    #[inline]
    fn ident_index(&mut self, word: &Ident2) -> Option<u32> {
        let ptr = word.ptr_id();
        let slot = (ptr >> 5) & 255;
        let cached = self.ident_cache[slot];
        if cached.0 == ptr {
            return Some(cached.1);
        }
        let idx = self.shared.ident_index(word)?;
        self.ident_cache[slot] = (ptr, idx);
        Some(idx)
    }

    #[inline]
    fn member_index(&mut self, key: &MemberKey) -> Option<u32> {
        let ptr = key.ptr_id();
        let slot = (ptr >> 5) & 255;
        let cached = self.member_cache[slot];
        if cached.0 == ptr {
            return Some(cached.1);
        }
        let idx = self.shared.member_index(key)?;
        self.member_cache[slot] = (ptr, idx);
        Some(idx)
    }
}

struct Tables {
    names: Box<[Ident2]>,
    member_names: Box<[MemberKey]>,
    paths: Vec<Arc<[String]>>,
    body_names: Dictionary,
}

struct ReadTables {
    shared: Arc<Tables>,
    last: Option<Arc<Arena>>,
}

thread_local! {
    static WRITE: RefCell<Option<WriteChunkState>> = const { RefCell::new(None) };
    static READ: RefCell<Option<ReadTables>> = const { RefCell::new(None) };
}

// Serde has no context parameter for nested fields. Scope the handle tables
// to one traversal on one worker, including error and unwind paths.
fn scoped<T: 'static, R>(
    slot: &'static LocalKey<RefCell<Option<T>>>, value: T, run: impl FnOnce() -> R,
) -> (T, R) {
    struct Restore<T: 'static>(&'static LocalKey<RefCell<Option<T>>>, Option<T>);
    impl<T> Drop for Restore<T> {
        fn drop(&mut self) { self.0.set(self.1.take()); }
    }
    let _restore = Restore(slot, slot.replace(Some(value)));
    let result = run();
    (slot.take().expect("active image traversal"), result)
}

impl Serialize for Ident2 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        WRITE.with_borrow_mut(|slot| {
            let state = slot.as_mut().ok_or_else(|| serde::ser::Error::custom("missing image dictionary"))?;
            let index = state.ident_index(self).ok_or_else(|| serde::ser::Error::custom("unindexed identifier"))?;
            s.serialize_u32(index)
        })
    }
}

impl<'de> Deserialize<'de> for Ident2 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let index = u32::deserialize(d)? as usize;
        READ.with_borrow(|slot| slot.as_ref().and_then(|t| t.shared.names.get(index)).cloned()
            .ok_or_else(|| serde::de::Error::custom("invalid identifier index")))
    }
}

impl Serialize for MemberKey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        WRITE.with_borrow_mut(|slot| {
            let state = slot.as_mut().ok_or_else(|| serde::ser::Error::custom("missing member dictionary"))?;
            let index = state.member_index(self).ok_or_else(|| serde::ser::Error::custom("unindexed member key"))?;
            s.serialize_u32(index)
        })
    }
}

impl<'de> Deserialize<'de> for MemberKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let index = u32::deserialize(d)? as usize;
        READ.with_borrow(|slot| slot.as_ref().and_then(|t| t.shared.member_names.get(index)).cloned()
            .ok_or_else(|| serde::de::Error::custom("invalid member key index")))
    }
}

pub(crate) mod type_path {
    use super::*;
    pub fn serialize<S: Serializer>(path: &Arc<[String]>, s: S) -> Result<S::Ok, S::Error> {
        WRITE.with_borrow(|slot| {
            let state = slot.as_ref().ok_or_else(|| serde::ser::Error::custom("missing type paths"))?;
            let index = state.shared.path_index(path).ok_or_else(|| serde::ser::Error::custom("unindexed type path"))?;
            s.serialize_u32(index)
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<[String]>, D::Error> {
        let index = u32::deserialize(d)? as usize;
        READ.with_borrow(|slot| slot.as_ref().and_then(|t| t.shared.paths.get(index)).cloned()
            .ok_or_else(|| serde::de::Error::custom("invalid type path index")))
    }
}

impl Serialize for BodyExpr {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let new = WRITE.with_borrow_mut(|slot| {
            let t = slot.as_mut().ok_or_else(|| serde::ser::Error::custom("missing arena table"))?;
            if t.last.as_ref().is_some_and(|a| Arc::ptr_eq(a, &self.arena)) { return Ok(false); }
            t.last = Some(self.arena.clone());
            Ok(true)
        })?;
        let index = self.index as u32;
        if new {
            let packed = self.arena.packed.lock().unwrap();
            if packed.is_empty() {
                return Err(serde::ser::Error::custom("procedure already hydrated"));
            }
            (Some(RawBytes(packed.as_ref())), index).serialize(s)
        } else {
            (None::<RawBytes<'_>>, index).serialize(s)
        }
    }
}

impl<'de> Deserialize<'de> for BodyExpr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (packed, index) = <(Option<RawBytes<'de>>, u32)>::deserialize(d)?;
        READ.with_borrow_mut(|slot| {
            let t = slot.as_mut().ok_or_else(|| serde::de::Error::custom("missing image tables"))?;
            if let Some(RawBytes(bytes)) = packed {
                t.last = Some(Arc::new(Arena {
                    dictionary: t.shared.body_names.clone(),
                    packed: Mutex::new(bytes.into()), expressions: OnceLock::new(),
                }));
            }
            let arena = t.last.clone().ok_or_else(|| serde::de::Error::custom("missing procedure arena"))?;
            Ok(BodyExpr { arena, index: index as usize })
        })
    }
}

#[derive(Serialize, Deserialize)]
struct ImageHeader<'a> {
    #[serde(borrow)]
    names: Vec<&'a str>,
    member_names: Vec<u32>,
    body_names: Vec<u32>,
    paths: Vec<Arc<[String]>>,
    pragmas: crate::PragmaState,
}

#[derive(Deserialize)]
struct ImageBorrowed<'a> {
    #[serde(borrow)]
    header: ImageHeader<'a>,
    #[serde(borrow)]
    chunks: Vec<RawBytes<'a>>,
}

/// Pre-encoded object-tree image kept as separate header + type chunks so
/// callers can stream directly to disk and hash in parallel without copying
/// the entire ~70 MiB payload into a second contiguous `Vec<u8>`.
pub struct CompiledImageParts {
    header_and_count: Vec<u8>,
    chunk_lens: Vec<([u8; 9], u8)>,
    chunks: Vec<Vec<u8>>,
    total_len: usize,
}

impl CompiledImageParts {
    pub fn total_len(&self) -> usize {
        self.total_len
    }

    pub fn segments(&self) -> Vec<&[u8]> {
        let mut out = Vec::with_capacity(1 + self.chunks.len() * 2);
        out.push(self.header_and_count.as_slice());
        for ((len_buf, len_n), chunk) in self.chunk_lens.iter().zip(&self.chunks) {
            out.push(&len_buf[..usize::from(*len_n)]);
            out.push(chunk.as_slice());
        }
        out
    }

    pub fn write_to<W: Write>(&self, out: &mut W) -> std::io::Result<()> {
        out.write_all(&self.header_and_count)?;
        for ((len_buf, len_n), chunk) in self.chunk_lens.iter().zip(&self.chunks) {
            out.write_all(&len_buf[..usize::from(*len_n)])?;
            out.write_all(chunk)?;
        }
        Ok(())
    }

    pub fn into_vec(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.total_len);
        out.extend_from_slice(&self.header_and_count);
        for ((len_buf, len_n), chunk) in self.chunk_lens.iter().zip(&self.chunks) {
            out.extend_from_slice(&len_buf[..usize::from(*len_n)]);
            out.extend_from_slice(chunk);
        }
        debug_assert_eq!(out.len(), self.total_len);
        out
    }
}

#[derive(Default)]
struct Precollect {
    names: Vec<Ident2>,
    names_by_ptr: FastMap<usize, u32>,
    names_by_str: FastMap<Ident2, u32>,
    member_names: Vec<u32>,
    members_by_ptr: FastMap<usize, u32>,
    members_by_str: FastMap<MemberKey, u32>,
    paths: Vec<Arc<[String]>>,
    paths_by_ptr: FastMap<usize, u32>,
    paths_by_val: FastMap<Arc<[String]>, u32>,
    body_names: Option<Dictionary>,
}

impl Precollect {
    #[inline]
    fn ident(&mut self, word: &Ident2) -> u32 {
        let ptr = word.ptr_id();
        if let Some(&idx) = self.names_by_ptr.get(&ptr) {
            return idx;
        }
        if let Some(&idx) = self.names_by_str.get(word) {
            self.names_by_ptr.insert(ptr, idx);
            return idx;
        }
        let idx = self.names.len() as u32;
        self.names.push(word.clone());
        self.names_by_str.insert(word.clone(), idx);
        self.names_by_ptr.insert(ptr, idx);
        idx
    }

    #[inline]
    fn ident_str(&mut self, s: &str) -> u32 {
        if let Some(&idx) = self.names_by_str.get(s) {
            return idx;
        }
        let owned = Ident2::from(s);
        let idx = self.names.len() as u32;
        let ptr = owned.ptr_id();
        self.names.push(owned.clone());
        self.names_by_str.insert(owned, idx);
        self.names_by_ptr.insert(ptr, idx);
        idx
    }

    #[inline]
    fn member(&mut self, key: &MemberKey) {
        let ptr = key.ptr_id();
        if self.members_by_ptr.contains_key(&ptr) {
            return;
        }
        if let Some(&idx) = self.members_by_str.get(key) {
            self.members_by_ptr.insert(ptr, idx);
            return;
        }
        let name_idx = self.ident_str(key.as_str());
        let idx = self.member_names.len() as u32;
        self.member_names.push(name_idx);
        self.members_by_str.insert(key.clone(), idx);
        self.members_by_ptr.insert(ptr, idx);
    }

    #[inline]
    fn path(&mut self, path: &Arc<[String]>) {
        let ptr = Arc::as_ptr(path) as *const String as usize;
        if self.paths_by_ptr.contains_key(&ptr) {
            return;
        }
        if let Some(&idx) = self.paths_by_val.get(path) {
            self.paths_by_ptr.insert(ptr, idx);
            return;
        }
        let idx = self.paths.len() as u32;
        self.paths.push(path.clone());
        self.paths_by_val.insert(path.clone(), idx);
        self.paths_by_ptr.insert(ptr, idx);
    }

    #[inline]
    fn body(&mut self, expr: &BodyExpr) {
        if self.body_names.is_none() {
            self.body_names = Some(expr.arena.dictionary.clone());
        }
    }

    fn visit_pop(&mut self, pop: &Pop) {
        for (_, val) in &pop.vars {
            self.visit_constant(val);
        }
    }

    fn visit_args(&mut self, args: &Arguments) {
        for (k, v) in args {
            self.visit_constant(k);
            if let Some(v) = v {
                self.visit_constant(v);
            }
        }
    }

    fn visit_constant(&mut self, c: &Constant) {
        match c {
            Constant::Null(_) | Constant::String(_) | Constant::Float(_) => {}
            Constant::Resource(id) => { self.ident(id); }
            Constant::Prefab(pop) => self.visit_pop(pop),
            Constant::List(args) | Constant::Call(_, args) => self.visit_args(args),
            Constant::New { type_, args } => {
                if let Some(pop) = type_ {
                    self.visit_pop(pop);
                }
                if let Some(args) = args {
                    self.visit_args(args);
                }
            }
        }
    }

    fn visit_prefab(&mut self, prefab: &Prefab) {
        for (k, v) in &prefab.vars {
            self.ident(k);
            self.visit_expr(v);
        }
    }

    fn visit_expr(&mut self, expr: &Expression) {
        match expr {
            Expression::Base { term, follow } => {
                match &term.elem {
                    Term::Null
                    | Term::Int(_)
                    | Term::Float(_)
                    | Term::String(_)
                    | Term::Resource(_)
                    | Term::As(_)
                    | Term::__PROC__
                    | Term::__TYPE__
                    | Term::__IMPLIED_TYPE__ => {}
                    Term::Ident(id) | Term::GlobalIdent(id) => { self.ident(id); }
                    Term::Expr(inner) => self.visit_expr(inner),
                    Term::Prefab(prefab) => self.visit_prefab(prefab),
                    Term::InterpString(lead, parts) => {
                        self.ident(lead);
                        for (e, _) in parts {
                            if let Some(e) = e {
                                self.visit_expr(e);
                            }
                        }
                    }
                    Term::Call(id, args) | Term::GlobalCall(id, args) => {
                        self.ident(id);
                        for a in args { self.visit_expr(a); }
                    }
                    Term::SelfCall(args) | Term::ParentCall(args) | Term::List(args) => {
                        for a in args { self.visit_expr(a); }
                    }
                    Term::NewImplicit { args } => {
                        if let Some(args) = args {
                            for a in args { self.visit_expr(a); }
                        }
                    }
                    Term::NewPrefab { prefab, args } => {
                        self.visit_prefab(prefab);
                        if let Some(args) = args {
                            for a in args { self.visit_expr(a); }
                        }
                    }
                    Term::NewMiniExpr { expr, args } => {
                        self.ident(&expr.ident);
                        for f in &expr.fields {
                            self.ident(&f.ident);
                        }
                        if let Some(args) = args {
                            for a in args { self.visit_expr(a); }
                        }
                    }
                    Term::Input { args, in_list, .. } | Term::Locate { args, in_list } => {
                        for a in args { self.visit_expr(a); }
                        if let Some(e) = in_list { self.visit_expr(e); }
                    }
                    Term::Pick(choices) => {
                        for (w, v) in choices {
                            if let Some(w) = w { self.visit_expr(w); }
                            self.visit_expr(v);
                        }
                    }
                    Term::DynamicCall(target, args) => {
                        for a in target { self.visit_expr(a); }
                        for a in args { self.visit_expr(a); }
                    }
                    Term::ExternalCall { library, function, args } => {
                        if let Some(l) = library { self.visit_expr(l); }
                        self.visit_expr(function);
                        for a in args { self.visit_expr(a); }
                    }
                }
                for f in follow {
                    match &f.elem {
                        Follow::Index(_, idx) => self.visit_expr(idx),
                        Follow::Field(_, id)
                        | Follow::StaticField(id)
                        | Follow::ProcReference(id) => { self.ident(id); }
                        Follow::Call(_, id, args) => {
                            self.ident(id);
                            for a in args { self.visit_expr(a); }
                        }
                        Follow::Unary(_) => {}
                    }
                }
            }
            Expression::BinaryOp { lhs, rhs, .. } | Expression::AssignOp { lhs, rhs, .. } => {
                self.visit_expr(lhs);
                self.visit_expr(rhs);
            }
            Expression::TernaryOp { cond, if_, else_ } => {
                self.visit_expr(cond);
                self.visit_expr(if_);
                self.visit_expr(else_);
            }
        }
    }

    fn visit_var_stmt(&mut self, v: &VarStatement) {
        self.path(&v.var_type.type_path);
        self.ident(&v.name);
        if let Some(e) = &v.value {
            self.visit_expr(e);
        }
    }

    fn visit_block(&mut self, block: &[Spanned<Statement>]) {
        for s in block {
            self.visit_stmt(&s.elem);
        }
    }

    fn visit_stmt(&mut self, stmt: &Statement) {
        match stmt {
            Statement::Expr(b) | Statement::Throw(b) | Statement::Del(b) => self.body(b),
            Statement::Return(b) | Statement::Crash(b) => {
                if let Some(b) = b { self.body(b); }
            }
            Statement::While { condition, block } => {
                self.body(condition);
                self.visit_block(block);
            }
            Statement::DoWhile { block, condition } => {
                self.visit_block(block);
                self.body(&condition.elem);
            }
            Statement::If { arms, else_arm } => {
                for (cond, blk) in arms {
                    self.body(&cond.elem);
                    self.visit_block(blk);
                }
                if let Some(blk) = else_arm { self.visit_block(blk); }
            }
            Statement::ForInfinite { block }
            | Statement::Label { block, .. }
            | Statement::Block(block) => self.visit_block(block),
            Statement::ForLoop { init, test, inc, block } => {
                if let Some(s) = init { self.visit_stmt(s); }
                if let Some(e) = test { self.visit_expr(e); }
                if let Some(s) = inc { self.visit_stmt(s); }
                self.visit_block(block);
            }
            Statement::ForList(fl) => {
                if let Some(vt) = &fl.var_type { self.path(&vt.type_path); }
                self.ident(&fl.name);
                if let Some(e) = &fl.in_list { self.visit_expr(e); }
                self.visit_block(&fl.block);
                for e in &fl.reset { self.visit_expr(e); }
            }
            Statement::ForKeyValue(fkv) => {
                if let Some(vt) = &fkv.var_type { self.path(&vt.type_path); }
                self.ident(&fkv.key);
                self.ident(&fkv.value);
                if let Some(e) = &fkv.in_list { self.visit_expr(e); }
                self.visit_block(&fkv.block);
                for e in &fkv.reset { self.visit_expr(e); }
            }
            Statement::ForRange(fr) => {
                if let Some(vt) = &fr.var_type { self.path(&vt.type_path); }
                self.ident(&fr.name);
                self.body(&fr.start);
                self.body(&fr.end);
                if let Some(s) = &fr.step { self.body(s); }
                self.visit_block(&fr.block);
            }
            Statement::Var(v) => self.visit_var_stmt(v),
            Statement::Vars(vs) => {
                for v in vs { self.visit_var_stmt(v); }
            }
            Statement::Setting { name, value, .. } => {
                self.ident(name);
                self.visit_expr(value);
            }
            Statement::Spawn { delay, block } => {
                if let Some(d) = delay { self.body(d); }
                self.visit_block(block);
            }
            Statement::Switch { input, cases, default } => {
                self.visit_expr(input);
                for (cs, blk) in cases {
                    for c in &cs.elem {
                        match c {
                            Case::Exact(b) => self.body(b),
                            Case::Range(a, b) => { self.body(a); self.body(b); }
                        }
                    }
                    self.visit_block(blk);
                }
                if let Some(blk) = default { self.visit_block(blk); }
            }
            Statement::TryCatch { try_block, catch_block, .. } => {
                self.visit_block(try_block);
                self.visit_block(catch_block);
            }
            Statement::Continue(_) | Statement::Break(_) | Statement::Goto(_) => {}
        }
    }

    fn collect(graph: &[Type]) -> (SharedWriteTables, Vec<u32>) {
        let mut pc = Self::default();
        for ty in graph {
            for (k, v) in ty.vars.raw_entries() {
                pc.member(k);
                if let Some(decl) = &v.declaration {
                    pc.path(&decl.var_type.type_path);
                }
                if let Some(expr) = &v.value.expression {
                    pc.visit_expr(expr);
                }
                if let Some(c) = &v.value.constant {
                    pc.visit_constant(c);
                }
            }
            for (k, p) in ty.procs.raw_entries() {
                pc.member(k);
                for pv in &p.value {
                    for param in &pv.parameters {
                        pc.path(&param.var_type.type_path);
                        if let Some(e) = &param.default { pc.visit_expr(e); }
                        if let Some(e) = &param.in_list { pc.visit_expr(e); }
                    }
                    if let Some(code) = &pv.code {
                        pc.visit_block(code);
                    }
                }
            }
        }
        let body_names = pc.body_names.take().and_then(|d| {
            d.get().map(|words| words.iter().map(|w| pc.ident(w)).collect::<Vec<u32>>())
        }).unwrap_or_default();
        let tables = SharedWriteTables {
            names: pc.names,
            names_by_ptr: pc.names_by_ptr,
            names_by_str: pc.names_by_str,
            member_names: pc.member_names,
            members_by_ptr: pc.members_by_ptr,
            members_by_str: pc.members_by_str,
            paths: pc.paths,
            paths_by_ptr: pc.paths_by_ptr,
            paths_by_val: pc.paths_by_val,
        };
        (tables, body_names)
    }
}

pub(crate) fn encode_parts(graph: &[Type], pragmas: &crate::PragmaState) -> Result<CompiledImageParts> {
    let (tables, body_names) = Precollect::collect(graph);
    let shared = Arc::new(tables);
    let encode_chunk = |types: &[Type]| -> bincode::Result<Vec<u8>> {
        let (_, res) = scoped(&WRITE, WriteChunkState::new(shared.clone()), || {
            let mut bytes = Vec::with_capacity(64 * 1024);
            bincode::DefaultOptions::new().serialize_into(&mut bytes, types)?;
            Ok(bytes)
        });
        res
    };
    let chunks: Vec<Vec<u8>> = if graph.len() <= CHUNK_TYPES * 2 {
        graph.chunks(CHUNK_TYPES).map(encode_chunk).collect::<bincode::Result<Vec<_>>>()?
    } else {
        graph.par_chunks(CHUNK_TYPES).map(encode_chunk).collect::<bincode::Result<Vec<_>>>()?
    };

    let header = ImageHeader {
        names: shared.names.iter().map(Ident2::as_str).collect(),
        member_names: shared.member_names.clone(),
        body_names,
        paths: shared.paths.clone(),
        pragmas: pragmas.clone(),
    };
    let est_header = shared.names.len() * 16 + shared.member_names.len() * 4 + shared.paths.len() * 32 + 4096;
    let mut header_and_count = Vec::with_capacity(est_header);
    bincode::DefaultOptions::new().serialize_into(&mut header_and_count, &header)?;
    bincode::DefaultOptions::new().serialize_into(&mut header_and_count, &(chunks.len() as u64))?;

    let mut chunk_lens = Vec::with_capacity(chunks.len());
    let mut total_len = header_and_count.len();
    for chunk in &chunks {
        let mut buf = [0u8; 9];
        let mut cursor = &mut buf[..];
        bincode::DefaultOptions::new().serialize_into(&mut cursor, &(chunk.len() as u64))?;
        let written = 9 - cursor.len();
        chunk_lens.push((buf, written as u8));
        total_len += written + chunk.len();
    }
    ensure!(total_len as u64 <= MAX_IMAGE, "compiled image exceeds size limit");
    Ok(CompiledImageParts { header_and_count, chunk_lens, chunks, total_len })
}

pub(crate) fn encode(graph: &[Type], pragmas: &crate::PragmaState) -> Result<Vec<u8>> {
    Ok(encode_parts(graph, pragmas)?.into_vec())
}

pub(crate) fn decode(bytes: &[u8]) -> Result<(Vec<Type>, crate::PragmaState)> {
    let image: ImageBorrowed = format().deserialize(bytes)?;
    let pragmas = image.header.pragmas;
    let names: Box<[Ident2]> = image.header.names.into_iter().map(Ident2::from).collect();
    let member_names: Box<[MemberKey]> = image.header.member_names.into_iter().map(|i| {
        names.get(i as usize)
            .map(|n| MemberKey::from(n.as_str()))
            .ok_or_else(|| anyhow::anyhow!("invalid member dictionary"))
    }).collect::<Result<_>>()?;
    let words: Box<[Ident2]> = image.header.body_names.into_iter().map(|i| {
        names.get(i as usize).cloned()
            .ok_or_else(|| anyhow::anyhow!("invalid arena dictionary"))
    }).collect::<Result<_>>()?;
    let shared = Arc::new(Tables {
        names,
        member_names,
        paths: image.header.paths,
        body_names: Arc::new(OnceLock::from(words)),
    });
    let decode = |chunk: &RawBytes<'_>| -> Result<Vec<Type>> {
        let (_, types) = scoped(&READ, ReadTables { shared: shared.clone(), last: None },
            || format().deserialize::<Vec<Type>>(chunk.0));
        let types = types?;
        ensure!(types.len() <= CHUNK_TYPES, "oversized type chunk");
        Ok(types)
    };
    let chunks: Vec<_> = if image.chunks.len() < 4 {
        image.chunks.iter().map(decode).collect::<Result<_>>()?
    } else {
        image.chunks.par_iter().map(decode).collect::<Result<_>>()?
    };
    let mut graph = Vec::with_capacity(chunks.iter().map(Vec::len).sum());
    for chunk in chunks { graph.extend(chunk); }
    Ok((graph, pragmas))
}

#[cfg(test)]
mod tests {

    #[test]
    fn compiled_tree_preserves_all_fields_and_packed_expression_sharing() {
        use crate::{Context, indents::IndentProcessor, lexer::Lexer, objtree::ObjectTree, parser::Parser};
        let ctx = Context::default();
        let source = br#"
/datum/base
    var/const/coefficient = 3
    var/list/table = list("a" = 2)
/datum/base/proc/work(n = 5)
    if(n)
        return n * coefficient
    return 0
/datum/base/child/work(n)
    return ..(n) + 1
"#;
        let file = ctx.register_file(std::path::Path::new("case.dm"));
        let parser = Parser::new(&ctx, IndentProcessor::new(&ctx, Lexer::new(&ctx, file, &source[..])));
        let mut tree = parser.parse_object_tree();
        tree.compact_runtime_initializers();
        let image = tree.compiled_image().unwrap();
        let loaded = ObjectTree::from_compiled_image(&image).unwrap();
        assert_eq!(tree.type_count(), loaded.type_count());
        // Debug traverses every field (including expression slabs and source
        // positions). Compare in graph order, independent of hash table seeds.
        for (a, b) in tree.iter_types().zip(loaded.iter_types()) {
            assert_eq!(format!("{:?}", a.get()), format!("{:?}", b.get()));
            assert_eq!(loaded.find(&a.path).unwrap().index(), a.index());
        }
    }
}
