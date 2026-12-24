//! Parsed DreamMaker syntax.
//!
//! Collections which form part of a completed syntax tree are boxed slices.
//! Besides making the parsed representation immutable in ordinary use, this
//! keeps element addresses stable for the runtime's source-level caches.

use std::fmt;
use std::ops::{BitOr, BitOrAssign, Deref};

use crate::Location;
use crate::body_store::BodyExpr;
use std::sync::Arc;

pub type Ident = String;
pub type TreePath = Box<[Ident]>;
pub type TypePath = Box<[(PathOp, Ident)]>;

/// Pointer-sized handle for infrequent variable-length payloads of inline
/// enums. Empty payloads take no allocation. Common argument lists stay inline.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ThinSlice<T>(Option<Box<Box<[T]>>>);

impl<T> From<Box<[T]>> for ThinSlice<T> {
    fn from(items: Box<[T]>) -> Self {
        Self((!items.is_empty()).then(|| Box::new(items)))
    }
}

impl<T> Deref for ThinSlice<T> {
    type Target = [T];
    fn deref(&self) -> &[T] { self.0.as_deref().map_or(&[], |items| items.as_ref()) }
}

impl<T> std::ops::DerefMut for ThinSlice<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.0.as_deref_mut().map_or(&mut [], |items| items.as_mut())
    }
}

impl<'a, T> IntoIterator for &'a ThinSlice<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter { self.iter() }
}

/// Source text of a string literal, retaining whether its spelling was raw.
#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize)]
pub struct StringLiteral {
    pub text: Box<str>,
    pub raw: bool,
}

impl StringLiteral {
    pub fn new(text: String, raw: bool) -> Self {
        Self { text: text.into_boxed_str(), raw }
    }

    pub fn cooked(text: impl Into<String>) -> Self {
        Self::new(text.into(), false)
    }

    pub fn raw(text: impl Into<String>) -> Self {
        Self::new(text.into(), true)
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn is_raw(&self) -> bool {
        self.raw
    }

    pub fn into_string(self) -> String {
        self.text.into_string()
    }
}

impl AsRef<str> for StringLiteral {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Deref for StringLiteral {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl From<String> for StringLiteral {
    fn from(value: String) -> Self {
        Self::cooked(value)
    }
}

impl From<&str> for StringLiteral {
    fn from(value: &str) -> Self {
        Self::cooked(value)
    }
}

impl From<Box<str>> for StringLiteral {
    fn from(value: Box<str>) -> Self {
        Self::cooked(value)
    }
}

impl From<StringLiteral> for String {
    fn from(value: StringLiteral) -> Self {
        value.into_string()
    }
}

impl fmt::Display for StringLiteral {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Immutable identifier shared by the parser, object tree and hydrated expressions.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Ident2(Arc<str>);

impl Default for Ident2 {
    fn default() -> Self {
        static EMPTY: std::sync::OnceLock<Arc<str>> = std::sync::OnceLock::new();
        Self(EMPTY.get_or_init(|| Arc::from("")).clone())
    }
}

impl Ident2 {
    #[inline]
    pub(crate) fn ptr_id(&self) -> usize {
        Arc::as_ptr(&self.0) as *const u8 as usize
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Ident2 {
    fn borrow(&self) -> &str { self.as_str() }
}

impl Deref for Ident2 {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl AsRef<str> for Ident2 {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl From<String> for Ident2 {
    fn from(value: String) -> Self {
        Self(Arc::from(value))
    }
}

impl From<&str> for Ident2 {
    fn from(value: &str) -> Self {
        Self(Arc::from(value))
    }
}

impl From<Box<str>> for Ident2 {
    fn from(value: Box<str>) -> Self {
        Self(Arc::from(value))
    }
}

impl From<Ident2> for String {
    fn from(value: Ident2) -> Self {
        value.0.as_ref().to_owned()
    }
}

impl fmt::Display for Ident2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Ident2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl PartialEq<str> for Ident2 {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Ident2 {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<Ident2> for str {
    fn eq(&self, other: &Ident2) -> bool {
        self == other.as_str()
    }
}

impl PartialEq<Ident2> for &str {
    fn eq(&self, other: &Ident2) -> bool {
        *self == other.as_str()
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Spanned<T> {
    pub location: Location,
    pub elem: T,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PathOp {
    Slash,
    Dot,
    Colon,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum UnaryOp {
    Neg,
    Not,
    BitNot,
    PreIncr,
    PostIncr,
    PreDecr,
    PostDecr,
    Reference,
    Dereference,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BinaryOp {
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
    To,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum AssignOp {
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
    RShiftAssign,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ListAccessKind {
    Normal,
    Safe,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PropertyAccessKind {
    Dot,
    Colon,
    SafeDot,
    SafeColon,
    Scope,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum TernaryOp {
    Conditional,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ProcDeclKind {
    Proc,
    Verb,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SettingMode {
    Assign,
    In,
}

/// Bit set accepted by `as(...)` and by parameter/input declarations.
#[repr(transparent)]
#[derive(Copy, Clone, Default, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize)]
pub struct InputType(pub(crate) u32);

impl InputType {
    pub const MOB: Self = Self(1 << 0);
    pub const OBJ: Self = Self(1 << 1);
    pub const TEXT: Self = Self(1 << 2);
    pub const NUM: Self = Self(1 << 3);
    pub const FILE: Self = Self(1 << 4);
    pub const TURF: Self = Self(1 << 5);
    pub const KEY: Self = Self(1 << 6);
    pub const NULL: Self = Self(1 << 7);
    pub const AREA: Self = Self(1 << 8);
    pub const ICON: Self = Self(1 << 9);
    pub const SOUND: Self = Self(1 << 10);
    pub const MESSAGE: Self = Self(1 << 11);
    pub const ANYTHING: Self = Self(1 << 12);
    pub const PASSWORD: Self = Self(1 << 15);
    pub const COMMAND_TEXT: Self = Self(1 << 16);
    pub const COLOR: Self = Self(1 << 17);
    pub const MOVABLE: Self = Self(Self::OBJ.0 | Self::MOB.0);
    pub const ATOM: Self = Self(Self::AREA.0 | Self::TURF.0 | Self::OBJ.0 | Self::MOB.0);
    pub const LIST: Self = Self(1 << 31);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl fmt::Debug for InputType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InputType({:#x})", self.0)
    }
}

impl BitOr for InputType {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for InputType {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Flags attached to a declared variable or parameter.
#[repr(transparent)]
#[derive(Copy, Clone, Default, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize, serde::Deserialize)]
pub struct VarTypeFlags(u8);

impl VarTypeFlags {
    pub const STATIC: Self = Self(1 << 0);
    pub const CONST: Self = Self(1 << 2);
    pub const TMP: Self = Self(1 << 3);
    pub const FINAL: Self = Self(1 << 4);
    pub const PRIVATE: Self = Self(1 << 5);
    pub const PROTECTED: Self = Self(1 << 6);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn is_static(self) -> bool {
        self.contains(Self::STATIC)
    }

    pub const fn is_const(self) -> bool {
        self.contains(Self::CONST)
    }

    pub const fn is_tmp(self) -> bool {
        self.contains(Self::TMP)
    }
}

impl fmt::Debug for VarTypeFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VarTypeFlags({:#x})", self.0)
    }
}

impl BitOr for VarTypeFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for VarTypeFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Prefab {
    pub path: TypePath,
    pub vars: Box<[(Ident2, Expression)]>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MiniExpr {
    pub ident: Ident2,
    pub fields: Box<[Field]>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Field {
    pub kind: PropertyAccessKind,
    pub ident: Ident2,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Expression {
    Base {
        term: Box<Spanned<Term>>,
        follow: Box<[Spanned<Follow>]>,
    },
    BinaryOp {
        op: BinaryOp,
        lhs: Box<Expression>,
        rhs: Box<Expression>,
    },
    AssignOp {
        op: AssignOp,
        lhs: Box<Expression>,
        rhs: Box<Expression>,
    },
    TernaryOp {
        cond: Box<Expression>,
        if_: Box<Expression>,
        else_: Box<Expression>,
    },
}

impl Expression {
    /// Return the root term only for a plain expression with no follow chain.
    pub fn as_term(&self) -> Option<&Term> {
        match self {
            Self::Base { term, follow } if follow.is_empty() => Some(&term.elem),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Follow {
    Index(ListAccessKind, Box<Expression>),
    Field(PropertyAccessKind, Ident2),
    Call(PropertyAccessKind, Ident2, ThinSlice<Expression>),
    Unary(UnaryOp),
    StaticField(Ident2),
    ProcReference(Ident2),
}

#[allow(non_camel_case_types)]
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Term {
    Null,
    Int(i32),
    Float(f32),
    Ident(Ident2),
    String(StringLiteral),
    Resource(String),
    As(InputType),
    __PROC__,
    __TYPE__,
    __IMPLIED_TYPE__,
    Expr(Box<Expression>),
    Prefab(Box<Prefab>),
    InterpString(Ident2, Box<[(Option<Expression>, Box<str>)]>),
    Call(Ident2, Box<[Expression]>),
    SelfCall(Box<[Expression]>),
    ParentCall(Box<[Expression]>),
    NewImplicit {
        args: Option<Box<[Expression]>>,
    },
    NewPrefab {
        prefab: Box<Prefab>,
        args: Option<Box<[Expression]>>,
    },
    NewMiniExpr {
        expr: Box<MiniExpr>,
        args: Option<Box<[Expression]>>,
    },
    List(Box<[Expression]>),
    Input {
        args: ThinSlice<Expression>,
        input_type: Option<InputType>,
        in_list: Option<Box<Expression>>,
    },
    Locate {
        args: ThinSlice<Expression>,
        in_list: Option<Box<Expression>>,
    },
    Pick(Box<[(Option<Expression>, Expression)]>),
    DynamicCall(ThinSlice<Expression>, Box<[Expression]>),
    ExternalCall {
        library: Option<Box<Expression>>,
        function: Box<Expression>,
        args: ThinSlice<Expression>,
    },
    GlobalIdent(Ident2),
    GlobalCall(Ident2, Box<[Expression]>),
}

pub type Block = Box<[Spanned<Statement>]>;
pub type SwitchCases = [(Spanned<Box<[Case]>>, Block)];

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Statement {
    Expr(BodyExpr),
    Return(Option<BodyExpr>),
    Throw(BodyExpr),
    While {
        condition: BodyExpr,
        block: Block,
    },
    DoWhile {
        block: Block,
        condition: Box<Spanned<BodyExpr>>,
    },
    If {
        arms: Box<[(Spanned<BodyExpr>, Block)]>,
        else_arm: Option<Block>,
    },
    ForInfinite {
        block: Block,
    },
    ForLoop {
        init: Option<Box<Statement>>,
        test: Option<Box<Expression>>,
        inc: Option<Box<Statement>>,
        block: Block,
    },
    ForList(Box<ForListStatement>),
    ForKeyValue(Box<ForKeyValueStatement>),
    ForRange(Box<ForRangeStatement>),
    Var(Box<VarStatement>),
    Vars(Box<[VarStatement]>),
    Setting {
        name: Ident2,
        mode: SettingMode,
        value: Expression,
    },
    Spawn {
        delay: Option<BodyExpr>,
        block: Block,
    },
    Switch {
        input: Box<Expression>,
        cases: Box<SwitchCases>,
        default: Option<Block>,
    },
    TryCatch {
        try_block: Block,
        catch_params: ThinSlice<TreePath>,
        catch_block: Block,
    },
    Continue(Option<Ident>),
    Break(Option<Ident>),
    Goto(Ident),
    Label {
        name: Ident,
        block: Block,
    },
    Block(Block),
    Del(BodyExpr),
    Crash(Option<BodyExpr>),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Case {
    Exact(BodyExpr),
    Range(BodyExpr, BodyExpr),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VarStatement {
    pub var_type: VarType,
    pub name: Ident2,
    pub value: Option<Expression>,
}

/// Hidden loop variable behind a target like `H.idx`, `reset` then holds `H.idx = null` for the end of the list.
pub const LOOP_VALUE: &str = "for value";
pub const LOOP_KEY: &str = "for key";

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ForListStatement {
    pub var_type: Option<VarType>,
    pub name: Ident2,
    pub input_type: Option<InputType>,
    pub in_list: Option<Expression>,
    pub block: Block,
    pub reset: Box<[Expression]>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ForKeyValueStatement {
    pub var_type: Option<VarType>,
    pub key: Ident2,
    pub value: Ident2,
    pub in_list: Option<Expression>,
    pub block: Block,
    pub reset: Box<[Expression]>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ForRangeStatement {
    pub var_type: Option<VarType>,
    pub name: Ident2,
    pub start: BodyExpr,
    pub end: BodyExpr,
    pub step: Option<BodyExpr>,
    pub block: Block,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Parameter {
    pub var_type: VarType,
    pub name: Ident,
    pub default: Option<Expression>,
    pub input_type: Option<InputType>,
    pub in_list: Option<Box<Expression>>,
    pub location: Location,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VarType {
    pub flags: VarTypeFlags,
    #[serde(with = "crate::body_store::image::type_path")]
    pub type_path: Arc<[Ident]>,
    pub input_type: InputType,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VarSuffix {
    pub list: Vec<Option<Expression>>,
}
