//! Procedure-local expression arenas. The runtime scans statement structure at
//! startup for static declarations. That scan can leave executable expressions
//! packed; the first evaluation or compilation materializes one immutable slab.
//! Compiled images retain these slabs and their shared dictionary. The cache
//! checks the compiler schema and payload digest before restoring either.
use crate::FastMap;
use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};

use crate::ast::*;
use crate::Location;

type Dictionary = Arc<OnceLock<Box<[Ident2]>>>;

pub(crate) struct Names {
    ids: FastMap<Ident2, usize>,
    words: Vec<Ident2>,
    dictionary: Dictionary,
    ptr_cache: Box<[(usize, u32); 512]>,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            ids: FastMap::default(),
            words: Vec::new(),
            dictionary: Dictionary::default(),
            ptr_cache: Box::new([(0, 0); 512]),
        }
    }
}

impl Names {
    fn index(&mut self, word: &str) -> usize {
        if let Some(&index) = self.ids.get(word) {
            return index;
        }
        self.insert(Ident2::from(word))
    }

    fn insert(&mut self, owned: Ident2) -> usize {
        let index = self.words.len();
        let ptr = owned.ptr_id();
        self.ids.insert(owned.clone(), index);
        self.words.push(owned);
        self.ptr_cache[(ptr >> 5) & 511] = (ptr, index as u32);
        index
    }

    #[inline]
    fn shared_index(&mut self, word: &Ident2) -> usize {
        let ptr = word.ptr_id();
        let slot = (ptr >> 5) & 511;
        let cached = self.ptr_cache[slot];
        if cached.0 == ptr {
            return cached.1 as usize;
        }
        let index = self.ids.get(word).copied().unwrap_or_else(|| self.insert(word.clone()));
        if self.words[index].ptr_id() == ptr {
            self.ptr_cache[slot] = (ptr, index as u32);
        }
        index
    }

    pub(crate) fn intern_shared(&mut self, word: &Ident2) -> Ident2 {
        let index = self.shared_index(word);
        self.words[index].clone()
    }

    pub(crate) fn intern(&mut self, word: &str) -> Ident2 {
        let index = self.index(word);
        self.words[index].clone()
    }

    pub(crate) fn finish(self) {
        self.dictionary
            .set(self.words.into_boxed_slice())
            .expect("dictionary already finalized");
    }
}

struct Arena {
    dictionary: Dictionary,
    packed: Mutex<Box<[u8]>>,
    expressions: OnceLock<Box<[Expression]>>,
}

#[derive(Clone)]
pub struct BodyExpr {
    arena: Arc<Arena>,
    index: usize,
}

impl BodyExpr {
    /// Rewrite every expression in this expression's packed arena before the
    /// shared identifier dictionary is finalized.
    pub(crate) fn rewrite_arena(
        &self,
        names: &mut Names,
        visited: &mut crate::FastSet<usize>,
        visit: &mut impl FnMut(&mut Expression),
    ) {
        let key = Arc::as_ptr(&self.arena) as usize;
        if !visited.insert(key) {
            return;
        }
        let mut packed = self.arena.packed.lock().unwrap();
        if packed.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(packed.len());
        let mut remaining = packed.as_ref();
        let (mut read_loc, mut write_loc) = (0, 0);
        while !remaining.is_empty() {
            let mut input = Reader { bytes: remaining, dictionary: &names.words, location: read_loc };
            let mut expr = Expression::read(&mut input);
            remaining = &remaining[remaining.len() - input.bytes.len()..];
            read_loc = input.location;
            visit(&mut expr);
            let mut output = Writer { bytes: &mut bytes, names, location: write_loc };
            expr.write(&mut output);
            write_loc = output.location;
        }
        *packed = bytes.into_boxed_slice();
    }
}

impl Deref for BodyExpr {
    type Target = Expression;
    fn deref(&self) -> &Expression {
        let expressions = self.arena.expressions.get_or_init(|| {
            let bytes = std::mem::take(&mut *self.arena.packed.lock().unwrap());
            let mut input = Reader {
                bytes: &bytes,
                dictionary: self.arena.dictionary.get().expect("unfinished object tree"),
                location: 0,
            };
            let mut expressions = Vec::new();
            while !input.bytes.is_empty() {
                expressions.push(Expression::read(&mut input));
            }
            expressions.into_boxed_slice()
        });
        &expressions[self.index]
    }
}

impl fmt::Debug for BodyExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.deref().fmt(f)
    }
}

impl PartialEq for BodyExpr {
    fn eq(&self, other: &Self) -> bool {
        self.deref() == other.deref()
    }
}

#[derive(Default)]
pub(crate) struct BodyBuilder {
    arena: Option<Arc<Arena>>,
    bytes: Vec<u8>,
    location: u64,
    count: usize,
}

impl BodyBuilder {
    pub(crate) fn store(&mut self, names: &mut Names, expression: Expression) -> BodyExpr {
        let arena = self.arena.get_or_insert_with(|| {
            Arc::new(Arena {
                dictionary: names.dictionary.clone(),
                packed: Mutex::default(),
                expressions: OnceLock::new(),
            })
        });
        let mut output = Writer {
            bytes: &mut self.bytes,
            names,
            location: self.location,
        };
        expression.write(&mut output);
        self.location = output.location;
        let slot = BodyExpr {
            arena: arena.clone(),
            index: self.count,
        };
        self.count += 1;
        slot
    }

    pub(crate) fn finish(self) {
        if let Some(arena) = self.arena {
            *arena.packed.lock().unwrap() = self.bytes.into_boxed_slice();
        }
    }
}

struct Writer<'a> {
    bytes: &'a mut Vec<u8>,
    names: &'a mut Names,
    location: u64,
}

impl Writer<'_> {
    fn number(&mut self, mut n: u64) {
        while n >= 128 {
            self.bytes.push(n as u8 | 128);
            n >>= 7;
        }
        self.bytes.push(n as u8);
    }
    fn word(&mut self, word: &str) {
        let index = self.names.index(word);
        self.number(index as u64);
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    dictionary: &'a [Ident2],
    location: u64,
}

impl Reader<'_> {
    fn byte(&mut self) -> u8 {
        let (&first, rest) = self.bytes.split_first().expect("truncated expression");
        self.bytes = rest;
        first
    }
    fn number(&mut self) -> u64 {
        let mut n = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte();
            n |= u64::from(b & 127) << shift;
            if b < 128 {
                return n;
            }
        }
        unreachable!("invalid expression integer")
    }
    fn word(&mut self) -> &Ident2 {
        let index = self.number() as usize;
        &self.dictionary[index]
    }
}

trait Codec: Sized {
    fn write(&self, out: &mut Writer<'_>);
    fn read(input: &mut Reader<'_>) -> Self;
}

impl Codec for Location {
    fn write(&self, out: &mut Writer<'_>) {
        let packed = self.pack();
        out.number(packed ^ out.location);
        out.location = packed;
    }
    fn read(input: &mut Reader<'_>) -> Self {
        input.location ^= input.number();
        Self::unpack(input.location)
    }
}

impl Codec for Ident2 {
    fn write(&self, out: &mut Writer<'_>) {
        let index = out.names.shared_index(self);
        out.number(index as u64);
    }
    fn read(input: &mut Reader<'_>) -> Self {
        input.word().clone()
    }
}

impl Codec for String {
    fn write(&self, out: &mut Writer<'_>) {
        out.word(self);
    }
    fn read(input: &mut Reader<'_>) -> Self {
        input.word().to_string()
    }
}

impl Codec for Box<str> {
    fn write(&self, out: &mut Writer<'_>) {
        out.word(self);
    }
    fn read(input: &mut Reader<'_>) -> Self {
        input.word().as_str().into()
    }
}

impl Codec for bool {
    fn write(&self, out: &mut Writer<'_>) {
        out.bytes.push(u8::from(*self));
    }
    fn read(input: &mut Reader<'_>) -> Self {
        input.byte() != 0
    }
}

impl Codec for i32 {
    fn write(&self, out: &mut Writer<'_>) {
        out.number(((*self << 1) ^ (*self >> 31)) as u32 as u64);
    }
    fn read(input: &mut Reader<'_>) -> Self {
        let n = input.number() as u32;
        (n >> 1) as i32 ^ -((n & 1) as i32)
    }
}

impl Codec for f32 {
    fn write(&self, out: &mut Writer<'_>) {
        out.bytes.extend(self.to_le_bytes());
    }
    fn read(input: &mut Reader<'_>) -> Self {
        let (num, rest) = input.bytes.split_at(4);
        input.bytes = rest;
        Self::from_le_bytes(num.try_into().unwrap())
    }
}

impl Codec for InputType {
    fn write(&self, out: &mut Writer<'_>) {
        out.number(self.bits().into());
    }
    fn read(input: &mut Reader<'_>) -> Self {
        Self(input.number() as u32)
    }
}

impl<T: Codec> Codec for Option<T> {
    fn write(&self, out: &mut Writer<'_>) {
        self.is_some().write(out);
        if let Some(value) = self {
            value.write(out);
        }
    }
    fn read(input: &mut Reader<'_>) -> Self {
        bool::read(input).then(|| T::read(input))
    }
}

impl<T: Codec> Codec for Box<T> {
    fn write(&self, out: &mut Writer<'_>) {
        (**self).write(out);
    }
    fn read(input: &mut Reader<'_>) -> Self {
        Box::new(T::read(input))
    }
}

impl<T: Codec> Codec for Box<[T]> {
    fn write(&self, out: &mut Writer<'_>) {
        out.number(self.len() as u64);
        for value in self {
            value.write(out);
        }
    }
    fn read(input: &mut Reader<'_>) -> Self {
        (0..input.number()).map(|_| T::read(input)).collect()
    }
}

impl<T: Codec> Codec for ThinSlice<T> {
    fn write(&self, out: &mut Writer<'_>) {
        out.number(self.len() as u64);
        for element in self {
            element.write(out);
        }
    }
    fn read(input: &mut Reader<'_>) -> Self {
        Box::<[T]>::read(input).into()
    }
}

impl<A: Codec, B: Codec> Codec for (A, B) {
    fn write(&self, out: &mut Writer<'_>) {
        self.0.write(out);
        self.1.write(out);
    }
    fn read(input: &mut Reader<'_>) -> Self {
        (A::read(input), B::read(input))
    }
}

impl<T: Codec> Codec for Spanned<T> {
    fn write(&self, out: &mut Writer<'_>) {
        self.location.write(out);
        self.elem.write(out);
    }
    fn read(input: &mut Reader<'_>) -> Self {
        Self {
            location: Location::read(input),
            elem: T::read(input),
        }
    }
}

macro_rules! record {
    ($ty:ident { $($field:ident),* }) => {
        impl Codec for $ty {
            fn write(&self, out: &mut Writer<'_>) {
                let Self { $($field),* } = self;
                $($field.write(out);)*
            }
            fn read(input: &mut Reader<'_>) -> Self { Self { $($field: Codec::read(input)),* } }
        }
    }
}

record!(StringLiteral { text, raw });
record!(MiniExpr { ident, fields });
record!(Field { kind, ident });
record!(Prefab { path, vars });

// One shared variant list drives both directions. Exhaustive patterns catch
// syntax changes at compile time. Tags need only be stable within this build.
macro_rules! variants {
    ($ty:ident { $($v:ident $( ( $($arg:ident),* ) )? $( { $($field:ident),* } )?),* $(,)? }) => {
        const _: () = {
            #[allow(non_camel_case_types)]
            #[repr(u8)]
            enum Tag { $($v),* }
            impl Codec for $ty {
                fn write(&self, out: &mut Writer<'_>) {
                    match self { $(Self::$v $( ( $($arg),* ) )? $( { $($field),* } )? => {
                        out.bytes.push(Tag::$v as u8);
                        $( $($arg.write(out);)* )? $( $($field.write(out);)* )?
                    }),* }
                }
                fn read(input: &mut Reader<'_>) -> Self {
                    match input.byte() {
                        $(n if n == Tag::$v as u8 => Self::$v
                            $( ( $(variants!(@read input $arg)),* ) )?
                            $( { $($field: Codec::read(input)),* } )?),*,
                        _ => unreachable!("invalid expression tag"),
                    }
                }
            }
        };
    };
    (@read $input:ident $arg:ident) => { Codec::read($input) };
}

variants!(PathOp { Slash, Dot, Colon });
variants!(UnaryOp {
    Neg,
    Not,
    BitNot,
    PreIncr,
    PostIncr,
    PreDecr,
    PostDecr,
    Reference,
    Dereference
});
variants!(BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Mod,
    FloatMod,
    Eq,
    NotEq,
    Less,
    Greater,
    LessEq,
    GreaterEq,
    LessOrGreater,
    Equiv,
    NotEquiv,
    BitAnd,
    BitXor,
    BitOr,
    LShift,
    RShift,
    And,
    Or,
    In,
    To
});
variants!(AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    ModAssign,
    FloatModAssign,
    AssignInto,
    BitAndAssign,
    AndAssign,
    BitOrAssign,
    OrAssign,
    BitXorAssign,
    LShiftAssign,
    RShiftAssign
});
variants!(ListAccessKind { Normal, Safe });
variants!(PropertyAccessKind {
    Dot,
    Colon,
    SafeDot,
    SafeColon,
    Scope
});
variants!(Follow { Index(kind, index), Field(kind, name), Call(kind, name, args), Unary(op),
    StaticField(name), ProcReference(name) });
variants!(Expression { Base { term, follow }, BinaryOp { op, lhs, rhs }, AssignOp { op, lhs, rhs },
    TernaryOp { cond, if_, else_ } });
variants!(Term {
    Null, Int(n), Float(n), Ident(name), String(text), Resource(path), As(kind), __PROC__, __TYPE__,
    __IMPLIED_TYPE__, Expr(expr), Prefab(prefab), InterpString(start, parts), Call(name, args),
    SelfCall(args), ParentCall(args), NewImplicit { args }, NewPrefab { prefab, args },
    NewMiniExpr { expr, args }, List(args), Input { args, input_type, in_list },
    Locate { args, in_list }, Pick(choices), DynamicCall(target, args),
    ExternalCall { library, function, args }, GlobalIdent(name), GlobalCall(name, args),
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_expressions_share_a_stable_slab_only_within_their_proc() {
        let mut names = Names::default();
        let location = Location::unpack(0x1234_8765_4321_abcd);
        let expression = Expression::Base {
            term: Box::new(Spanned {
                location,
                elem: Term::Ident("receiver".into()),
            }),
            follow: Box::new([Spanned {
                location: location.add_columns(2),
                elem: Follow::Call(
                    PropertyAccessKind::SafeDot,
                    "name".into(),
                    Box::<[Expression]>::default().into(),
                ),
            }]),
        };
        let mut first = BodyBuilder::default();
        let a = first.store(&mut names, expression.clone());
        let b = first.store(&mut names, expression.clone());
        first.finish();
        let mut second = BodyBuilder::default();
        let cold = second.store(&mut names, expression.clone());
        second.finish();
        names.finish();

        assert!(a.arena.expressions.get().is_none());
        assert_eq!(&*b, &expression);
        assert!(a.arena.packed.lock().unwrap().is_empty());
        let address = (&*a) as *const Expression;
        assert_eq!(&*a, &expression);
        assert_eq!(address, (&*a.clone()) as *const Expression);
        assert!(cold.arena.expressions.get().is_none());
    }
}

pub(crate) mod image;
pub use image::CompiledImageParts;
